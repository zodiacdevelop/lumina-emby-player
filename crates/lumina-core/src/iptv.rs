use crate::emby::EmbyClient;
use crate::fs_utils::AtomicJsonStore;
use crate::proxy::ProxyManager;
use crate::storage::StorageManager;
use md5::{Digest, Md5};
use parking_lot::RwLock;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSubscription {
    pub id: String,
    pub name: String,
    /// "url" | "file" | "emby_livetv"
    pub kind: String,
    pub source_url_or_path: String,
    pub epg_url: Option<String>,
    pub channel_count: usize,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveChannelSource {
    pub label: String,
    pub url: String,
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
    pub is_ipv6: bool,
    pub is_lan: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEpgNowNext {
    pub now_title: String,
    pub now_start_label: String,
    pub now_end_label: String,
    pub progress_pct: f64,
    pub next_title: Option<String>,
    pub next_start_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveChannel {
    pub id: String,
    pub subscription_id: String,
    pub name: String,
    pub group: String,
    pub logo_url: Option<String>,
    pub tvg_id: Option<String>,
    pub tvg_name: Option<String>,
    pub sources: Vec<LiveChannelSource>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epg: Option<LiveEpgNowNext>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTvStatePayload {
    pub subscriptions: Vec<LiveSubscription>,
    pub channels: Vec<LiveChannel>,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone)]
struct EpgProgramEntry {
    start_epoch_sec: i64,
    stop_epoch_sec: i64,
    start_hm: String,
    stop_hm: String,
    title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PersistedIptvState {
    #[serde(default)]
    pub subscriptions: Vec<LiveSubscription>,
    #[serde(default)]
    pub channels: Vec<LiveChannel>,
    #[serde(default)]
    pub favorite_ids: Vec<String>,
}

pub struct IptvManager {
    store: AtomicJsonStore,
    state: RwLock<PersistedIptvState>,
    epg_cache: RwLock<HashMap<String, Vec<EpgProgramEntry>>>,
    proxy: Arc<ProxyManager>,
    storage: Arc<StorageManager>,
    #[allow(dead_code)]
    emby: Arc<EmbyClient>,
}

impl IptvManager {
    pub fn new(
        storage: Arc<StorageManager>,
        proxy: Arc<ProxyManager>,
        emby: Arc<EmbyClient>,
    ) -> Arc<Self> {
        let store = AtomicJsonStore::new(storage.app_data_dir.join("iptv.json"));
        let (loaded, _): (PersistedIptvState, bool) = store.load_or_backup_default();

        Arc::new(Self {
            store,
            state: RwLock::new(loaded),
            epg_cache: RwLock::new(HashMap::new()),
            proxy,
            storage,
            emby,
        })
    }

    fn persist(&self) {
        let snap = self.state.read().clone();
        if let Err(err) = self.store.save_atomic(&snap) {
            eprintln!("[Lumina] Failed saving iptv.json: {err}");
        }
    }

    pub fn list_all_raw_groups(&self) -> Vec<String> {
        let guard = self.state.read();
        let mut groups = Vec::new();
        for ch in &guard.channels {
            if !ch.group.trim().is_empty() && !groups.contains(&ch.group) {
                groups.push(ch.group.clone());
            }
        }
        groups
    }

    pub fn get_state_payload(&self) -> LiveTvStatePayload {
        let filter = self.storage.config.read().settings.content_filter.clone();
        let guard = self.state.read();
        let epg_map = self.epg_cache.read();
        let favs = &guard.favorite_ids;
        let now_sec = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut groups = Vec::new();
        let mut channels = Vec::with_capacity(guard.channels.len());

        for ch in &guard.channels {
            if filter.is_iptv_channel_hidden(&ch.name, &ch.group) {
                continue;
            }
            if !groups.contains(&ch.group) {
                groups.push(ch.group.clone());
            }
            let mut enriched = ch.clone();
            enriched.logo_url = enriched
                .logo_url
                .as_deref()
                .map(crate::media_ext::normalize_embyimg_url);
            enriched.is_favorite = favs.contains(&ch.id);
            enriched.epg = lookup_channel_epg(&enriched, &epg_map, now_sec);
            channels.push(enriched);
        }

        LiveTvStatePayload {
            subscriptions: guard.subscriptions.clone(),
            channels,
            groups,
        }
    }

    pub async fn add_or_refresh_subscription(
        &self,
        existing_id: Option<String>,
        name: String,
        kind: String,
        source_url_or_path: String,
        epg_url: Option<String>,
    ) -> Result<LiveTvStatePayload, String> {
        let sub_id = existing_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let trimmed_src = source_url_or_path.trim().to_string();

        let (parsed_channels, header_epg_url) = if kind == "emby_livetv" {
            let chs = self.fetch_emby_live_channels(&sub_id, &trimmed_src).await?;
            (chs, None)
        } else {
            let raw_text = if kind == "file"
                || (!trimmed_src.starts_with("http://") && !trimmed_src.starts_with("https://"))
            {
                tokio::fs::read_to_string(&trimmed_src)
                    .await
                    .map_err(|e| format!("读取本地直播源文件失败: {e}"))?
            } else {
                let resp = self
                    .proxy
                    .api_client()
                    .get(&trimmed_src)
                    .header(
                        reqwest::header::USER_AGENT,
                        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) LuminaIPTV/1.0",
                    )
                    .send()
                    .await
                    .map_err(|e| format!("拉取直播订阅源失败: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("直播订阅源返回 HTTP {}", resp.status()));
                }
                resp.text()
                    .await
                    .map_err(|e| format!("解码直播源内容失败: {e}"))?
            };

            parse_m3u_or_txt_playlist(&sub_id, &raw_text)
        };

        if parsed_channels.is_empty() {
            return Err("未在该源中解析到有效直播频道，请检查 M3U / TXT 格式".to_string());
        }

        let effective_epg = epg_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(header_epg_url);

        let display_name = if !name.trim().is_empty() {
            name.trim().to_string()
        } else {
            "电视直播源".to_string()
        };

        let sub = LiveSubscription {
            id: sub_id.clone(),
            name: display_name,
            kind,
            source_url_or_path: trimmed_src,
            epg_url: effective_epg.clone(),
            channel_count: parsed_channels.len(),
            updated_at_ms: now_ms(),
        };

        {
            let mut guard = self.state.write();
            guard.channels.retain(|c| c.subscription_id != sub_id);
            guard.channels.extend(parsed_channels);

            if let Some(existing) = guard.subscriptions.iter_mut().find(|s| s.id == sub_id) {
                *existing = sub;
            } else {
                guard.subscriptions.push(sub);
            }
        }
        self.persist();

        if let Some(epg_link) = effective_epg {
            let _ = self.refresh_epg_from_url(&epg_link).await;
        }

        Ok(self.get_state_payload())
    }

    pub fn remove_subscription(&self, subscription_id: &str) -> LiveTvStatePayload {
        {
            let mut guard = self.state.write();
            guard.subscriptions.retain(|s| s.id != subscription_id);
            guard
                .channels
                .retain(|c| c.subscription_id != subscription_id);
        }
        self.persist();
        self.get_state_payload()
    }

    pub fn toggle_favorite_channel(&self, channel_id: &str) -> LiveTvStatePayload {
        {
            let mut guard = self.state.write();
            if let Some(pos) = guard.favorite_ids.iter().position(|x| x == channel_id) {
                guard.favorite_ids.remove(pos);
            } else {
                guard.favorite_ids.insert(0, channel_id.to_string());
            }
        }
        self.persist();
        self.get_state_payload()
    }

    /// Exports portable IPTV subscriptions (`url` & `emby_livetv`, excluding OS-local `file` paths)
    /// and favorite channel IDs for E2E encrypted cross-device cloud sync.
    pub fn export_syncable_iptv(&self) -> (Vec<LiveSubscription>, Vec<String>) {
        let guard = self.state.read();
        let subs = guard
            .subscriptions
            .iter()
            .filter(|s| {
                s.kind == "emby_livetv"
                    || s.source_url_or_path.starts_with("http://")
                    || s.source_url_or_path.starts_with("https://")
            })
            .cloned()
            .collect();
        (subs, guard.favorite_ids.clone())
    }

    /// Merges remote synced IPTV subscriptions and favorite channel IDs into local state.
    pub async fn merge_synced_iptv(
        &self,
        incoming_subs: Vec<LiveSubscription>,
        incoming_favs: Vec<String>,
    ) -> usize {
        let mut to_refresh: Vec<LiveSubscription> = Vec::new();
        {
            let mut guard = self.state.write();
            for fav in incoming_favs {
                if !fav.trim().is_empty() && !guard.favorite_ids.contains(&fav) {
                    guard.favorite_ids.push(fav);
                }
            }
            for rs in incoming_subs {
                let is_portable = rs.kind == "emby_livetv"
                    || rs.source_url_or_path.starts_with("http://")
                    || rs.source_url_or_path.starts_with("https://");
                if !is_portable {
                    continue;
                }
                let norm_rs = rs
                    .source_url_or_path
                    .trim()
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                let existing = guard.subscriptions.iter_mut().find(|ls| {
                    ls.id == rs.id
                        || (ls.kind.eq_ignore_ascii_case(&rs.kind)
                            && ls
                                .source_url_or_path
                                .trim()
                                .trim_end_matches('/')
                                .to_ascii_lowercase()
                                == norm_rs)
                });
                if let Some(ex) = existing {
                    ex.name = rs.name.clone();
                    if ex.epg_url.is_none() && rs.epg_url.is_some() {
                        ex.epg_url = rs.epg_url.clone();
                    }
                    if ex.channel_count == 0 {
                        to_refresh.push(ex.clone());
                    }
                } else {
                    let mut placeholder = rs.clone();
                    placeholder.channel_count = 0;
                    guard.subscriptions.push(placeholder);
                    to_refresh.push(rs);
                }
            }
        }
        self.persist();

        for sub in to_refresh {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(6),
                self.add_or_refresh_subscription(
                    Some(sub.id),
                    sub.name,
                    sub.kind,
                    sub.source_url_or_path,
                    sub.epg_url,
                ),
            )
            .await;
        }

        self.state.read().subscriptions.len()
    }

    pub async fn refresh_all_epg(&self) -> LiveTvStatePayload {
        let epg_urls: Vec<String> = self
            .state
            .read()
            .subscriptions
            .iter()
            .filter_map(|s| s.epg_url.clone())
            .collect();
        for u in epg_urls {
            let _ = self.refresh_epg_from_url(&u).await;
        }
        self.get_state_payload()
    }

    async fn refresh_epg_from_url(&self, epg_url: &str) -> Result<(), String> {
        let resp = self
            .proxy
            .api_client()
            .get(epg_url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("EPG HTTP {}", resp.status()));
        }
        let xml = resp.text().await.map_err(|e| e.to_string())?;
        let parsed = parse_xmltv_programs(&xml);
        if !parsed.is_empty() {
            let mut guard = self.epg_cache.write();
            for (k, v) in parsed {
                guard.insert(k, v);
            }
        }
        Ok(())
    }

    async fn fetch_emby_live_channels(
        &self,
        sub_id: &str,
        server_id: &str,
    ) -> Result<Vec<LiveChannel>, String> {
        let server = self
            .storage
            .get_server(server_id)
            .ok_or_else(|| "未找到对应的媒体服务器".to_string())?;
        let token = server.access_token()?;
        let device_id = self.storage.device_id();
        let headers = EmbyClient::build_auth_headers(&device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();

        let url = format!(
            "{base}{prefix}/LiveTv/Channels?UserId={}&EnableImages=true",
            server.user_id
        );
        let resp = self
            .proxy
            .api_client()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("请求媒体服 LiveTV 接口失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("当前服务器未开启电视直播模块 (HTTP {})", resp.status()));
        }
        let val = resp
            .json::<serde_json::Value>()
            .await
            .map_err(|e| e.to_string())?;
        let items = val
            .get("Items")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "未返回频道列表".to_string())?;

        let (_, _, _, ua) = server.identity.resolve();
        let mut out = Vec::new();
        for item in items {
            let Some(item_id) = item.get("Id").and_then(|v| v.as_str()) else {
                continue;
            };
            let name = item
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("频道")
                .to_string();
            let stream_url =
                format!("{base}{prefix}/Videos/{item_id}/live.m3u8?api_key={token}&static=true");
            let logo = item
                .get("ImageTags")
                .and_then(|t| t.get("Primary"))
                .and_then(|v| v.as_str())
                .map(|tag| {
                    crate::media_ext::embyimg_url(&format!(
                        "{}/{}/Primary?maxWidth=240&tag={}",
                        server.id, item_id, tag
                    ))
                });
            let (is_ipv6, is_lan) = classify_stream_host(&stream_url);
            out.push(LiveChannel {
                id: deterministic_channel_id(sub_id, "媒体服直播", &name),
                subscription_id: sub_id.to_string(),
                name,
                group: "媒体服直播".to_string(),
                logo_url: logo,
                tvg_id: None,
                tvg_name: None,
                sources: vec![LiveChannelSource {
                    label: "直连流".to_string(),
                    url: stream_url,
                    user_agent: Some(ua.clone()),
                    referrer: None,
                    is_ipv6,
                    is_lan,
                }],
                is_favorite: false,
                epg: None,
            });
        }
        Ok(out)
    }

    /// Resolves whether a live stream URL should use the HTTP proxy or bypass directly
    /// (IPv6 literals, private LAN / udpxy IPs, and non-HTTP RTSP/RTMP protocols always bypass!)
    pub fn resolve_live_proxy_for_url(&self, stream_url: &str) -> Option<String> {
        let lower = stream_url.trim().to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return None;
        }
        let (is_ipv6, is_lan) = classify_stream_host(stream_url);
        if is_ipv6 || is_lan {
            return None;
        }
        self.proxy.current_status().effective_proxy_url
    }
}

pub fn classify_stream_host(raw_url: &str) -> (bool, bool) {
    let Ok(parsed) = Url::parse(raw_url) else {
        return (false, false);
    };
    match parsed.host() {
        Some(url::Host::Ipv6(_)) => (true, false),
        Some(url::Host::Ipv4(ip)) => (false, is_private_or_loopback_v4(ip)),
        Some(url::Host::Domain(d)) => {
            let dl = d.to_ascii_lowercase();
            let is_lan = dl == "localhost"
                || !dl.contains('.')
                || dl.ends_with(".local")
                || dl.ends_with(".lan");
            (false, is_lan)
        }
        None => (false, false),
    }
}

fn is_private_or_loopback_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

pub fn parse_m3u_or_txt_playlist(
    sub_id: &str,
    raw_content: &str,
) -> (Vec<LiveChannel>, Option<String>) {
    let content = raw_content.trim_start_matches('\u{feff}');
    let first_non_empty = content
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");

    let is_m3u = first_non_empty.starts_with("#EXTM3U")
        || content.lines().take(25).any(|l| l.trim_start().starts_with("#EXTINF"));

    if is_m3u {
        parse_extm3u(sub_id, content)
    } else {
        (parse_genre_txt(sub_id, content), None)
    }
}

fn parse_extm3u(sub_id: &str, content: &str) -> (Vec<LiveChannel>, Option<String>) {
    let mut header_epg: Option<String> = None;
    let mut ordered_keys: Vec<String> = Vec::new();
    let mut map: HashMap<String, LiveChannel> = HashMap::new();

    let mut pending_name: Option<String> = None;
    let mut pending_group = "默认分组".to_string();
    let mut pending_logo: Option<String> = None;
    let mut pending_tvg_id: Option<String> = None;
    let mut pending_tvg_name: Option<String> = None;
    let mut pending_ua: Option<String> = None;
    let mut pending_ref: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if line.starts_with("#EXTM3U") {
            header_epg = extract_quoted_attr(line, "x-tvg-url")
                .or_else(|| extract_quoted_attr(line, "url-tvg"))
                .and_then(|s| s.split(',').next().map(|u| u.trim().to_string()))
                .filter(|s| s.starts_with("http"));
            continue;
        }

        if line.starts_with("#EXTINF") {
            pending_group = extract_quoted_attr(line, "group-title")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "默认分组".to_string());
            pending_logo = extract_quoted_attr(line, "tvg-logo").filter(|s| s.starts_with("http"));
            pending_tvg_id = extract_quoted_attr(line, "tvg-id").filter(|s| !s.is_empty());
            pending_tvg_name = extract_quoted_attr(line, "tvg-name").filter(|s| !s.is_empty());
            pending_ua = extract_quoted_attr(line, "http-user-agent")
                .or_else(|| extract_quoted_attr(line, "user-agent"));
            pending_ref = extract_quoted_attr(line, "http-referrer")
                .or_else(|| extract_quoted_attr(line, "referrer"));

            let title = line
                .rsplit_once(',')
                .map(|(_, t)| t.trim())
                .filter(|t| !t.is_empty())
                .or(pending_tvg_name.as_deref())
                .unwrap_or("未命名频道")
                .to_string();
            pending_name = Some(title);
            continue;
        }

        if let Some(grp) = line.strip_prefix("#EXTGRP:") {
            let g = grp.trim();
            if !g.is_empty() {
                pending_group = g.to_string();
            }
            continue;
        }

        if let Some(opt) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some((k, v)) = opt.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim().trim_matches('"').to_string();
                if !val.is_empty() {
                    if kl.contains("user-agent") {
                        pending_ua = Some(val);
                    } else if kl.contains("referrer") || kl.contains("referer") {
                        pending_ref = Some(val);
                    }
                }
            }
            continue;
        }

        if line.starts_with('#') {
            continue;
        }

        if is_valid_stream_url(line) {
            let ch_name = pending_name
                .take()
                .unwrap_or_else(|| format!("频道 {}", ordered_keys.len() + 1));
            append_or_merge_channel_source(
                sub_id,
                &mut ordered_keys,
                &mut map,
                &pending_group,
                &ch_name,
                pending_logo.take(),
                pending_tvg_id.take(),
                pending_tvg_name.take(),
                line,
                pending_ua.take(),
                pending_ref.take(),
            );
        }
    }

    let channels = ordered_keys
        .into_iter()
        .filter_map(|k| map.remove(&k))
        .collect();
    (channels, header_epg)
}

fn parse_genre_txt(sub_id: &str, content: &str) -> Vec<LiveChannel> {
    let mut current_group = "默认频道".to_string();
    let mut ordered_keys: Vec<String> = Vec::new();
    let mut map: HashMap<String, LiveChannel> = HashMap::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }

        if let Some((left, right)) = line.split_once(',') {
            let l = left.trim();
            let r = right.trim();
            if r.eq_ignore_ascii_case("#genre#") {
                if !l.is_empty() {
                    current_group = l.to_string();
                }
                continue;
            }
            if !l.is_empty() {
                for url_part in r.split('#') {
                    let u = url_part.trim();
                    if is_valid_stream_url(u) {
                        append_or_merge_channel_source(
                            sub_id,
                            &mut ordered_keys,
                            &mut map,
                            &current_group,
                            l,
                            None,
                            None,
                            None,
                            u,
                            None,
                            None,
                        );
                    }
                }
            }
        }
    }

    ordered_keys
        .into_iter()
        .filter_map(|k| map.remove(&k))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn append_or_merge_channel_source(
    sub_id: &str,
    ordered_keys: &mut Vec<String>,
    map: &mut HashMap<String, LiveChannel>,
    group: &str,
    name: &str,
    logo: Option<String>,
    tvg_id: Option<String>,
    tvg_name: Option<String>,
    raw_url: &str,
    ua: Option<String>,
    referrer: Option<String>,
) {
    // Strip optional trailing "$线路备注" used by some Chinese playlists
    let (clean_url, custom_tag) = match raw_url.split_once('$') {
        Some((u, remark)) if is_valid_stream_url(u) => (
            u.trim().to_string(),
            Some(remark.trim().to_string()).filter(|s| !s.is_empty()),
        ),
        _ => (raw_url.trim().to_string(), None),
    };

    let (is_ipv6, is_lan) = classify_stream_host(&clean_url);
    let merge_key = format!("{}::{}", group.trim(), name.trim().to_uppercase());

    let entry = map.entry(merge_key.clone()).or_insert_with(|| {
        ordered_keys.push(merge_key);
        LiveChannel {
            id: deterministic_channel_id(sub_id, group, name),
            subscription_id: sub_id.to_string(),
            name: name.trim().to_string(),
            group: group.trim().to_string(),
            logo_url: logo.clone(),
            tvg_id: tvg_id.clone(),
            tvg_name: tvg_name.clone(),
            sources: Vec::new(),
            is_favorite: false,
            epg: None,
        }
    });

    if entry.logo_url.is_none() && logo.is_some() {
        entry.logo_url = logo;
    }
    if entry.tvg_id.is_none() && tvg_id.is_some() {
        entry.tvg_id = tvg_id;
    }
    if entry.tvg_name.is_none() && tvg_name.is_some() {
        entry.tvg_name = tvg_name;
    }

    if entry.sources.iter().any(|s| s.url == clean_url) {
        return;
    }

    let idx = entry.sources.len() + 1;
    let label = if let Some(tag) = custom_tag {
        tag
    } else if is_ipv6 {
        format!("线路 {idx} · IPv6")
    } else if is_lan {
        format!("线路 {idx} · 内网")
    } else {
        format!("线路 {idx}")
    };

    entry.sources.push(LiveChannelSource {
        label,
        url: clean_url,
        user_agent: ua,
        referrer,
        is_ipv6,
        is_lan,
    });
}

fn is_valid_stream_url(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("rtsp://")
        || lower.starts_with("rtmp://")
        || lower.starts_with("rtp://")
        || lower.starts_with("udp://")
        || lower.starts_with("mms://")
}

fn extract_quoted_attr(line: &str, attr_name: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{}=", attr_name.to_ascii_lowercase());
    let start = lower.find(&needle)? + needle.len();
    let rest = &line[start..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(stripped[..end].trim().to_string())
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        let end = stripped.find('\'')?;
        Some(stripped[..end].trim().to_string())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == ',')
            .unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    }
}

fn deterministic_channel_id(sub_id: &str, group: &str, name: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("{sub_id}_{group}_{name}").as_bytes());
    hex::encode(hasher.finalize())[..16].to_string()
}

/// Lightweight streaming XMLTV parser: maps both channel `@id` and `<display-name>` to today's programs
fn parse_xmltv_programs(xml: &str) -> HashMap<String, Vec<EpgProgramEntry>> {
    let mut id_to_names: HashMap<String, Vec<String>> = HashMap::new();
    let mut pos = 0usize;

    // 1. Extract <channel id="..."> <display-name>...</display-name> </channel>
    while let Some(rel) = xml[pos..].find("<channel ") {
        let tag_start = pos + rel;
        let Some(end_rel) = xml[tag_start..].find("</channel>") else {
            break;
        };
        let block = &xml[tag_start..tag_start + end_rel];
        pos = tag_start + end_rel + 10;

        if let Some(cid) = extract_quoted_attr(block, "id") {
            let mut names = Vec::new();
            let mut sub_pos = 0usize;
            while let Some(dn_rel) = block[sub_pos..].find("<display-name") {
                let dn_start = sub_pos + dn_rel;
                if let Some(gt) = block[dn_start..].find('>') {
                    let val_start = dn_start + gt + 1;
                    if let Some(lt) = block[val_start..].find("</display-name>") {
                        let val = xml_unescape(block[val_start..val_start + lt].trim());
                        if !val.is_empty() {
                            names.push(normalize_channel_key(&val));
                        }
                        sub_pos = val_start + lt + 15;
                        continue;
                    }
                }
                break;
            }
            id_to_names.insert(cid, names);
        }
    }

    // 2. Extract <programme start="..." stop="..." channel="..."> <title>...</title> </programme>
    let mut out: HashMap<String, Vec<EpgProgramEntry>> = HashMap::new();
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let min_keep = now_sec - 6 * 3600;
    let max_keep = now_sec + 18 * 3600;

    pos = 0;
    while let Some(rel) = xml[pos..].find("<programme ") {
        let tag_start = pos + rel;
        let Some(end_rel) = xml[tag_start..].find("</programme>") else {
            break;
        };
        let block = &xml[tag_start..tag_start + end_rel];
        pos = tag_start + end_rel + 12;

        let Some(header_end) = block.find('>') else {
            continue;
        };
        let header = &block[..header_end];
        let (Some(start_raw), Some(stop_raw), Some(ch_id)) = (
            extract_quoted_attr(header, "start"),
            extract_quoted_attr(header, "stop"),
            extract_quoted_attr(header, "channel"),
        ) else {
            continue;
        };

        let (Some((start_sec, start_hm)), Some((stop_sec, stop_hm))) =
            (parse_xmltv_timestamp(&start_raw), parse_xmltv_timestamp(&stop_raw))
        else {
            continue;
        };

        if stop_sec < min_keep || start_sec > max_keep {
            continue;
        }

        let Some(t_rel) = block.find("<title") else {
            continue;
        };
        let Some(t_gt) = block[t_rel..].find('>') else {
            continue;
        };
        let val_start = t_rel + t_gt + 1;
        let Some(t_end) = block[val_start..].find("</title>") else {
            continue;
        };
        let title = xml_unescape(block[val_start..val_start + t_end].trim());
        if title.is_empty() {
            continue;
        }

        let entry = EpgProgramEntry {
            start_epoch_sec: start_sec,
            stop_epoch_sec: stop_sec,
            start_hm,
            stop_hm,
            title,
        };

        let norm_id = normalize_channel_key(&ch_id);
        out.entry(norm_id).or_default().push(entry.clone());
        if let Some(aliases) = id_to_names.get(&ch_id) {
            for alias in aliases {
                out.entry(alias.clone()).or_default().push(entry.clone());
            }
        }
    }

    for list in out.values_mut() {
        list.sort_by_key(|e| e.start_epoch_sec);
    }
    out
}

fn lookup_channel_epg(
    ch: &LiveChannel,
    epg_map: &HashMap<String, Vec<EpgProgramEntry>>,
    now_sec: i64,
) -> Option<LiveEpgNowNext> {
    if epg_map.is_empty() {
        return None;
    }
    let mut keys = Vec::with_capacity(3);
    if let Some(id) = &ch.tvg_id {
        keys.push(normalize_channel_key(id));
    }
    if let Some(tn) = &ch.tvg_name {
        keys.push(normalize_channel_key(tn));
    }
    keys.push(normalize_channel_key(&ch.name));

    for k in keys {
        if let Some(list) = epg_map.get(&k) {
            if let Some(idx) = list
                .iter()
                .position(|p| p.start_epoch_sec <= now_sec && now_sec < p.stop_epoch_sec)
            {
                let curr = &list[idx];
                let span = (curr.stop_epoch_sec - curr.start_epoch_sec).max(1) as f64;
                let pct = (((now_sec - curr.start_epoch_sec) as f64) / span * 100.0).clamp(0.0, 100.0);
                let next = list.get(idx + 1);
                return Some(LiveEpgNowNext {
                    now_title: curr.title.clone(),
                    now_start_label: curr.start_hm.clone(),
                    now_end_label: curr.stop_hm.clone(),
                    progress_pct: pct,
                    next_title: next.map(|n| n.title.clone()),
                    next_start_label: next.map(|n| n.start_hm.clone()),
                });
            }
        }
    }
    None
}

fn normalize_channel_key(raw: &str) -> String {
    raw.trim()
        .to_uppercase()
        .replace(['-', '_', ' ', '高', '清', '频', '道'], "")
        .replace("HD", "")
        .replace("FHD", "")
}

/// Parses XMLTV timestamp like `20261227203000 +0800` into `(unix_epoch_sec, "20:30")`
fn parse_xmltv_timestamp(raw: &str) -> Option<(i64, String)> {
    let trimmed = raw.trim();
    if trimmed.len() < 14 {
        return None;
    }
    let digits = &trimmed[..14];
    let year: i32 = digits[0..4].parse().ok()?;
    let month: u32 = digits[4..6].parse().ok()?;
    let day: u32 = digits[6..8].parse().ok()?;
    let hour: i64 = digits[8..10].parse().ok()?;
    let min: i64 = digits[10..12].parse().ok()?;
    let sec: i64 = digits[12..14].parse().ok()?;

    let hm = format!("{hour:02}:{min:02}");

    let mut tz_offset_sec: i64 = 8 * 3600;
    let rest = trimmed[14..].trim();
    if rest.len() >= 5 && (rest.starts_with('+') || rest.starts_with('-')) {
        let sign: i64 = if rest.starts_with('-') { -1 } else { 1 };
        if let (Ok(tzh), Ok(tzm)) = (rest[1..3].parse::<i64>(), rest[3..5].parse::<i64>()) {
            tz_offset_sec = sign * (tzh * 3600 + tzm * 60);
        }
    }

    let days = days_from_civil(year, month, day)?;
    let utc_sec = days * 86400 + hour * 3600 + min * 60 + sec - tz_offset_sec;
    Some((utc_sec, hm))
}

/// Howard Hinnant's civil-to-days algorithm (exact days since 1970-01-01)
fn days_from_civil(y: i32, m: u32, d: u32) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe as i64 - 719468)
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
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
    fn test_parse_extm3u_attributes_epg_and_multisource_merge() {
        let sample = r#"#EXTM3U x-tvg-url="https://epg.example.com/e.xml,https://backup.example.com/e.xml"
#EXTINF:-1 tvg-id="CCTV1" tvg-name="CCTV-1综合" tvg-logo="https://img.example.com/cctv1.png" group-title="央视频道",CCTV-1
#EXTVLCOPT:http-user-agent=CustomTV/2.0
http://[2409:8087:1a01::1]:8080/live/cctv1.m3u8
#EXTINF:-1 group-title="央视频道",CCTV-1
http://192.168.1.2:4022/udp/239.1.1.1:5000$内网组播
"#;
        let (channels, epg) = parse_m3u_or_txt_playlist("sub1", sample);
        assert_eq!(epg.as_deref(), Some("https://epg.example.com/e.xml"));
        assert_eq!(channels.len(), 1, "Same group + channel name should merge sources");
        let ch = &channels[0];
        assert_eq!(ch.name, "CCTV-1");
        assert_eq!(ch.group, "央视频道");
        assert_eq!(ch.tvg_id.as_deref(), Some("CCTV1"));
        assert_eq!(ch.sources.len(), 2);
        assert!(ch.sources[0].is_ipv6);
        assert_eq!(ch.sources[0].user_agent.as_deref(), Some("CustomTV/2.0"));
        assert!(ch.sources[1].is_lan);
        assert_eq!(ch.sources[1].label, "内网组播");
    }

    #[test]
    fn test_parse_genre_txt_and_hash_split() {
        let txt = r#"
卫视频道,#genre#
湖南卫视,https://live.example.com/hunan1.m3u8#https://live.example.com/hunan2.m3u8$备用线
"#;
        let (channels, epg) = parse_m3u_or_txt_playlist("sub2", txt);
        assert!(epg.is_none());
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].group, "卫视频道");
        assert_eq!(channels[0].sources.len(), 2);
        assert_eq!(channels[0].sources[1].label, "备用线");
    }

    #[test]
    fn test_classify_stream_host_ipv6_and_lan() {
        assert_eq!(
            classify_stream_host("http://[2409:8087::88]:8089/index.m3u8"),
            (true, false)
        );
        assert_eq!(
            classify_stream_host("http://192.168.50.1:4022/rtp/239.0.0.1:1234"),
            (false, true)
        );
        assert_eq!(
            classify_stream_host("http://100.64.10.2:8080/live.ts"),
            (false, true)
        );
        assert_eq!(
            classify_stream_host("https://cdn.public-iptv.org/live/stream.m3u8"),
            (false, false)
        );
    }

    #[test]
    fn test_parse_xmltv_timestamp_utc_conversion() {
        // 1970-01-01 08:30:00 +0800 == 1800 epoch sec
        let (epoch, hm) = parse_xmltv_timestamp("19700101083000 +0800").expect("valid xmltv ts");
        assert_eq!(epoch, 1800);
        assert_eq!(hm, "08:30");
    }
}
