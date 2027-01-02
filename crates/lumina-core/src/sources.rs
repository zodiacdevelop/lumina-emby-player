use crate::media_ext::is_supported_video_path;
use crate::fs_utils::AtomicJsonStore;
use crate::proxy::{ProxyManager, SmbStreamTarget};
use crate::storage::StorageManager;
use crate::traits::SecretVault;
use base64::{engine::general_purpose::STANDARD as BASE64, engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use md5::{Digest, Md5};
use parking_lot::RwLock;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, Url};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalStorageSource {
    pub id: String,
    pub name: String,
    /// "webdav" | "openlist" | "smb" | "local_or_smb"
    pub kind: String,
    pub endpoint: String,
    pub username: Option<String>,
    #[serde(skip_serializing)]
    pub encrypted_password: Option<String>,
    pub item_count: usize,
    pub last_scanned_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrapedEpisodeItem {
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub season_number: u32,
    pub episode_number: u32,
    pub stream_target: String,
    pub file_size: u64,
    #[serde(default)]
    pub sibling_subtitles: Vec<String>,
    #[serde(default)]
    pub badges: Vec<String>,
    #[serde(default)]
    pub position_sec: f64,
    #[serde(default)]
    pub duration_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrapedMediaGroup {
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    /// "movie" | "tv"
    pub media_type: String,
    pub clean_query_title: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<u32>,
    pub overview: Option<String>,
    pub rating: Option<f64>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub tmdb_id: Option<u64>,
    #[serde(default)]
    pub badges: Vec<String>,
    /// For "movie", contains 1 entry; for "tv", contains sorted episodes across seasons
    pub episodes: Vec<ScrapedEpisodeItem>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSourcesPayload {
    pub sources: Vec<ExternalStorageSource>,
    pub groups: Vec<ScrapedMediaGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan_notice: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedExternalPlayback {
    pub kind: String,
    pub group: ScrapedMediaGroup,
    pub episode: ScrapedEpisodeItem,
    pub playback_url_or_path: String,
    pub start_position_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PersistedSourcesState {
    #[serde(default)]
    pub sources: Vec<PersistedSourceRecord>,
    #[serde(default)]
    pub groups: Vec<ScrapedMediaGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSourceRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub endpoint: String,
    pub username: Option<String>,
    pub encrypted_password: Option<String>,
    pub item_count: usize,
    pub last_scanned_ms: u64,
}

impl From<&PersistedSourceRecord> for ExternalStorageSource {
    fn from(r: &PersistedSourceRecord) -> Self {
        Self {
            id: r.id.clone(),
            name: r.name.clone(),
            kind: r.kind.clone(),
            endpoint: r.endpoint.clone(),
            username: r.username.clone(),
            encrypted_password: None,
            item_count: r.item_count,
            last_scanned_ms: r.last_scanned_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncableExternalSource {
    pub id: String,
    pub name: String,
    /// Portable "webdav" external source synced across devices
    pub kind: String,
    pub endpoint: String,
    pub username: Option<String>,
    /// Decrypted WebDAV password protected exclusively inside E2E ChaCha20-Poly1305 ciphertext
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmdbMatchCandidate {
    pub tmdb_id: u64,
    pub media_type: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<u32>,
    pub overview: Option<String>,
    pub rating: Option<f64>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct LocalNfoMeta {
    title: Option<String>,
    original_title: Option<String>,
    year: Option<u32>,
    overview: Option<String>,
    rating: Option<f64>,
    tmdb_id: Option<u64>,
}

#[derive(Debug, Clone)]
struct RawDiscoveredVideo {
    file_name: String,
    parent_folder: String,
    stream_target: String,
    file_size: u64,
    sibling_subtitles: Vec<String>,
    local_nfo: Option<LocalNfoMeta>,
    local_poster_path: Option<String>,
    local_fanart_path: Option<String>,
}

#[derive(Debug, Clone)]
struct ParsedFilenameMeta {
    clean_title: String,
    year: Option<u32>,
    season: Option<u32>,
    episode: Option<u32>,
    badges: Vec<String>,
}

#[derive(Debug, Clone)]
struct TmdbScrapedMeta {
    tmdb_id: u64,
    title: String,
    original_title: Option<String>,
    overview: Option<String>,
    year: Option<u32>,
    rating: Option<f64>,
    poster_url: Option<String>,
    backdrop_url: Option<String>,
}

pub struct ExternalSourceManager {
    store: AtomicJsonStore,
    state: RwLock<PersistedSourcesState>,
    storage: Arc<StorageManager>,
    proxy: Arc<ProxyManager>,
}

impl ExternalSourceManager {
    pub fn new(storage: Arc<StorageManager>, proxy: Arc<ProxyManager>) -> Arc<Self> {
        let store = AtomicJsonStore::new(storage.app_data_dir.join("external_sources.json"));
        let (loaded, _): (PersistedSourcesState, bool) = store.load_or_backup_default();

        Arc::new(Self {
            store,
            state: RwLock::new(loaded),
            storage,
            proxy,
        })
    }

    fn persist(&self) {
        let snap = self.state.read().clone();
        if let Err(err) = self.store.save_atomic(&snap) {
            eprintln!("[Lumina] Failed saving external_sources.json: {err}");
        }
    }

    pub fn list_all_raw_sources(&self) -> Vec<ExternalStorageSource> {
        self.state
            .read()
            .sources
            .iter()
            .map(ExternalStorageSource::from)
            .collect()
    }

    pub fn get_payload(&self) -> ExternalSourcesPayload {
        self.get_payload_with_notice(None)
    }

    pub fn search_groups(&self, query: &str, limit: usize) -> Vec<ScrapedMediaGroup> {
        let kw = query.trim().to_lowercase();
        if kw.is_empty() {
            return Vec::new();
        }
        let filter = self.storage.config.read().settings.content_filter.clone();
        let guard = self.state.read();
        guard
            .groups
            .iter()
            .filter(|g| !filter.is_scraped_group_hidden(g))
            .filter(|g| {
                g.title.to_lowercase().contains(&kw)
                    || g.clean_query_title.to_lowercase().contains(&kw)
                    || g.original_title
                        .as_deref()
                        .is_some_and(|ot| ot.to_lowercase().contains(&kw))
            })
            .take(limit)
            .map(normalize_group_image_urls)
            .collect()
    }

    /// Strict containment check ensuring `/__localimg/` can ONLY read images inside
    /// a mounted `local_or_smb` external source root (never arbitrary host files).
    pub fn is_path_within_mounted_local_sources(&self, candidate: &Path) -> bool {
        let Ok(canon_target) = fs::canonicalize(candidate) else {
            return false;
        };
        let guard = self.state.read();
        for src in guard.sources.iter().filter(|s| s.kind == "local_or_smb") {
            let root = Path::new(&src.endpoint);
            let root_dir = if root.is_file() {
                root.parent().unwrap_or(root)
            } else {
                root
            };
            if let Ok(canon_root) = fs::canonicalize(root_dir) {
                if canon_target.starts_with(&canon_root) {
                    return true;
                }
            }
        }
        false
    }

    fn get_payload_with_notice(&self, scan_notice: Option<String>) -> ExternalSourcesPayload {
        let filter = self.storage.config.read().settings.content_filter.clone();
        let guard = self.state.read();
        let sources = guard
            .sources
            .iter()
            .filter(|s| !filter.is_external_source_hidden(&s.id, &s.name))
            .map(ExternalStorageSource::from)
            .collect();
        let groups = guard
            .groups
            .iter()
            .filter(|g| !filter.is_scraped_group_hidden(g))
            .map(normalize_group_image_urls)
            .collect();
        ExternalSourcesPayload {
            sources,
            groups,
            scan_notice,
        }
    }

    pub fn get_source_basic_auth_header(&self, source_id: &str) -> Option<String> {
        let guard = self.state.read();
        let src = guard.sources.iter().find(|s| s.id == source_id)?;
        build_basic_auth(
            src.username.as_deref(),
            src.encrypted_password.as_deref(),
            self.storage.vault.as_ref(),
        )
    }

    /// Exports portable network storage sources (`webdav`, `openlist`, `smb`)
    /// solely for sealing inside the E2E ChaCha20-Poly1305 sync snapshot.
    pub fn export_syncable_sources(&self) -> Vec<SyncableExternalSource> {
        let guard = self.state.read();
        guard
            .sources
            .iter()
            .filter(|s| is_portable_network_source_kind(&s.kind))
            .map(|s| SyncableExternalSource {
                id: s.id.clone(),
                name: s.name.clone(),
                kind: s.kind.clone(),
                endpoint: s.endpoint.clone(),
                username: s.username.clone(),
                password: s
                    .encrypted_password
                    .as_deref()
                    .and_then(|enc| self.storage.open_secret(enc).ok()),
            })
            .collect()
    }

    /// Merges remote synced portable network sources (`webdav`, `openlist`, `smb`), re-encrypting
    /// passwords with this device's `SecretVault` and performing a bounded directory scan.
    pub async fn merge_synced_sources(&self, incoming: Vec<SyncableExternalSource>) -> usize {
        let mut new_ids_to_scan = Vec::new();
        {
            let mut guard = self.state.write();
            for rs in incoming {
                if !is_portable_network_source_kind(&rs.kind) {
                    continue;
                }
                let norm_ep = rs.endpoint.trim().trim_end_matches('/').to_ascii_lowercase();
                if norm_ep.is_empty() {
                    continue;
                }
                let enc_pw = rs
                    .password
                    .as_deref()
                    .filter(|p| !p.is_empty())
                    .and_then(|pw| self.storage.seal_secret(pw).ok());
                let norm_user = rs
                    .username
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map(str::to_string);

                let existing = guard.sources.iter_mut().find(|ls| {
                    ls.id == rs.id
                        || (ls.kind == rs.kind
                            && ls.endpoint.trim().trim_end_matches('/').to_ascii_lowercase()
                                == norm_ep
                            && ls.username.as_deref().unwrap_or("")
                                == norm_user.as_deref().unwrap_or(""))
                });

                if let Some(ex) = existing {
                    ex.name = rs.name;
                    ex.username = norm_user;
                    if enc_pw.is_some() {
                        ex.encrypted_password = enc_pw;
                    }
                    if ex.item_count == 0 {
                        new_ids_to_scan.push(ex.id.clone());
                    }
                } else {
                    let sid = rs.id;
                    guard.sources.push(PersistedSourceRecord {
                        id: sid.clone(),
                        name: rs.name,
                        kind: rs.kind,
                        endpoint: rs.endpoint.trim().to_string(),
                        username: norm_user,
                        encrypted_password: enc_pw,
                        item_count: 0,
                        last_scanned_ms: 0,
                    });
                    new_ids_to_scan.push(sid);
                }
            }
        }
        self.persist();

        for sid in new_ids_to_scan {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                self.rescan_source(&sid),
            )
            .await;
        }

        self.state.read().sources.len()
    }

    pub fn find_episode_for_playback(
        &self,
        group_id: &str,
        episode_id: Option<&str>,
    ) -> Option<(String, ScrapedMediaGroup, ScrapedEpisodeItem)> {
        let guard = self.state.read();
        let group = normalize_group_image_urls(guard.groups.iter().find(|g| g.id == group_id)?);
        let ep = if let Some(eid) = episode_id {
            group
                .episodes
                .iter()
                .find(|e| e.id == eid)
                .cloned()
                .or_else(|| group.episodes.first().cloned())?
        } else {
            group
                .episodes
                .iter()
                .find(|e| e.position_sec > 5.0 && (e.duration_sec <= 0.0 || e.position_sec < e.duration_sec * 0.94))
                .cloned()
                .or_else(|| group.episodes.first().cloned())?
        };
        let kind = guard
            .sources
            .iter()
            .find(|s| s.id == group.source_id)
            .map(|s| s.kind.clone())
            .unwrap_or_else(|| "local_or_smb".to_string());
        Some((kind, group, ep))
    }

    /// Resolves any external storage source (`webdav`, `openlist`, `smb`, or `local_or_smb`)
    /// into a ready-to-play local file path or authenticated local HTTP Range relay URL.
    pub async fn resolve_external_playback(
        &self,
        group_id: &str,
        episode_id: Option<&str>,
    ) -> Result<ResolvedExternalPlayback, String> {
        let (kind, group, ep) = self
            .find_episode_for_playback(group_id, episode_id)
            .ok_or_else(|| "未找到指定的外部媒体条目".to_string())?;

        let start_position_sec =
            if ep.duration_sec > 30.0 && ep.position_sec >= ep.duration_sec * 0.95 {
                0.0
            } else {
                ep.position_sec
            };
        let ext = Path::new(&ep.file_name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mkv")
            .to_string();

        let src_record = self
            .state
            .read()
            .sources
            .iter()
            .find(|s| s.id == group.source_id)
            .cloned();

        let playback_url_or_path = match kind.as_str() {
            "webdav" => {
                let auth = self.get_source_basic_auth_header(&group.source_id);
                self.proxy.register_authenticated_stream(
                    ep.stream_target.clone(),
                    "LuminaPlayer/0.5.0".to_string(),
                    auth,
                    Some(&ext),
                )
            }
            "openlist" => {
                let src = src_record
                    .ok_or_else(|| "未找到所属 OpenList / Alist 存储源".to_string())?;
                let plain_pw = src
                    .encrypted_password
                    .as_deref()
                    .and_then(|enc| self.storage.open_secret(enc).ok());
                let (raw_url, extra_headers, custom_ua) = resolve_openlist_file_stream(
                    self.proxy.api_client(),
                    &src.endpoint,
                    src.username.as_deref(),
                    plain_pw.as_deref(),
                    &ep.stream_target,
                )
                .await?;
                self.proxy.register_stream_with_headers(
                    raw_url,
                    custom_ua.unwrap_or_else(|| "LuminaPlayer/0.5.0".to_string()),
                    None,
                    extra_headers,
                    Some(&ext),
                )
            }
            "smb" => {
                let src = src_record.ok_or_else(|| "未找到所属 SMB 网络共享源".to_string())?;
                let plain_pw = src
                    .encrypted_password
                    .as_deref()
                    .and_then(|enc| self.storage.open_secret(enc).ok())
                    .unwrap_or_default();
                let smb_ep = parse_smb_endpoint(&src.endpoint)?;
                let effective_user = src
                    .username
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or(smb_ep.embedded_user)
                    .unwrap_or_else(|| "guest".to_string());
                let effective_pass = if !plain_pw.is_empty() {
                    plain_pw
                } else {
                    smb_ep.embedded_pass.unwrap_or_default()
                };
                let rel_path = extract_smb_target_path(&ep.stream_target, &src.id);
                self.proxy.register_smb_stream(
                    SmbStreamTarget {
                        host_port: smb_ep.host_port,
                        share: smb_ep.share,
                        path: rel_path,
                        username: effective_user,
                        password: effective_pass,
                    },
                    Some(&ext),
                )
            }
            _ => ep.stream_target.clone(),
        };

        Ok(ResolvedExternalPlayback {
            kind,
            group,
            episode: ep,
            playback_url_or_path,
            start_position_sec,
        })
    }

    pub fn update_watch_progress(
        &self,
        group_id: &str,
        episode_id: &str,
        position_sec: f64,
        duration_sec: f64,
    ) {
        let mut changed = false;
        {
            let mut guard = self.state.write();
            if let Some(grp) = guard.groups.iter_mut().find(|g| g.id == group_id) {
                if let Some(ep) = grp.episodes.iter_mut().find(|e| e.id == episode_id) {
                    ep.position_sec = position_sec.max(0.0);
                    if duration_sec > 0.5 {
                        ep.duration_sec = duration_sec;
                    }
                    grp.updated_at_ms = now_ms();
                    changed = true;
                }
            }
        }
        if changed {
            self.persist();
        }
    }

    pub async fn add_and_scan_source(
        &self,
        name: String,
        kind: String,
        endpoint: String,
        username: Option<String>,
        password: Option<String>,
    ) -> Result<ExternalSourcesPayload, String> {
        let trimmed_ep = endpoint.trim().to_string();
        if trimmed_ep.is_empty() {
            return Err("请输入目录路径或 WebDAV 地址".to_string());
        }

        let enc_pw = match password.filter(|p| !p.is_empty()) {
            Some(pw) => Some(self.storage.seal_secret(&pw)?),
            None => None,
        };

        let source_id = Uuid::new_v4().to_string();
        let display_name = if !name.trim().is_empty() {
            name.trim().to_string()
        } else if kind == "webdav" {
            "WebDAV 挂载源".to_string()
        } else if kind == "openlist" {
            "OpenList / Alist 直连源".to_string()
        } else if kind == "smb" {
            "SMB 局域网共享".to_string()
        } else {
            Path::new(&trimmed_ep)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("本地 / SMB 媒体夹")
                .to_string()
        };

        let record = PersistedSourceRecord {
            id: source_id.clone(),
            name: display_name,
            kind,
            endpoint: trimmed_ep,
            username: username.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()),
            encrypted_password: enc_pw,
            item_count: 0,
            last_scanned_ms: 0,
        };

        self.state.write().sources.push(record);
        self.persist();

        match self.rescan_source(&source_id).await {
            Ok(payload) => Ok(payload),
            Err(err) => {
                self.state.write().sources.retain(|s| s.id != source_id);
                self.persist();
                Err(err)
            }
        }
    }

    pub fn remove_source(&self, source_id: &str) -> ExternalSourcesPayload {
        {
            let mut guard = self.state.write();
            guard.sources.retain(|s| s.id != source_id);
            guard.groups.retain(|g| g.source_id != source_id);
        }
        self.persist();
        self.get_payload()
    }

    pub async fn rescan_source(&self, source_id: &str) -> Result<ExternalSourcesPayload, String> {
        let src = self
            .state
            .read()
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .cloned()
            .ok_or_else(|| "未找到指定的存储源".to_string())?;

        let (raw_videos, scan_notice) = match src.kind.as_str() {
            "webdav" => {
                let auth = build_basic_auth(
                    src.username.as_deref(),
                    src.encrypted_password.as_deref(),
                    self.storage.vault.as_ref(),
                );
                scan_webdav_directory(self.proxy.api_client(), &src.endpoint, auth.as_deref())
                    .await?
            }
            "openlist" => {
                let plain_pw = src
                    .encrypted_password
                    .as_deref()
                    .and_then(|enc| self.storage.open_secret(enc).ok());
                scan_openlist_directory(
                    self.proxy.api_client(),
                    &src.id,
                    &src.endpoint,
                    src.username.as_deref(),
                    plain_pw.as_deref(),
                )
                .await?
            }
            "smb" => {
                let plain_pw = src
                    .encrypted_password
                    .as_deref()
                    .and_then(|enc| self.storage.open_secret(enc).ok());
                scan_smb_directory(
                    &src.id,
                    &src.endpoint,
                    src.username.as_deref(),
                    plain_pw.as_deref(),
                )
                .await?
            }
            _ => {
                let ep_clone = src.endpoint.clone();
                tokio::task::spawn_blocking(move || scan_local_or_smb_directory(&ep_clone))
                    .await
                    .map_err(|e| e.to_string())??
            }
        };

        // Preserve watch progress AND previously scraped TMDB metadata across rescans
        let (prev_progress, prev_tmdb) = {
            let guard = self.state.read();
            let mut prog_map = HashMap::new();
            let mut tmdb_map: HashMap<String, TmdbScrapedMeta> = HashMap::new();
            for g in guard.groups.iter().filter(|g| g.source_id == source_id) {
                for ep in &g.episodes {
                    prog_map.insert(ep.stream_target.clone(), (ep.position_sec, ep.duration_sec));
                }
                if let Some(tid) = g.tmdb_id {
                    let meta = TmdbScrapedMeta {
                        tmdb_id: tid,
                        title: g.title.clone(),
                        original_title: g.original_title.clone(),
                        overview: g.overview.clone(),
                        year: g.year,
                        rating: g.rating,
                        poster_url: g.poster_url.clone(),
                        backdrop_url: g.backdrop_url.clone(),
                    };
                    let exact_key = format!(
                        "{}::{}::{:?}",
                        g.media_type,
                        g.clean_query_title.trim().to_lowercase(),
                        g.year
                    );
                    let loose_key = format!(
                        "{}::{}",
                        g.media_type,
                        g.clean_query_title.trim().to_lowercase()
                    );
                    tmdb_map.insert(exact_key, meta.clone());
                    tmdb_map.entry(loose_key).or_insert(meta);
                }
            }
            (prog_map, tmdb_map)
        };

        let mut groups = build_media_groups(&src.id, &src.name, raw_videos, &prev_progress);

        // Reuse existing TMDB metadata first so rescans only query newly added titles
        // (and preserve local .nfo metadata / local poster.jpg & fanart.jpg when already present!)
        for g in &mut groups {
            let exact_key = format!(
                "{}::{}::{:?}",
                g.media_type,
                g.clean_query_title.trim().to_lowercase(),
                g.year
            );
            let loose_key = format!(
                "{}::{}",
                g.media_type,
                g.clean_query_title.trim().to_lowercase()
            );
            if let Some(cached) = prev_tmdb.get(&exact_key).or_else(|| prev_tmdb.get(&loose_key)) {
                if g.tmdb_id.is_none() {
                    g.tmdb_id = Some(cached.tmdb_id);
                }
                if g.overview.is_none() {
                    g.title = cached.title.clone();
                    g.original_title = cached.original_title.clone();
                    g.overview = cached.overview.clone();
                    if cached.year.is_some() {
                        g.year = cached.year;
                    }
                    g.rating = cached.rating;
                }
                if g.poster_url.is_none() {
                    g.poster_url = cached.poster_url.clone();
                }
                if g.backdrop_url.is_none() {
                    g.backdrop_url = cached.backdrop_url.clone();
                }
            }
        }

        // Incremental TMDB scraping only for groups still missing metadata & artwork
        let tmdb_key = self
            .storage
            .config
            .read()
            .settings
            .tmdb_api_key
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(api_key) = tmdb_key {
            enrich_groups_with_tmdb(self.proxy.api_client(), &api_key, &mut groups, true).await;
        }

        let group_count = groups.len();
        {
            let mut guard = self.state.write();
            guard.groups.retain(|g| g.source_id != source_id);
            guard.groups.extend(groups);
            if let Some(s) = guard.sources.iter_mut().find(|s| s.id == source_id) {
                s.item_count = group_count;
                s.last_scanned_ms = now_ms();
            }
        }
        self.persist();
        Ok(self.get_payload_with_notice(scan_notice))
    }

    pub async fn rescrape_all_with_tmdb(&self) -> Result<ExternalSourcesPayload, String> {
        let tmdb_key = self
            .storage
            .config
            .read()
            .settings
            .tmdb_api_key
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "请先在「设置」中填入 TMDB API Key 或 Read Access Token".to_string())?;

        let mut groups = self.state.read().groups.clone();
        if groups.is_empty() {
            return Ok(self.get_payload());
        }
        enrich_groups_with_tmdb(self.proxy.api_client(), &tmdb_key, &mut groups, false).await;
        self.state.write().groups = groups;
        self.persist();
        Ok(self.get_payload())
    }

    pub async fn search_tmdb_candidates(
        &self,
        media_type: &str,
        query: &str,
        year: Option<u32>,
    ) -> Result<Vec<TmdbMatchCandidate>, String> {
        let tmdb_key = self
            .storage
            .config
            .read()
            .settings
            .tmdb_api_key
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "请先在「设置」中填入 TMDB API Key 或 Read Access Token".to_string())?;
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        Ok(query_tmdb_candidates(
            self.proxy.api_client(),
            &tmdb_key,
            media_type,
            trimmed,
            year,
        )
        .await)
    }

    pub fn apply_manual_tmdb_match(
        &self,
        group_id: &str,
        candidate: TmdbMatchCandidate,
    ) -> Result<ExternalSourcesPayload, String> {
        {
            let mut guard = self.state.write();
            let grp = guard
                .groups
                .iter_mut()
                .find(|g| g.id == group_id)
                .ok_or_else(|| "未找到目标媒体条目".to_string())?;
            grp.tmdb_id = Some(candidate.tmdb_id);
            grp.title = candidate.title;
            grp.original_title = candidate.original_title;
            if candidate.year.is_some() {
                grp.year = candidate.year;
            }
            grp.overview = candidate.overview;
            grp.rating = candidate.rating;
            if candidate.poster_url.is_some() {
                grp.poster_url = candidate.poster_url;
            }
            if candidate.backdrop_url.is_some() {
                grp.backdrop_url = candidate.backdrop_url;
            }
            grp.updated_at_ms = now_ms();
        }
        self.persist();
        Ok(self.get_payload())
    }
}

fn build_basic_auth(
    username: Option<&str>,
    encrypted_pw: Option<&str>,
    vault: &dyn SecretVault,
) -> Option<String> {
    let user = username?.trim();
    if user.is_empty() {
        return None;
    }
    let pw = encrypted_pw
        .and_then(|enc| vault.open(enc).ok())
        .unwrap_or_default();
    let token = BASE64.encode(format!("{user}:{pw}"));
    Some(format!("Basic {token}"))
}

fn scan_local_or_smb_directory(
    root_str: &str,
) -> Result<(Vec<RawDiscoveredVideo>, Option<String>), String> {
    let root = PathBuf::from(root_str);
    if !root.exists() {
        return Err(format!("无法访问路径：{root_str}"));
    }

    if root.is_file() {
        if !is_supported_video_path(root_str) {
            return Err("所选文件不是受支持的视频格式".to_string());
        }
        let fname = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("video.mkv")
            .to_string();
        let parent_name = root
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let size = fs::metadata(&root).map(|m| m.len()).unwrap_or(0);
        let parsed = parse_media_filename(&fname, &parent_name);
        let (local_nfo, local_poster_path, local_fanart_path) = probe_local_nfo_and_artwork(
            &root,
            LocalArtworkScope {
                is_tv_episode: parsed.episode.is_some(),
                allow_shared_movie_files: false,
                allow_parent_show_dir: false,
            },
        );
        return Ok((
            vec![RawDiscoveredVideo {
                file_name: fname,
                parent_folder: parent_name,
                stream_target: root.display().to_string(),
                file_size: size,
                sibling_subtitles: find_local_sibling_subtitles(&root),
                local_nfo,
                local_poster_path,
                local_fanart_path,
            }],
            None,
        ));
    }

    const MAX_LOCAL_FILES: usize = 1500;
    const MAX_LOCAL_DEPTH: usize = 5;

    let mut discovered = Vec::new();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    let mut truncated = false;
    queue.push_back((root, 0));

    while let Some((dir, depth)) = queue.pop_front() {
        if discovered.len() >= MAX_LOCAL_FILES {
            truncated = true;
            break;
        }
        if depth > MAX_LOCAL_DEPTH {
            truncated = true;
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };

        let parent_label = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        let mut dir_videos: Vec<(PathBuf, String, u64)> = Vec::new();
        let mut dir_subs: Vec<(String, String)> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name_owned) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
            else {
                continue;
            };
            if name_owned.starts_with('.')
                || name_owned.starts_with('$')
                || name_owned.eq_ignore_ascii_case("System Volume Information")
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                queue.push_back((path, depth + 1));
            } else if meta.is_file() {
                let full_str = path.display().to_string();
                if is_supported_video_path(&full_str) {
                    dir_videos.push((path, name_owned, meta.len()));
                } else if is_subtitle_filename(&name_owned) {
                    dir_subs.push((name_owned.to_ascii_lowercase(), full_str));
                }
            }
        }

        let mut distinct_movies: std::collections::HashSet<(String, Option<u32>)> =
            std::collections::HashSet::new();
        let mut has_tv_episodes = false;
        for (_, vname, _) in &dir_videos {
            let pm = parse_media_filename(vname, &parent_label);
            if pm.episode.is_some() {
                has_tv_episodes = true;
            } else {
                distinct_movies.insert((pm.clean_title.trim().to_lowercase(), pm.year));
            }
        }
        let is_dedicated_single_movie_dir = !has_tv_episodes && distinct_movies.len() == 1;

        for (vpath, vname, vsize) in dir_videos {
            if discovered.len() >= MAX_LOCAL_FILES {
                truncated = true;
                break;
            }
            let stem_lower = Path::new(&vname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let matched_subs: Vec<String> = dir_subs
                .iter()
                .filter(|(sub_lower, _)| subtitle_matches_video_stem(sub_lower, &stem_lower))
                .map(|(_, full)| full.clone())
                .collect();

            let parsed_item = parse_media_filename(&vname, &parent_label);
            let is_tv_ep = parsed_item.episode.is_some();
            let (local_nfo, local_poster_path, local_fanart_path) = probe_local_nfo_and_artwork(
                &vpath,
                LocalArtworkScope {
                    is_tv_episode: is_tv_ep,
                    allow_shared_movie_files: !is_tv_ep && is_dedicated_single_movie_dir,
                    allow_parent_show_dir: is_tv_ep && depth > 0,
                },
            );
            discovered.push(RawDiscoveredVideo {
                file_name: vname,
                parent_folder: parent_label.clone(),
                stream_target: vpath.display().to_string(),
                file_size: vsize,
                sibling_subtitles: matched_subs,
                local_nfo,
                local_poster_path,
                local_fanart_path,
            });
        }
    }

    let notice = if truncated {
        Some(format!(
            "目录层级较深或视频超过 {MAX_LOCAL_FILES} 个上限，当前已加载前 {} 个媒体文件",
            discovered.len()
        ))
    } else {
        None
    };

    Ok((discovered, notice))
}

pub fn find_local_sibling_subtitles(video_path: &Path) -> Vec<String> {
    let Some(dir) = video_path.parent() else {
        return Vec::new();
    };
    let stem_lower = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if stem_lower.is_empty() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut subs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            let nl = name.to_ascii_lowercase();
            if is_subtitle_filename(&nl) && subtitle_matches_video_stem(&nl, &stem_lower) {
                subs.push(p.display().to_string());
            }
        }
    }
    subs
}

async fn scan_webdav_directory(
    client: &reqwest::Client,
    endpoint_raw: &str,
    basic_auth: Option<&str>,
) -> Result<(Vec<RawDiscoveredVideo>, Option<String>), String> {
    const MAX_WEBDAV_DIRS: usize = 100;
    const MAX_WEBDAV_FILES: usize = 1500;
    const MAX_WEBDAV_DEPTH: usize = 5;

    let base_str = if endpoint_raw.ends_with('/') {
        endpoint_raw.to_string()
    } else {
        format!("{endpoint_raw}/")
    };
    let root_url = Url::parse(&base_str).map_err(|e| format!("无效的 WebDAV URL: {e}"))?;
    let propfind_method = Method::from_bytes(b"PROPFIND").unwrap();
    let propfind_body = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/></D:prop></D:propfind>"#;

    let mut discovered = Vec::new();
    let mut queue: VecDeque<(Url, usize)> = VecDeque::new();
    let mut visited_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    queue.push_back((root_url, 0));

    let mut scanned_dirs = 0usize;
    let mut truncated = false;

    while let Some((dir_url, depth)) = queue.pop_front() {
        if scanned_dirs >= MAX_WEBDAV_DIRS || discovered.len() >= MAX_WEBDAV_FILES {
            truncated = true;
            break;
        }
        if depth > MAX_WEBDAV_DEPTH {
            truncated = true;
            continue;
        }
        let norm_curr_path = percent_decode_utf8(dir_url.path()).trim_end_matches('/').to_string();
        if !visited_paths.insert(norm_curr_path.clone()) {
            continue;
        }
        scanned_dirs += 1;

        let mut req = client
            .request(propfind_method.clone(), dir_url.clone())
            .header("Depth", "1")
            .header(CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(propfind_body);
        if let Some(auth) = basic_auth {
            req = req.header(AUTHORIZATION, auth);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                if depth == 0 {
                    return Err(format!("连接 WebDAV 服务失败: {e}"));
                }
                continue;
            }
        };

        if !resp.status().is_success() && resp.status().as_u16() != 207 {
            if depth == 0 {
                return Err(format!(
                    "WebDAV PROPFIND 鉴权或路径错误 (HTTP {})",
                    resp.status()
                ));
            }
            continue;
        }

        let xml = resp.text().await.unwrap_or_default();
        let entries = parse_webdav_propfind_xml(&xml);

        let folder_label = norm_curr_path
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();

        let mut dir_videos: Vec<(String, String, u64)> = Vec::new();
        let mut dir_subs: Vec<(String, String)> = Vec::new();

        for (href, is_dir, size) in entries {
            let Ok(target_url) = dir_url.join(&href) else {
                continue;
            };
            let decoded_path = percent_decode_utf8(target_url.path())
                .trim_end_matches('/')
                .to_string();
            if decoded_path == norm_curr_path || decoded_path.is_empty() {
                continue;
            }
            let file_name = decoded_path
                .rsplit('/')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if file_name.is_empty() || file_name.starts_with('.') {
                continue;
            }

            if is_dir {
                let mut child_dir = target_url;
                if !child_dir.path().ends_with('/') {
                    let next_p = format!("{}/", child_dir.path());
                    child_dir.set_path(&next_p);
                }
                queue.push_back((child_dir, depth + 1));
            } else if is_supported_video_path(&file_name) {
                dir_videos.push((file_name, target_url.to_string(), size));
            } else if is_subtitle_filename(&file_name) {
                dir_subs.push((file_name.to_ascii_lowercase(), target_url.to_string()));
            }
        }

        for (vname, vurl, vsize) in dir_videos {
            if discovered.len() >= MAX_WEBDAV_FILES {
                truncated = true;
                break;
            }
            let stem_lower = Path::new(&vname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let matched_subs: Vec<String> = dir_subs
                .iter()
                .filter(|(sl, _)| subtitle_matches_video_stem(sl, &stem_lower))
                .map(|(_, u)| u.clone())
                .collect();

            discovered.push(RawDiscoveredVideo {
                file_name: vname,
                parent_folder: folder_label.clone(),
                stream_target: vurl,
                file_size: vsize,
                sibling_subtitles: matched_subs,
                local_nfo: None,
                local_poster_path: None,
                local_fanart_path: None,
            });
        }
    }

    if discovered.is_empty() {
        return Err("连接成功，但未在该目录下扫描到视频文件".to_string());
    }

    let notice = if truncated {
        Some(format!(
            "WebDAV 目录较大（已扫描 {scanned_dirs} 个目录、加载前 {} 个视频），建议挂载更具体的媒体子目录",
            discovered.len()
        ))
    } else {
        None
    };

    Ok((discovered, notice))
}

/// Namespace-agnostic streaming WebDAV `PROPFIND` XML parser using `quick-xml`.
/// Supports any DAV prefix (`D:`, `d:`, `dav:`, `ns0:`, `lp1:`, or default namespace) and
/// properly unescapes XML character/general entity references (`&amp;`, `&#38;`, etc.) in `<href>`.
fn parse_webdav_propfind_xml(xml: &str) -> Vec<(String, bool, u64)> {
    #[derive(Default)]
    struct ResponseAcc {
        href: String,
        is_dir: bool,
        size_raw: String,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ActiveField {
        None,
        Href,
        ContentLength,
    }

    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut current: Option<ResponseAcc> = None;
    let mut active_field = ActiveField::None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let local = e.local_name();
                let name: &str = local.as_ref();
                if name.eq_ignore_ascii_case("response") {
                    current = Some(ResponseAcc::default());
                    active_field = ActiveField::None;
                } else if current.is_some() {
                    if name.eq_ignore_ascii_case("collection") {
                        if let Some(acc) = current.as_mut() {
                            acc.is_dir = true;
                        }
                    } else if name.eq_ignore_ascii_case("href") {
                        active_field = ActiveField::Href;
                    } else if name.eq_ignore_ascii_case("getcontentlength") {
                        active_field = ActiveField::ContentLength;
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                if let Some(acc) = current.as_mut() {
                    let local = e.local_name();
                    let name: &str = local.as_ref();
                    if name.eq_ignore_ascii_case("collection") {
                        acc.is_dir = true;
                    }
                }
            }
            Ok(Event::Text(ref t)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let decoded: &str = t.as_ref();
                        let unescaped = quick_xml::escape::unescape(decoded)
                            .map(|c| c.into_owned())
                            .unwrap_or_else(|_| decoded.to_owned());
                        match active_field {
                            ActiveField::Href => acc.href.push_str(&unescaped),
                            ActiveField::ContentLength => acc.size_raw.push_str(&unescaped),
                            ActiveField::None => {}
                        }
                    }
                }
            }
            Ok(Event::CData(ref c)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let decoded: &str = c.as_ref();
                        match active_field {
                            ActiveField::Href => acc.href.push_str(decoded),
                            ActiveField::ContentLength => acc.size_raw.push_str(decoded),
                            ActiveField::None => {}
                        }
                    }
                }
            }
            Ok(Event::GeneralRef(ref g)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let ref_name: &str = g.as_ref();
                        if let Some(ch_str) = resolve_xml_general_ref(ref_name) {
                            match active_field {
                                ActiveField::Href => acc.href.push_str(&ch_str),
                                ActiveField::ContentLength => acc.size_raw.push_str(&ch_str),
                                ActiveField::None => {}
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let local = e.local_name();
                let name: &str = local.as_ref();
                if name.eq_ignore_ascii_case("href")
                    || name.eq_ignore_ascii_case("getcontentlength")
                {
                    active_field = ActiveField::None;
                } else if name.eq_ignore_ascii_case("response") {
                    if let Some(acc) = current.take() {
                        let href_trimmed = acc.href.trim().to_string();
                        if !href_trimmed.is_empty() {
                            let size = acc.size_raw.trim().parse::<u64>().unwrap_or(0);
                            out.push((href_trimmed, acc.is_dir, size));
                        }
                    }
                    active_field = ActiveField::None;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    out
}

fn resolve_xml_general_ref(ref_name: &str) -> Option<String> {
    if let Some(hex) = ref_name
        .strip_prefix("#x")
        .or_else(|| ref_name.strip_prefix("#X"))
    {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    if let Some(dec) = ref_name.strip_prefix('#') {
        return dec
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    match ref_name {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ => None,
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_subtitle_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".ass")
        || lower.ends_with(".ssa")
        || lower.ends_with(".srt")
        || lower.ends_with(".vtt")
        || lower.ends_with(".sup")
}

fn build_media_groups(
    source_id: &str,
    source_name: &str,
    raw_videos: Vec<RawDiscoveredVideo>,
    prev_progress: &HashMap<String, (f64, f64)>,
) -> Vec<ScrapedMediaGroup> {
    let mut tv_map: HashMap<String, ScrapedMediaGroup> = HashMap::new();
    let mut movie_map: HashMap<String, ScrapedMediaGroup> = HashMap::new();

    for vid in raw_videos {
        let meta = parse_media_filename(&vid.file_name, &vid.parent_folder);
        let (pos_sec, dur_sec) = prev_progress
            .get(&vid.stream_target)
            .copied()
            .unwrap_or((0.0, 0.0));

        let mut ep_hasher = Md5::new();
        ep_hasher.update(format!("{source_id}_{}", vid.stream_target).as_bytes());
        let ep_id = hex::encode(ep_hasher.finalize())[..16].to_string();

        let local_poster_url = vid
            .local_poster_path
            .as_deref()
            .map(wrap_local_image_url);
        let local_backdrop_url = vid
            .local_fanart_path
            .as_deref()
            .map(wrap_local_image_url);

        if let Some(ep_num) = meta.episode {
            let s_num = meta.season.unwrap_or(1);
            let norm_key = format!(
                "{}::{}",
                source_id,
                meta.clean_title.trim().to_lowercase()
            );

            let group = tv_map.entry(norm_key).or_insert_with(|| {
                let mut gh = Md5::new();
                gh.update(format!("tv_{source_id}_{}", meta.clean_title.to_lowercase()).as_bytes());
                let gid = hex::encode(gh.finalize())[..16].to_string();
                ScrapedMediaGroup {
                    id: gid,
                    source_id: source_id.to_string(),
                    source_name: source_name.to_string(),
                    media_type: "tv".to_string(),
                    clean_query_title: meta.clean_title.clone(),
                    title: meta.clean_title.clone(),
                    original_title: None,
                    year: meta.year,
                    overview: None,
                    rating: None,
                    poster_url: None,
                    backdrop_url: None,
                    tmdb_id: None,
                    badges: meta.badges.clone(),
                    episodes: Vec::new(),
                    updated_at_ms: now_ms(),
                }
            });

            if group.year.is_none() && meta.year.is_some() {
                group.year = meta.year;
            }
            apply_local_nfo_and_art_to_group(
                group,
                vid.local_nfo.as_ref(),
                local_poster_url.as_deref(),
                local_backdrop_url.as_deref(),
            );

            group.episodes.push(ScrapedEpisodeItem {
                id: ep_id,
                title: format!("第 {s_num} 季 · 第 {ep_num} 集"),
                file_name: vid.file_name,
                season_number: s_num,
                episode_number: ep_num,
                stream_target: vid.stream_target,
                file_size: vid.file_size,
                sibling_subtitles: vid.sibling_subtitles,
                badges: meta.badges,
                position_sec: pos_sec,
                duration_sec: dur_sec,
            });
        } else {
            // Auto-group multi-version copies of the same movie (e.g. 4K DoVi + 1080p) under one card!
            let movie_key = format!(
                "{}::{}::{:?}",
                source_id,
                meta.clean_title.trim().to_lowercase(),
                meta.year
            );
            let group = movie_map.entry(movie_key).or_insert_with(|| {
                let mut gh = Md5::new();
                gh.update(
                    format!(
                        "mv_{source_id}_{}_{:?}",
                        meta.clean_title.to_lowercase(),
                        meta.year
                    )
                    .as_bytes(),
                );
                let gid = hex::encode(gh.finalize())[..16].to_string();
                ScrapedMediaGroup {
                    id: gid,
                    source_id: source_id.to_string(),
                    source_name: source_name.to_string(),
                    media_type: "movie".to_string(),
                    clean_query_title: meta.clean_title.clone(),
                    title: meta.clean_title.clone(),
                    original_title: None,
                    year: meta.year,
                    overview: None,
                    rating: None,
                    poster_url: None,
                    backdrop_url: None,
                    tmdb_id: None,
                    badges: meta.badges.clone(),
                    episodes: Vec::new(),
                    updated_at_ms: now_ms(),
                }
            });

            apply_local_nfo_and_art_to_group(
                group,
                vid.local_nfo.as_ref(),
                local_poster_url.as_deref(),
                local_backdrop_url.as_deref(),
            );
            for b in &meta.badges {
                if !group.badges.contains(b) {
                    group.badges.push(b.clone());
                }
            }

            let ver_idx = (group.episodes.len() + 1) as u32;
            let ver_label = if meta.badges.is_empty() {
                vid.file_name.clone()
            } else {
                format!("{} · {}", meta.badges.join(" / "), vid.file_name)
            };

            group.episodes.push(ScrapedEpisodeItem {
                id: ep_id,
                title: ver_label,
                file_name: vid.file_name,
                season_number: 1,
                episode_number: ver_idx,
                stream_target: vid.stream_target,
                file_size: vid.file_size,
                sibling_subtitles: vid.sibling_subtitles,
                badges: meta.badges,
                position_sec: pos_sec,
                duration_sec: dur_sec,
            });
        }
    }

    let mut all_groups: Vec<ScrapedMediaGroup> = tv_map
        .into_values()
        .map(|mut g| {
            g.episodes
                .sort_by_key(|e| (e.season_number, e.episode_number));
            g
        })
        .collect();
    all_groups.extend(movie_map.into_values());
    all_groups.sort_by(|a, b| a.title.cmp(&b.title));
    all_groups
}

fn apply_local_nfo_and_art_to_group(
    group: &mut ScrapedMediaGroup,
    nfo: Option<&LocalNfoMeta>,
    poster_url: Option<&str>,
    backdrop_url: Option<&str>,
) {
    if let Some(n) = nfo {
        if let Some(t) = n.title.as_deref().filter(|s| !s.trim().is_empty()) {
            group.title = t.trim().to_string();
        }
        if group.original_title.is_none() && n.original_title.is_some() {
            group.original_title = n.original_title.clone();
        }
        if group.year.is_none() && n.year.is_some() {
            group.year = n.year;
        }
        if group.overview.is_none() && n.overview.is_some() {
            group.overview = n.overview.clone();
        }
        if group.rating.is_none() && n.rating.is_some() {
            group.rating = n.rating;
        }
        if group.tmdb_id.is_none() && n.tmdb_id.is_some() {
            group.tmdb_id = n.tmdb_id;
        }
    }
    if group.poster_url.is_none() {
        if let Some(p) = poster_url {
            group.poster_url = Some(p.to_string());
        }
    }
    if group.backdrop_url.is_none() {
        if let Some(b) = backdrop_url {
            group.backdrop_url = Some(b.to_string());
        }
    }
}

#[derive(Clone, Copy)]
struct LocalArtworkScope {
    is_tv_episode: bool,
    /// True only when a directory holds a single logical movie (including multi-version copies),
    /// preventing flat multi-movie directories from sharing one stray `movie.nfo` or `poster.jpg`.
    allow_shared_movie_files: bool,
    /// True only for TV episodes inside subfolders (`depth > 0`) so `../tvshow.nfo` & `../poster.jpg`
    /// never escape outside the mounted external source root.
    allow_parent_show_dir: bool,
}

fn probe_local_nfo_and_artwork(
    video_path: &Path,
    scope: LocalArtworkScope,
) -> (Option<LocalNfoMeta>, Option<String>, Option<String>) {
    let Some(dir) = video_path.parent() else {
        return (None, None, None);
    };
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let parent_dir = if scope.allow_parent_show_dir {
        dir.parent()
    } else {
        None
    };

    let mut nfo_candidates = Vec::new();
    if scope.is_tv_episode {
        nfo_candidates.push(dir.join("tvshow.nfo"));
        if let Some(pd) = parent_dir {
            nfo_candidates.push(pd.join("tvshow.nfo"));
        }
    } else {
        if !stem.is_empty() {
            nfo_candidates.push(dir.join(format!("{stem}.nfo")));
        }
        if scope.allow_shared_movie_files {
            nfo_candidates.push(dir.join("movie.nfo"));
        }
    }
    let nfo_meta = nfo_candidates.into_iter().find_map(|p| {
        if p.is_file() {
            fs::read_to_string(&p)
                .ok()
                .and_then(|txt| parse_kodi_nfo_xml(&txt))
        } else {
            None
        }
    });

    let stem_poster_names = if stem.is_empty() {
        Vec::new()
    } else {
        vec![
            format!("{stem}-poster.jpg"),
            format!("{stem}-poster.png"),
            format!("{stem}-poster.webp"),
        ]
    };
    let shared_poster_names = [
        "poster.jpg",
        "poster.png",
        "poster.webp",
        "folder.jpg",
        "cover.jpg",
    ];

    let stem_fanart_names = if stem.is_empty() {
        Vec::new()
    } else {
        vec![
            format!("{stem}-fanart.jpg"),
            format!("{stem}-fanart.png"),
            format!("{stem}-backdrop.jpg"),
            format!("{stem}-backdrop.png"),
        ]
    };
    let shared_fanart_names = [
        "fanart.jpg",
        "fanart.png",
        "backdrop.jpg",
        "backdrop.png",
    ];

    let find_img = |stem_names: &[String], shared_names: &[&str]| -> Option<String> {
        for name in stem_names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p.display().to_string());
            }
        }
        if scope.is_tv_episode || scope.allow_shared_movie_files {
            for base in [Some(dir), parent_dir].into_iter().flatten() {
                for name in shared_names {
                    let p = base.join(name);
                    if p.is_file() {
                        return Some(p.display().to_string());
                    }
                }
            }
        }
        None
    };

    (
        nfo_meta,
        find_img(&stem_poster_names, &shared_poster_names),
        find_img(&stem_fanart_names, &shared_fanart_names),
    )
}

/// Parses Kodi / Emby / Jellyfin standard `<movie>` or `<tvshow>` `.nfo` XML files
/// (including both legacy `<rating>` and Kodi v18+ `<ratings><rating><value>` blocks,
/// while rejecting `<episodedetails>` files so episode titles never overwrite show titles).
fn parse_kodi_nfo_xml(xml: &str) -> Option<LocalNfoMeta> {
    let mut reader = Reader::from_str(xml);
    let mut meta = LocalNfoMeta::default();
    let mut root_tag = String::new();
    let mut current_tag = String::new();
    let mut inside_rating_block = false;
    let mut rating_scale_max: f64 = 10.0;
    let mut current_uniqueid_is_tmdb = false;
    let mut buf_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let local = e.local_name();
                let local_str: &str = local.as_ref();
                let name = local_str.to_ascii_lowercase();
                if root_tag.is_empty() {
                    root_tag = name.clone();
                    if root_tag == "episodedetails" {
                        return None;
                    }
                }
                current_tag = name.clone();
                buf_text.clear();
                current_uniqueid_is_tmdb = false;
                if name == "rating" {
                    inside_rating_block = true;
                    rating_scale_max = 10.0;
                    for attr in e.attributes().flatten() {
                        let key_local = attr.key.local_name();
                        let key: &str = key_local.as_ref();
                        let raw_v: &str = attr.value.as_ref();
                        if key.eq_ignore_ascii_case("max") {
                            if let Ok(m) = raw_v.trim().parse::<f64>() {
                                if m > 0.0 {
                                    rating_scale_max = m;
                                }
                            }
                        }
                    }
                } else if name == "uniqueid" {
                    for attr in e.attributes().flatten() {
                        let key_local = attr.key.local_name();
                        let key: &str = key_local.as_ref();
                        let raw_v: &str = attr.value.as_ref();
                        if key.eq_ignore_ascii_case("type") && raw_v.eq_ignore_ascii_case("tmdb") {
                            current_uniqueid_is_tmdb = true;
                        }
                    }
                }
            }
            Ok(Event::Text(ref t)) => {
                if !current_tag.is_empty() {
                    let s: &str = t.as_ref();
                    let unescaped = quick_xml::escape::unescape(s)
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| s.to_owned());
                    buf_text.push_str(&unescaped);
                }
            }
            Ok(Event::CData(ref c)) => {
                if !current_tag.is_empty() {
                    let s: &str = c.as_ref();
                    buf_text.push_str(s);
                }
            }
            Ok(Event::End(ref e)) => {
                let local = e.local_name();
                let local_str: &str = local.as_ref();
                let name = local_str.to_ascii_lowercase();
                if name == current_tag {
                    let val = buf_text.trim();
                    if !val.is_empty() {
                        match name.as_str() {
                            "title" if meta.title.is_none() => meta.title = Some(val.to_string()),
                            "originaltitle" if meta.original_title.is_none() => {
                                meta.original_title = Some(val.to_string())
                            }
                            "year" if meta.year.is_none() => {
                                meta.year =
                                    val.parse::<u32>().ok().filter(|y| (1900..=2100).contains(y));
                            }
                            "plot" | "outline" if meta.overview.is_none() => {
                                meta.overview = Some(val.to_string());
                            }
                            "rating" | "value"
                                if (name == "rating" || inside_rating_block)
                                    && meta.rating.is_none() =>
                            {
                                if let Ok(r) = val.parse::<f64>() {
                                    let norm = if rating_scale_max > 10.0 {
                                        (r / rating_scale_max) * 10.0
                                    } else {
                                        r
                                    };
                                    if norm > 0.0 && norm <= 10.0 {
                                        meta.rating = Some(norm);
                                    }
                                }
                            }
                            "tmdbid" if meta.tmdb_id.is_none() => {
                                meta.tmdb_id = val.parse::<u64>().ok();
                            }
                            "uniqueid" if current_uniqueid_is_tmdb && meta.tmdb_id.is_none() => {
                                meta.tmdb_id = val.parse::<u64>().ok();
                            }
                            _ => {}
                        }
                    }
                    current_tag.clear();
                    buf_text.clear();
                    current_uniqueid_is_tmdb = false;
                }
                if name == "rating" {
                    inside_rating_block = false;
                    rating_scale_max = 10.0;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    if meta.title.is_some()
        || meta.overview.is_some()
        || meta.tmdb_id.is_some()
        || meta.year.is_some()
    {
        Some(meta)
    } else {
        None
    }
}

pub fn wrap_local_image_url(local_path: &str) -> String {
    if local_path.starts_with("http://") || local_path.starts_with("https://") {
        let encoded = URL_SAFE_NO_PAD.encode(local_path.as_bytes());
        return crate::media_ext::embyimg_url(&format!("__extimg/{encoded}"));
    }
    let encoded = URL_SAFE_NO_PAD.encode(local_path.as_bytes());
    crate::media_ext::embyimg_url(&format!("__localimg/{encoded}"))
}

/// Clean zero-regex filename & release-tag parser extracting Title, Year, SxxExx, and HDR/4K badges
fn parse_media_filename(file_name: &str, parent_folder: &str) -> ParsedFilenameMeta {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);

    let upper_all = format!("{} {}", parent_folder, stem).to_ascii_uppercase();
    let mut badges = Vec::new();
    if upper_all.contains("2160P") || upper_all.contains("4K") || upper_all.contains("UHD") {
        badges.push("4K".to_string());
    } else if upper_all.contains("1080P") {
        badges.push("1080P".to_string());
    }
    if upper_all.contains("DOVI") || upper_all.contains(".DV.") || upper_all.contains("DOLBY.VISION") {
        badges.push("Dolby Vision".to_string());
    } else if upper_all.contains("HDR") {
        badges.push("HDR10".to_string());
    }
    if upper_all.contains("HEVC") || upper_all.contains("X265") || upper_all.contains("H265") || upper_all.contains("H.265") {
        badges.push("HEVC".to_string());
    } else if upper_all.contains("AV1") {
        badges.push("AV1".to_string());
    }
    if upper_all.contains("ATMOS") || upper_all.contains("TRUEHD") {
        badges.push("TrueHD".to_string());
    } else if upper_all.contains("DTS") {
        badges.push("DTS-HD".to_string());
    }

    let cleaned = strip_leading_fansub_brackets(stem);
    let normalized = cleaned.replace(['.', '_'], " ");
    let tokens: Vec<&str> = normalized.split_whitespace().collect();

    let mut season: Option<u32> = detect_season_from_folder(parent_folder);
    let mut episode: Option<u32> = None;
    let mut year: Option<u32> = None;
    let mut cut_idx = tokens.len();

    for (idx, raw_tok) in tokens.iter().enumerate() {
        let tok = raw_tok.trim_matches(|c: char| "()[]【】-".contains(c));
        if tok.is_empty() {
            continue;
        }

        // Check S01E02 / S1E12
        if let Some((s, e)) = parse_sxx_exx_token(tok) {
            season = Some(s);
            episode = Some(e);
            if idx < cut_idx {
                cut_idx = idx;
            }
            continue;
        }

        // Check EP03 / E03 / 第03集 / 第3话
        if episode.is_none() {
            if let Some(e) = parse_standalone_ep_token(tok) {
                episode = Some(e);
                if idx < cut_idx {
                    cut_idx = idx;
                }
                continue;
            }
        }

        // Check 4-digit year (1950..=2030)
        if tok.len() == 4 {
            if let Ok(y) = tok.parse::<u32>() {
                if (1950..=2030).contains(&y) && idx > 0 {
                    year = Some(y);
                    if idx < cut_idx {
                        cut_idx = idx;
                    }
                    continue;
                }
            }
        }

        // Check technical stop words
        if idx > 0 && is_release_stop_token(tok) && idx < cut_idx {
            cut_idx = idx;
        }
    }

    let mut clean_title = tokens[..cut_idx].join(" ").trim_matches(|c: char| " -()[]".contains(c)).to_string();

    // If episode file was named purely "S01E01" or "01", inherit title from parent folder!
    if clean_title.is_empty() || clean_title.chars().all(|c| c.is_ascii_digit()) {
        let parent_clean = strip_leading_fansub_brackets(parent_folder)
            .replace(['.', '_'], " ");
        let p_tokens: Vec<&str> = parent_clean
            .split_whitespace()
            .take_while(|t| {
                let st = t.trim_matches(|c: char| "()[]".contains(c));
                !is_release_stop_token(st)
                    && !st.eq_ignore_ascii_case("season")
                    && !(st.len() == 4 && st.parse::<u32>().is_ok_and(|y| (1950..=2030).contains(&y)))
            })
            .collect();
        let candidate = p_tokens.join(" ");
        if !candidate.trim().is_empty() {
            clean_title = candidate;
        }
    }

    if clean_title.is_empty() {
        clean_title = stem.to_string();
    }

    ParsedFilenameMeta {
        clean_title,
        year,
        season,
        episode,
        badges,
    }
}

fn strip_leading_fansub_brackets(s: &str) -> String {
    let mut cur = s.trim();
    loop {
        if let Some(rest) = cur.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                let after = rest[end + 1..].trim();
                if !after.is_empty() {
                    cur = after;
                    continue;
                }
            }
        }
        if let Some(rest) = cur.strip_prefix('【') {
            if let Some(end) = rest.find('】') {
                let after = rest[end + '】'.len_utf8()..].trim();
                if !after.is_empty() {
                    cur = after;
                    continue;
                }
            }
        }
        break;
    }
    cur.to_string()
}

fn parse_sxx_exx_token(tok: &str) -> Option<(u32, u32)> {
    let up = tok.to_ascii_uppercase();
    if let Some(rest) = up.strip_prefix('S') {
        if let Some((s_part, e_part)) = rest.split_once('E') {
            let s = s_part.parse::<u32>().ok()?;
            let e_digits: String = e_part.chars().take_while(|c| c.is_ascii_digit()).collect();
            let e = e_digits.parse::<u32>().ok()?;
            if s <= 60 && (1..=2000).contains(&e) {
                return Some((s, e));
            }
        }
    }
    None
}

fn parse_standalone_ep_token(tok: &str) -> Option<u32> {
    let up = tok.to_ascii_uppercase();
    if let Some(rest) = up.strip_prefix("EP").or_else(|| up.strip_prefix('E')) {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            let e = rest.parse::<u32>().ok()?;
            if (1..=2000).contains(&e) {
                return Some(e);
            }
        }
    }
    if let Some(inner) = tok
        .strip_prefix('第')
        .and_then(|r| r.strip_suffix('集').or_else(|| r.strip_suffix('话')))
    {
        if let Ok(e) = inner.trim().parse::<u32>() {
            if (1..=2000).contains(&e) {
                return Some(e);
            }
        }
    }
    None
}

fn detect_season_from_folder(folder: &str) -> Option<u32> {
    let up = folder.to_ascii_uppercase();
    if let Some(idx) = up.find("SEASON") {
        let digits: String = up[idx + 6..]
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(s) = digits.parse::<u32>() {
            if (1..=60).contains(&s) {
                return Some(s);
            }
        }
    }
    for tok in up.split_whitespace() {
        let clean = tok.trim_matches(|c: char| "()[]-_.".contains(c));
        if let Some(rest) = clean.strip_prefix('S') {
            if !rest.is_empty() && rest.len() <= 2 && rest.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(s) = rest.parse::<u32>() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn is_release_stop_token(tok: &str) -> bool {
    matches!(
        tok.to_ascii_uppercase().as_str(),
        "2160P"
            | "1080P"
            | "720P"
            | "4K"
            | "UHD"
            | "BLURAY"
            | "BLU-RAY"
            | "REMUX"
            | "WEB-DL"
            | "WEBDL"
            | "WEBRIP"
            | "HDTV"
            | "BDMV"
            | "BDRIP"
            | "HDR"
            | "HDR10"
            | "DV"
            | "DOVI"
            | "HEVC"
            | "X265"
            | "H265"
            | "X264"
            | "H264"
            | "AV1"
            | "TRUEHD"
            | "ATMOS"
            | "AAC"
            | "FLAC"
            | "COMPLETE"
    )
}

async fn enrich_groups_with_tmdb(
    client: &reqwest::Client,
    api_key_or_bearer: &str,
    groups: &mut [ScrapedMediaGroup],
    only_missing: bool,
) {
    let sem = Arc::new(Semaphore::new(5));
    let mut tasks = Vec::with_capacity(groups.len());

    for (idx, g) in groups.iter().enumerate() {
        // Skip groups that already have full local .nfo + artwork or previously scraped TMDB metadata
        let has_local_complete = g.overview.is_some() && g.poster_url.is_some();
        if only_missing && (g.tmdb_id.is_some() || has_local_complete) {
            continue;
        }
        let http = client.clone();
        let key = api_key_or_bearer.to_string();
        let media_type = g.media_type.clone();
        let query = g.clean_query_title.clone();
        let year = g.year;
        let sem_cl = sem.clone();

        tasks.push(tokio::spawn(async move {
            let _permit = sem_cl.acquire().await;
            let res = query_tmdb_single(&http, &key, &media_type, &query, year).await;
            (idx, res)
        }));
    }

    for t in tasks {
        if let Ok((idx, Some(meta))) = t.await {
            if let Some(g) = groups.get_mut(idx) {
                g.tmdb_id = Some(meta.tmdb_id);
                g.title = meta.title;
                g.original_title = meta.original_title;
                g.overview = meta.overview;
                if meta.year.is_some() {
                    g.year = meta.year;
                }
                g.rating = meta.rating;
                g.poster_url = meta.poster_url;
                g.backdrop_url = meta.backdrop_url;
            }
        }
    }
}

async fn query_tmdb_single(
    client: &reqwest::Client,
    api_key_or_bearer: &str,
    media_type: &str,
    query_title: &str,
    year: Option<u32>,
) -> Option<TmdbScrapedMeta> {
    let endpoint = if media_type == "tv" {
        "https://api.themoviedb.org/3/search/tv"
    } else {
        "https://api.themoviedb.org/3/search/movie"
    };

    let is_bearer = api_key_or_bearer.len() > 45 || api_key_or_bearer.starts_with("eyJ");
    let mut params = vec![
        ("query", query_title.to_string()),
        ("language", "zh-CN".to_string()),
        ("include_adult", "false".to_string()),
    ];
    if !is_bearer {
        params.push(("api_key", api_key_or_bearer.to_string()));
    }
    if let Some(y) = year {
        let y_param = if media_type == "tv" {
            "first_air_date_year"
        } else {
            "primary_release_year"
        };
        params.push((y_param, y.to_string()));
    }

    let mut req = client.get(endpoint).query(&params);
    if is_bearer {
        req = req.header(AUTHORIZATION, format!("Bearer {api_key_or_bearer}"));
    }

    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val = resp.json::<serde_json::Value>().await.ok()?;
    let first = val.get("results")?.as_array()?.first()?;

    let tmdb_id = first.get("id")?.as_u64()?;
    let title = first
        .get("title")
        .or_else(|| first.get("name"))
        .and_then(|v| v.as_str())?
        .to_string();
    let original_title = first
        .get("original_title")
        .or_else(|| first.get("original_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let overview = first
        .get("overview")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());
    let rating = first
        .get("vote_average")
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0);
    let parsed_year = first
        .get("release_date")
        .or_else(|| first.get("first_air_date"))
        .and_then(|v| v.as_str())
        .and_then(|d| d.get(0..4))
        .and_then(|y| y.parse::<u32>().ok());

    let poster_url = first
        .get("poster_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|p| wrap_external_cached_image_url(&format!("https://image.tmdb.org/t/p/w500{p}")));

    let backdrop_url = first
        .get("backdrop_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|p| wrap_external_cached_image_url(&format!("https://image.tmdb.org/t/p/w1280{p}")));

    Some(TmdbScrapedMeta {
        tmdb_id,
        title,
        original_title,
        overview,
        year: parsed_year,
        rating,
        poster_url,
        backdrop_url,
    })
}

async fn query_tmdb_candidates(
    client: &reqwest::Client,
    api_key_or_bearer: &str,
    media_type: &str,
    query_title: &str,
    year: Option<u32>,
) -> Vec<TmdbMatchCandidate> {
    let endpoint = if media_type == "tv" {
        "https://api.themoviedb.org/3/search/tv"
    } else {
        "https://api.themoviedb.org/3/search/movie"
    };

    let is_bearer = api_key_or_bearer.len() > 45 || api_key_or_bearer.starts_with("eyJ");
    let mut params = vec![
        ("query", query_title.to_string()),
        ("language", "zh-CN".to_string()),
        ("include_adult", "false".to_string()),
    ];
    if !is_bearer {
        params.push(("api_key", api_key_or_bearer.to_string()));
    }
    if let Some(y) = year {
        let y_param = if media_type == "tv" {
            "first_air_date_year"
        } else {
            "primary_release_year"
        };
        params.push((y_param, y.to_string()));
    }

    let mut req = client.get(endpoint).query(&params);
    if is_bearer {
        req = req.header(AUTHORIZATION, format!("Bearer {api_key_or_bearer}"));
    }

    let Ok(resp) = req.send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let Some(arr) = val.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    arr.iter()
        .take(10)
        .filter_map(|item| {
            let tmdb_id = item.get("id")?.as_u64()?;
            let title = item
                .get("title")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())?
                .to_string();
            let original_title = item
                .get("original_title")
                .or_else(|| item.get("original_name"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let overview = item
                .get("overview")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());
            let rating = item
                .get("vote_average")
                .and_then(|v| v.as_f64())
                .filter(|&r| r > 0.0);
            let parsed_year = item
                .get("release_date")
                .or_else(|| item.get("first_air_date"))
                .and_then(|v| v.as_str())
                .and_then(|d| d.get(0..4))
                .and_then(|y| y.parse::<u32>().ok());
            let poster_url = item
                .get("poster_path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|p| {
                    wrap_external_cached_image_url(&format!(
                        "https://image.tmdb.org/t/p/w500{p}"
                    ))
                });
            let backdrop_url = item
                .get("backdrop_path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|p| {
                    wrap_external_cached_image_url(&format!(
                        "https://image.tmdb.org/t/p/w1280{p}"
                    ))
                });
            Some(TmdbMatchCandidate {
                tmdb_id,
                media_type: media_type.to_string(),
                title,
                original_title,
                year: parsed_year,
                overview,
                rating,
                poster_url,
                backdrop_url,
            })
        })
        .collect()
}

pub fn wrap_external_cached_image_url(remote_url: &str) -> String {
    let encoded = URL_SAFE_NO_PAD.encode(remote_url.as_bytes());
    crate::media_ext::embyimg_url(&format!("__extimg/{encoded}"))
}

fn normalize_group_image_urls(g: &ScrapedMediaGroup) -> ScrapedMediaGroup {
    let mut cloned = g.clone();
    cloned.poster_url = cloned
        .poster_url
        .as_deref()
        .map(crate::media_ext::normalize_embyimg_url);
    cloned.backdrop_url = cloned
        .backdrop_url
        .as_deref()
        .map(crate::media_ext::normalize_embyimg_url);
    cloned
}

/// Ensures `Episode 1` (`Show.S01E1`) never falsely matches `Episode 10` (`Show.S01E10.ass`)
/// by requiring an explicit delimiter character immediately following the video stem.
fn subtitle_matches_video_stem(sub_lower: &str, stem_lower: &str) -> bool {
    if stem_lower.is_empty() || !sub_lower.starts_with(stem_lower) {
        return false;
    }
    sub_lower[stem_lower.len()..].starts_with(['.', '_', '-', ' ', '[', '('])
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_portable_network_source_kind(kind: &str) -> bool {
    matches!(kind, "webdav" | "openlist" | "smb")
}

// ============================================================================
// Native OpenList / Alist API v3 Driver (Fast JSON Tree + Direct 302 Cloud CDN)
// ============================================================================

#[derive(Debug, Deserialize)]
struct OpenListEnvelope<T> {
    code: i32,
    #[serde(default)]
    message: String,
    data: Option<T>,
}

#[derive(Debug, Deserialize)]
struct OpenListTokenData {
    token: String,
}

#[derive(Debug, Deserialize)]
struct OpenListFsListData {
    content: Option<Vec<OpenListFsEntry>>,
}

#[derive(Debug, Deserialize)]
struct OpenListFsEntry {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    is_dir: bool,
    #[serde(default)]
    thumb: String,
}

#[derive(Debug, Deserialize)]
struct OpenListFsGetData {
    #[serde(default)]
    raw_url: String,
    #[serde(default)]
    sign: String,
    #[serde(default)]
    header: Option<HashMap<String, serde_json::Value>>,
}

pub fn parse_openlist_endpoint(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|e| format!("无效的 OpenList / Alist 地址 (需以 http:// 或 https:// 开头): {e}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("OpenList / Alist 地址仅支持 http:// 或 https://".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "OpenList / Alist 地址缺少主机名".to_string())?;
    let origin = match parsed.port() {
        Some(p) => format!("{scheme}://{host}:{p}"),
        None => format!("{scheme}://{host}"),
    };
    let mut path = percent_decode_utf8(parsed.path())
        .trim_end_matches('/')
        .to_string();
    if path == "/dav" {
        path.clear();
    } else if let Some(rest) = path.strip_prefix("/dav/") {
        path = format!("/{rest}");
    }
    if path.is_empty() {
        path = "/".to_string();
    }
    Ok((origin, path))
}

async fn resolve_openlist_token(
    client: &reqwest::Client,
    origin: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<Option<String>, String> {
    let user = username.map(str::trim).unwrap_or("");
    let pass = password.map(str::trim).unwrap_or("");
    if (user.is_empty() || user.eq_ignore_ascii_case("token")) && !pass.is_empty() {
        return Ok(Some(pass.to_string()));
    }
    if user.is_empty() && pass.is_empty() {
        return Ok(None);
    }
    let login_url = format!("{origin}/api/auth/login");
    let resp = client
        .post(&login_url)
        .json(&serde_json::json!({
            "username": user,
            "password": pass,
        }))
        .send()
        .await
        .map_err(|e| format!("连接 OpenList / Alist 登录接口失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("OpenList 登录返回 HTTP {}", resp.status()));
    }
    let env: OpenListEnvelope<OpenListTokenData> = resp
        .json()
        .await
        .map_err(|e| format!("解析 OpenList 登录响应失败: {e}"))?;
    if env.code != 200 {
        return Err(format!("OpenList 鉴权失败: {}", env.message));
    }
    let tok = env
        .data
        .map(|d| d.token)
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| "OpenList 未返回有效 token".to_string())?;
    Ok(Some(tok))
}

async fn scan_openlist_directory(
    client: &reqwest::Client,
    source_id: &str,
    endpoint_raw: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<(Vec<RawDiscoveredVideo>, Option<String>), String> {
    const MAX_OPENLIST_DIRS: usize = 120;
    const MAX_OPENLIST_FILES: usize = 2000;
    const MAX_OPENLIST_DEPTH: usize = 5;

    let (origin, root_path) = parse_openlist_endpoint(endpoint_raw)?;
    let token = resolve_openlist_token(client, &origin, username, password).await?;
    let list_url = format!("{origin}/api/fs/list");

    let mut discovered = Vec::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    queue.push_back((root_path, 0));

    let mut scanned_dirs = 0usize;
    let mut truncated = false;

    while let Some((dir_path, depth)) = queue.pop_front() {
        if scanned_dirs >= MAX_OPENLIST_DIRS || discovered.len() >= MAX_OPENLIST_FILES {
            truncated = true;
            break;
        }
        if depth > MAX_OPENLIST_DEPTH {
            truncated = true;
            continue;
        }
        if !visited.insert(dir_path.clone()) {
            continue;
        }
        scanned_dirs += 1;

        let mut req = client.post(&list_url).json(&serde_json::json!({
            "path": dir_path,
            "password": "",
            "page": 1,
            "per_page": 0,
            "refresh": false,
        }));
        if let Some(ref tok) = token {
            req = req.header(AUTHORIZATION, tok);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                if depth == 0 {
                    return Err(format!("请求 OpenList /api/fs/list 失败: {e}"));
                }
                continue;
            }
        };
        let Ok(env) = resp.json::<OpenListEnvelope<OpenListFsListData>>().await else {
            if depth == 0 {
                return Err("解析 OpenList 目录列表失败，请确认地址指向 Alist / OpenList v3 服务".to_string());
            }
            continue;
        };
        if env.code != 200 {
            if depth == 0 {
                return Err(format!("OpenList 读取目录失败 ({}): {}", env.code, env.message));
            }
            continue;
        }

        let entries = env
            .data
            .and_then(|d| d.content)
            .unwrap_or_default();
        let folder_label = dir_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();

        let mut dir_videos: Vec<(String, String, u64, Option<String>)> = Vec::new();
        let mut dir_subs: Vec<(String, String)> = Vec::new();

        for item in entries {
            let name = item.name.trim().to_string();
            if name.is_empty() || name.starts_with('.') {
                continue;
            }
            let child_path = if dir_path == "/" {
                format!("/{name}")
            } else {
                format!("{}/{name}", dir_path.trim_end_matches('/'))
            };

            if item.is_dir {
                queue.push_back((child_path, depth + 1));
            } else if is_supported_video_path(&name) {
                let thumb = if item.thumb.starts_with("http://") || item.thumb.starts_with("https://") {
                    Some(item.thumb)
                } else {
                    None
                };
                dir_videos.push((
                    name,
                    format!("openlist://{source_id}{child_path}"),
                    item.size,
                    thumb,
                ));
            } else if is_subtitle_filename(&name) {
                dir_subs.push((
                    name.to_ascii_lowercase(),
                    format!("openlist://{source_id}{child_path}"),
                ));
            }
        }

        for (vname, vtarget, vsize, vthumb) in dir_videos {
            if discovered.len() >= MAX_OPENLIST_FILES {
                truncated = true;
                break;
            }
            let stem_lower = Path::new(&vname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let matched_subs: Vec<String> = dir_subs
                .iter()
                .filter(|(sl, _)| subtitle_matches_video_stem(sl, &stem_lower))
                .map(|(_, u)| u.clone())
                .collect();

            discovered.push(RawDiscoveredVideo {
                file_name: vname,
                parent_folder: folder_label.clone(),
                stream_target: vtarget,
                file_size: vsize,
                sibling_subtitles: matched_subs,
                local_nfo: None,
                local_poster_path: vthumb,
                local_fanart_path: None,
            });
        }
    }

    if discovered.is_empty() {
        return Err("连接 OpenList 成功，但未在该路径下扫描到视频文件".to_string());
    }

    let notice = if truncated {
        Some(format!(
            "OpenList 目录较大（已扫描 {scanned_dirs} 个目录、加载前 {} 个视频），建议指定具体的影视子路径",
            discovered.len()
        ))
    } else {
        None
    };
    Ok((discovered, notice))
}

async fn resolve_openlist_file_stream(
    client: &reqwest::Client,
    endpoint_raw: &str,
    username: Option<&str>,
    password: Option<&str>,
    stream_target: &str,
) -> Result<(String, Vec<(String, String)>, Option<String>), String> {
    if stream_target.starts_with("http://") || stream_target.starts_with("https://") {
        return Ok((stream_target.to_string(), Vec::new(), None));
    }
    let (origin, _) = parse_openlist_endpoint(endpoint_raw)?;
    let virtual_path = stream_target
        .strip_prefix("openlist://")
        .and_then(|rest| rest.find('/').map(|idx| &rest[idx..]))
        .unwrap_or(stream_target);

    let token = resolve_openlist_token(client, &origin, username, password).await?;
    let get_url = format!("{origin}/api/fs/get");
    let mut req = client.post(&get_url).json(&serde_json::json!({
        "path": virtual_path,
        "password": "",
    }));
    if let Some(ref tok) = token {
        req = req.header(AUTHORIZATION, tok);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("请求 OpenList /api/fs/get 失败: {e}"))?;
    let env: OpenListEnvelope<OpenListFsGetData> = resp
        .json()
        .await
        .map_err(|e| format!("解析 OpenList 直链响应失败: {e}"))?;
    if env.code != 200 {
        return Err(format!("OpenList 获取文件直链失败 ({}): {}", env.code, env.message));
    }
    let data = env
        .data
        .ok_or_else(|| "OpenList 未返回文件直链数据".to_string())?;

    let mut extra_headers = Vec::new();
    let mut custom_ua = None;
    if let Some(hdr_map) = data.header {
        for (k, val) in hdr_map {
            let v_str = if let Some(s) = val.as_str() {
                Some(s.to_string())
            } else if let Some(arr) = val.as_array() {
                let joined: Vec<&str> = arr.iter().filter_map(|x| x.as_str()).collect();
                if joined.is_empty() {
                    None
                } else {
                    Some(joined.join("; "))
                }
            } else {
                None
            };
            if let Some(vs) = v_str {
                if k.eq_ignore_ascii_case("user-agent") {
                    custom_ua = Some(vs);
                } else {
                    extra_headers.push((k, vs));
                }
            }
        }
    }

    let raw_url = if !data.raw_url.trim().is_empty() {
        data.raw_url
    } else {
        let encoded_segs: Vec<String> = virtual_path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_encode_path_segment)
            .collect();
        if data.sign.is_empty() {
            format!("{origin}/d/{}", encoded_segs.join("/"))
        } else {
            format!("{origin}/d/{}?sign={}", encoded_segs.join("/"), data.sign)
        }
    };

    Ok((raw_url, extra_headers, custom_ua))
}

fn percent_encode_path_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for &b in seg.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ============================================================================
// Pure-Rust Cross-Platform SMBv2/v3 NAS Driver (`smb2` crate + Range Proxy)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSmbEndpoint {
    pub host_port: String,
    pub share: String,
    pub root_path: String,
    pub embedded_user: Option<String>,
    pub embedded_pass: Option<String>,
}

pub fn parse_smb_endpoint(raw: &str) -> Result<ParsedSmbEndpoint, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入 SMB 共享地址（例如 smb://192.168.1.10/Movies）".to_string());
    }
    let url_form = if trimmed.starts_with("smb://") || trimmed.starts_with("SMB://") {
        format!("smb://{}", &trimmed[6..])
    } else if let Some(unc) = trimmed
        .strip_prefix("\\\\")
        .or_else(|| trimmed.strip_prefix("//"))
    {
        format!("smb://{}", unc.replace('\\', "/"))
    } else {
        format!("smb://{}", trimmed.replace('\\', "/"))
    };

    let parsed = Url::parse(&url_form)
        .map_err(|e| format!("无效的 SMB 地址（格式示例 smb://192.168.1.10/Media）: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "SMB 地址缺少服务器 IP 或主机名".to_string())?;
    let port = parsed.port().unwrap_or(445);
    let host_port = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    let decoded_path = percent_decode_utf8(parsed.path());
    let mut segs = decoded_path.split('/').filter(|s| !s.trim().is_empty());
    let share = segs
        .next()
        .ok_or_else(|| "SMB 地址需包含共享文件夹名称（例如 smb://192.168.1.10/Movies）".to_string())?
        .to_string();
    let root_path = segs.collect::<Vec<_>>().join("/");

    let embedded_user = if !parsed.username().is_empty() {
        Some(percent_decode_utf8(parsed.username()))
    } else {
        None
    };
    let embedded_pass = parsed.password().map(percent_decode_utf8);

    Ok(ParsedSmbEndpoint {
        host_port,
        share,
        root_path,
        embedded_user,
        embedded_pass,
    })
}

fn extract_smb_target_path(stream_target: &str, source_id: &str) -> String {
    let prefix = format!("lumina-smb://{source_id}/");
    stream_target
        .strip_prefix(&prefix)
        .or_else(|| {
            stream_target
                .strip_prefix("lumina-smb://")
                .and_then(|rest| rest.split_once('/').map(|(_, p)| p))
        })
        .unwrap_or(stream_target)
        .trim_start_matches('/')
        .to_string()
}

async fn scan_smb_directory(
    source_id: &str,
    endpoint_raw: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<(Vec<RawDiscoveredVideo>, Option<String>), String> {
    const MAX_SMB_DIRS: usize = 120;
    const MAX_SMB_FILES: usize = 1500;
    const MAX_SMB_DEPTH: usize = 5;

    let ep = parse_smb_endpoint(endpoint_raw)?;
    let user = username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(ep.embedded_user)
        .unwrap_or_else(|| "guest".to_string());
    let pass = password
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(ep.embedded_pass)
        .unwrap_or_default();

    let mut client = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        smb2::connect(&ep.host_port, &user, &pass),
    )
    .await
    .map_err(|_| format!("连接 SMB 服务器 ({}) 超时，请检查 IP 与 445 端口", ep.host_port))?
    .map_err(|e| format!("SMB 登录鉴权失败 ({}): {e}", ep.host_port))?;

    let mut tree = client
        .connect_share(&ep.share)
        .await
        .map_err(|e| format!("无法访问 SMB 共享「{}」: {e}", ep.share))?;

    let mut discovered = Vec::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    queue.push_back((ep.root_path.clone(), 0));

    let mut scanned_dirs = 0usize;
    let mut truncated = false;

    while let Some((dir_path, depth)) = queue.pop_front() {
        if scanned_dirs >= MAX_SMB_DIRS || discovered.len() >= MAX_SMB_FILES {
            truncated = true;
            break;
        }
        if depth > MAX_SMB_DEPTH {
            truncated = true;
            continue;
        }
        if !visited.insert(dir_path.clone()) {
            continue;
        }
        scanned_dirs += 1;

        let entries = match client.list_directory(&mut tree, &dir_path).await {
            Ok(list) => list,
            Err(e) => {
                if depth == 0 {
                    return Err(format!("读取 SMB 目录「{}」失败: {e}", dir_path));
                }
                continue;
            }
        };

        let folder_label = if dir_path.is_empty() {
            ep.share.clone()
        } else {
            dir_path
                .rsplit('/')
                .next()
                .unwrap_or(&ep.share)
                .to_string()
        };

        let mut dir_videos: Vec<(String, String, u64)> = Vec::new();
        let mut dir_subs: Vec<(String, String)> = Vec::new();
        let mut dir_nfos: HashMap<String, (String, u64)> = HashMap::new();

        for entry in entries {
            let name = entry.name.trim().to_string();
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.starts_with('.')
                || name.starts_with('$')
                || name.eq_ignore_ascii_case("System Volume Information")
            {
                continue;
            }
            let child_rel = if dir_path.is_empty() {
                name.clone()
            } else {
                format!("{dir_path}/{name}")
            };

            if entry.is_directory {
                queue.push_back((child_rel, depth + 1));
            } else if is_supported_video_path(&name) {
                dir_videos.push((name, child_rel, entry.size));
            } else if is_subtitle_filename(&name) {
                dir_subs.push((
                    name.to_ascii_lowercase(),
                    format!("lumina-smb://{source_id}/{child_rel}"),
                ));
            } else if name.to_ascii_lowercase().ends_with(".nfo") && entry.size <= 256 * 1024 {
                dir_nfos.insert(name.to_ascii_lowercase(), (child_rel, entry.size));
            }
        }

        let shared_tvshow_nfo = if let Some((nfo_rel, _)) = dir_nfos.get("tvshow.nfo") {
            client
                .read_file(&mut tree, nfo_rel)
                .await
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|txt| parse_kodi_nfo_xml(&txt))
        } else {
            None
        };

        for (vname, vrel, vsize) in dir_videos {
            if discovered.len() >= MAX_SMB_FILES {
                truncated = true;
                break;
            }
            let stem_lower = Path::new(&vname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let matched_subs: Vec<String> = dir_subs
                .iter()
                .filter(|(sl, _)| subtitle_matches_video_stem(sl, &stem_lower))
                .map(|(_, u)| u.clone())
                .collect();

            let specific_nfo_key = format!("{stem_lower}.nfo");
            let local_nfo = if let Some((nfo_rel, _)) = dir_nfos.get(&specific_nfo_key) {
                client
                    .read_file(&mut tree, nfo_rel)
                    .await
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .and_then(|txt| parse_kodi_nfo_xml(&txt))
                    .or_else(|| shared_tvshow_nfo.clone())
            } else {
                shared_tvshow_nfo.clone()
            };

            discovered.push(RawDiscoveredVideo {
                file_name: vname,
                parent_folder: folder_label.clone(),
                stream_target: format!("lumina-smb://{source_id}/{vrel}"),
                file_size: vsize,
                sibling_subtitles: matched_subs,
                local_nfo,
                local_poster_path: None,
                local_fanart_path: None,
            });
        }
    }

    let _ = client.disconnect_share(&tree).await;

    if discovered.is_empty() {
        return Err("连接 SMB 共享成功，但未在该目录下扫描到视频文件".to_string());
    }

    let notice = if truncated {
        Some(format!(
            "SMB 目录较大（已扫描 {scanned_dirs} 个目录、加载前 {} 个视频），建议指定具体的影视子目录",
            discovered.len()
        ))
    } else {
        None
    };

    Ok((discovered, notice))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_webdav_propfind_xml_namespaces_and_entity_unescape() {
        // Exercises Apache mod_dav (D: + lp1:), Nextcloud/Synology (dav: / ns0:), and &amp; / &#38; in <href>
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ns0:multistatus xmlns:ns0="DAV:" xmlns:lp1="DAV:">
  <ns0:response>
    <ns0:href>/dav/Shows/Tom%20&amp;%20Jerry/</ns0:href>
    <ns0:propstat>
      <ns0:prop>
        <ns0:resourcetype><ns0:collection/></ns0:resourcetype>
      </ns0:prop>
    </ns0:propstat>
  </ns0:response>
  <dav:response xmlns:dav="DAV:">
    <dav:href>/dav/Shows/Tom%20&amp;%20Jerry/Tom%20&amp;%20Jerry%20&#38;%20Friends.S01E02.2160p.mkv</dav:href>
    <dav:propstat>
      <dav:prop>
        <dav:resourcetype/>
        <lp1:getcontentlength>4294967296</lp1:getcontentlength>
      </dav:prop>
    </dav:propstat>
  </dav:response>
</ns0:multistatus>"#;

        let parsed = parse_webdav_propfind_xml(xml);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "/dav/Shows/Tom%20&%20Jerry/");
        assert!(parsed[0].1, "First entry must be recognized as collection/dir");

        assert_eq!(
            parsed[1].0,
            "/dav/Shows/Tom%20&%20Jerry/Tom%20&%20Jerry%20&%20Friends.S01E02.2160p.mkv"
        );
        assert!(!parsed[1].1);
        assert_eq!(parsed[1].2, 4_294_967_296);
    }

    #[test]
    fn test_parse_media_filename_sxxexx_badges_and_folder_fallback() {
        let m1 = parse_media_filename(
            "[SubsPlease] Severance.2022.S02E04.2160p.WEB-DL.DoVi.TrueHD.Atmos.H265.mkv",
            "Season 2",
        );
        assert_eq!(m1.clean_title, "Severance");
        assert_eq!(m1.year, Some(2022));
        assert_eq!(m1.season, Some(2));
        assert_eq!(m1.episode, Some(4));
        assert!(m1.badges.contains(&"4K".to_string()));
        assert!(m1.badges.contains(&"Dolby Vision".to_string()));
        assert!(m1.badges.contains(&"HEVC".to_string()));
        assert!(m1.badges.contains(&"TrueHD".to_string()));

        // Pure episode filename inheriting show title from parent folder
        let m2 = parse_media_filename("EP07.1080p.mkv", "葬送的芙莉莲 (2023)");
        assert_eq!(m2.clean_title, "葬送的芙莉莲");
        assert_eq!(m2.episode, Some(7));
    }

    #[test]
    fn test_sibling_subtitle_stem_boundary_prevents_ep1_matching_ep10() {
        assert!(subtitle_matches_video_stem(
            "show.s01e1.zh-cn.ass",
            "show.s01e1"
        ));
        assert!(subtitle_matches_video_stem(
            "show.s01e1[chs].srt",
            "show.s01e1"
        ));
        assert!(!subtitle_matches_video_stem(
            "show.s01e10.ass",
            "show.s01e1"
        ));
    }

    #[test]
    fn test_kodi_nfo_xml_parser_and_multiversion_movie_grouping() {
        let nfo = r#"<?xml version="1.0" encoding="UTF-8"?>
<movie>
  <title>沙丘2</title>
  <originaltitle>Dune: Part Two</originaltitle>
  <year>2024</year>
  <rating>8.5</rating>
  <plot>保罗·厄崔迪与弗雷曼人联手反击哈克南家族。</plot>
  <uniqueid type="tmdb" default="true">693134</uniqueid>
</movie>"#;
        let parsed = parse_kodi_nfo_xml(nfo).expect("should parse nfo");
        assert_eq!(parsed.title.as_deref(), Some("沙丘2"));
        assert_eq!(parsed.year, Some(2024));
        assert_eq!(parsed.tmdb_id, Some(693134));

        let videos = vec![
            RawDiscoveredVideo {
                file_name: "Dune.Part.Two.2024.2160p.DoVi.mkv".to_string(),
                parent_folder: "Movies".to_string(),
                stream_target: "/Movies/Dune.Part.Two.2024.2160p.DoVi.mkv".to_string(),
                file_size: 20_000,
                sibling_subtitles: vec![],
                local_nfo: Some(parsed),
                local_poster_path: Some("/Movies/poster.jpg".to_string()),
                local_fanart_path: None,
            },
            RawDiscoveredVideo {
                file_name: "Dune.Part.Two.2024.1080p.HEVC.mkv".to_string(),
                parent_folder: "Movies".to_string(),
                stream_target: "/Movies/Dune.Part.Two.2024.1080p.HEVC.mkv".to_string(),
                file_size: 6_000,
                sibling_subtitles: vec![],
                local_nfo: None,
                local_poster_path: None,
                local_fanart_path: None,
            },
        ];
        let groups = build_media_groups("src1", "NAS", videos, &HashMap::new());
        assert_eq!(groups.len(), 1, "Two versions of same movie should merge into 1 group");
        assert_eq!(groups[0].title, "沙丘2");
        assert_eq!(groups[0].episodes.len(), 2, "Both movie versions should be listed");
        assert!(groups[0].poster_url.as_deref().is_some_and(|u| u.contains("__localimg/")));
    }

    #[test]
    fn test_kodi_v18_ratings_and_flat_folder_isolation() {
        let modern_nfo = r#"<?xml version="1.0" encoding="UTF-8"?>
<tvshow>
  <title>人生切割术</title>
  <ratings>
    <rating name="themoviedb" max="10" default="true">
      <value>8.7</value>
      <votes>1540</votes>
    </rating>
  </ratings>
  <uniqueid type="tmdb">95396</uniqueid>
</tvshow>"#;
        let tv_parsed = parse_kodi_nfo_xml(modern_nfo).expect("should parse v18 ratings");
        assert_eq!(tv_parsed.title.as_deref(), Some("人生切割术"));
        assert!((tv_parsed.rating.unwrap() - 8.7).abs() < 0.01);

        // Episode-level <episodedetails> must NOT be treated as a group/show NFO
        let ep_nfo = "<episodedetails><title>Good News About Hell</title></episodedetails>";
        assert!(parse_kodi_nfo_xml(ep_nfo).is_none());

        // Flat multi-movie directory must NOT let one stray poster.jpg / movie.nfo pollute every movie
        let tmp = std::env::temp_dir().join(format!("lumina_flat_scan_{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("Dune.2021.mkv"), b"v1").unwrap();
        fs::write(tmp.join("Matrix.1999.mkv"), b"v2").unwrap();
        fs::write(tmp.join("poster.jpg"), b"stray").unwrap();
        fs::write(tmp.join("movie.nfo"), "<movie><title>WrongShared</title></movie>").unwrap();
        fs::write(tmp.join("Dune.2021-poster.jpg"), b"dune_specific").unwrap();

        let (raw, _) = scan_local_or_smb_directory(&tmp.display().to_string()).unwrap();
        assert_eq!(raw.len(), 2);
        let dune = raw.iter().find(|v| v.file_name.starts_with("Dune")).unwrap();
        let matrix = raw.iter().find(|v| v.file_name.starts_with("Matrix")).unwrap();
        assert!(dune.local_nfo.is_none());
        assert!(matrix.local_nfo.is_none());
        assert!(
            dune.local_poster_path
                .as_deref()
                .is_some_and(|p| p.ends_with("Dune.2021-poster.jpg"))
        );
        assert!(matrix.local_poster_path.is_none());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_openlist_and_smb_endpoint_parsers() {
        let (origin, path) = parse_openlist_endpoint("http://192.168.1.50:5244/dav/Movies/4K/").unwrap();
        assert_eq!(origin, "http://192.168.1.50:5244");
        assert_eq!(path, "/Movies/4K");

        let (origin2, path2) = parse_openlist_endpoint("https://alist.example.com").unwrap();
        assert_eq!(origin2, "https://alist.example.com");
        assert_eq!(path2, "/");

        let smb1 = parse_smb_endpoint("smb://nas:secret@192.168.1.10/Media/Movies/SciFi").unwrap();
        assert_eq!(smb1.host_port, "192.168.1.10:445");
        assert_eq!(smb1.share, "Media");
        assert_eq!(smb1.root_path, "Movies/SciFi");
        assert_eq!(smb1.embedded_user.as_deref(), Some("nas"));
        assert_eq!(smb1.embedded_pass.as_deref(), Some("secret"));

        let smb2 = parse_smb_endpoint(r"\\192.168.50.2\Video\4K").unwrap();
        assert_eq!(smb2.host_port, "192.168.50.2:445");
        assert_eq!(smb2.share, "Video");
        assert_eq!(smb2.root_path, "4K");
        assert_eq!(
            extract_smb_target_path("lumina-smb://src-123/4K/Dune.mkv", "src-123"),
            "4K/Dune.mkv"
        );
    }
}
