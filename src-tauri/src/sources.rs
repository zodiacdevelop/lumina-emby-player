use crate::dialogs::is_supported_video_path;
use crate::fs_utils::AtomicJsonStore;
use crate::proxy::ProxyManager;
use crate::storage::{dpapi_decrypt, dpapi_encrypt, StorageManager};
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
    /// "webdav" | "local_or_smb"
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

#[derive(Debug, Clone)]
struct RawDiscoveredVideo {
    file_name: String,
    parent_folder: String,
    stream_target: String,
    file_size: u64,
    sibling_subtitles: Vec<String>,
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

    pub fn get_payload(&self) -> ExternalSourcesPayload {
        self.get_payload_with_notice(None)
    }

    fn get_payload_with_notice(&self, scan_notice: Option<String>) -> ExternalSourcesPayload {
        let guard = self.state.read();
        let groups = guard
            .groups
            .iter()
            .map(normalize_group_image_urls)
            .collect();
        ExternalSourcesPayload {
            sources: guard.sources.iter().map(ExternalStorageSource::from).collect(),
            groups,
            scan_notice,
        }
    }

    pub fn get_source_basic_auth_header(&self, source_id: &str) -> Option<String> {
        let guard = self.state.read();
        let src = guard.sources.iter().find(|s| s.id == source_id)?;
        build_basic_auth(src.username.as_deref(), src.encrypted_password.as_deref())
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
            Some(pw) => Some(dpapi_encrypt(&pw)?),
            None => None,
        };

        let source_id = Uuid::new_v4().to_string();
        let display_name = if !name.trim().is_empty() {
            name.trim().to_string()
        } else if kind == "webdav" {
            "WebDAV 挂载源".to_string()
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

        let (raw_videos, scan_notice) = if src.kind == "webdav" {
            let auth = build_basic_auth(src.username.as_deref(), src.encrypted_password.as_deref());
            scan_webdav_directory(self.proxy.api_client(), &src.endpoint, auth.as_deref()).await?
        } else {
            let ep_clone = src.endpoint.clone();
            tokio::task::spawn_blocking(move || scan_local_or_smb_directory(&ep_clone))
                .await
                .map_err(|e| e.to_string())??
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
                g.tmdb_id = Some(cached.tmdb_id);
                g.title = cached.title.clone();
                g.original_title = cached.original_title.clone();
                g.overview = cached.overview.clone();
                if cached.year.is_some() {
                    g.year = cached.year;
                }
                g.rating = cached.rating;
                g.poster_url = cached.poster_url.clone();
                g.backdrop_url = cached.backdrop_url.clone();
            }
        }

        // Incremental TMDB scraping only for groups still missing `tmdb_id`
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
}

fn build_basic_auth(username: Option<&str>, encrypted_pw: Option<&str>) -> Option<String> {
    let user = username?.trim();
    if user.is_empty() {
        return None;
    }
    let pw = encrypted_pw
        .and_then(|enc| dpapi_decrypt(enc).ok())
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
        return Ok((
            vec![RawDiscoveredVideo {
                file_name: fname,
                parent_folder: parent_name,
                stream_target: root.display().to_string(),
                file_size: size,
                sibling_subtitles: find_local_sibling_subtitles(&root),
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

            discovered.push(RawDiscoveredVideo {
                file_name: vname,
                parent_folder: parent_label.clone(),
                stream_target: vpath.display().to_string(),
                file_size: vsize,
                sibling_subtitles: matched_subs,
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
    let mut movies: Vec<ScrapedMediaGroup> = Vec::new();

    for vid in raw_videos {
        let meta = parse_media_filename(&vid.file_name, &vid.parent_folder);
        let (pos_sec, dur_sec) = prev_progress
            .get(&vid.stream_target)
            .copied()
            .unwrap_or((0.0, 0.0));

        let mut ep_hasher = Md5::new();
        ep_hasher.update(format!("{source_id}_{}", vid.stream_target).as_bytes());
        let ep_id = hex::encode(ep_hasher.finalize())[..16].to_string();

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
            let mut gh = Md5::new();
            gh.update(format!("mv_{source_id}_{}", vid.stream_target).as_bytes());
            let gid = hex::encode(gh.finalize())[..16].to_string();

            movies.push(ScrapedMediaGroup {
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
                episodes: vec![ScrapedEpisodeItem {
                    id: ep_id,
                    title: meta.clean_title,
                    file_name: vid.file_name,
                    season_number: 1,
                    episode_number: 1,
                    stream_target: vid.stream_target,
                    file_size: vid.file_size,
                    sibling_subtitles: vid.sibling_subtitles,
                    badges: meta.badges,
                    position_sec: pos_sec,
                    duration_sec: dur_sec,
                }],
                updated_at_ms: now_ms(),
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
    all_groups.extend(movies);
    all_groups.sort_by(|a, b| a.title.cmp(&b.title));
    all_groups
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
        if only_missing && g.tmdb_id.is_some() {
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

pub fn wrap_external_cached_image_url(remote_url: &str) -> String {
    let encoded = URL_SAFE_NO_PAD.encode(remote_url.as_bytes());
    crate::protocol::embyimg_url(&format!("__extimg/{encoded}"))
}

fn normalize_group_image_urls(g: &ScrapedMediaGroup) -> ScrapedMediaGroup {
    let mut cloned = g.clone();
    cloned.poster_url = cloned
        .poster_url
        .as_deref()
        .map(crate::protocol::normalize_embyimg_url);
    cloned.backdrop_url = cloned
        .backdrop_url
        .as_deref()
        .map(crate::protocol::normalize_embyimg_url);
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
}
