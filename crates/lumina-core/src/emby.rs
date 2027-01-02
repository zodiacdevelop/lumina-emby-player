use crate::content_filter::ContentFilterConfig;
use crate::proxy::ProxyManager;
use crate::storage::{ClientIdentityConfig, EmbyServerProfile, ServerRoute, StorageManager};
use reqwest::header::{HeaderMap, HeaderValue, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbyAuthResult {
    pub user_id: String,
    pub username: String,
    pub access_token: String,
    pub server_name: Option<String>,
    pub detected_server_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutePingResult {
    pub route_id: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub status_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyUserData {
    #[serde(default)]
    pub playback_position_ticks: i64,
    #[serde(default)]
    pub play_count: i32,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub played: bool,
    pub played_percentage: Option<f64>,
    pub unplayed_item_count: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyMediaStream {
    pub index: i64,
    #[serde(rename = "Type")]
    pub stream_type: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub display_title: Option<String>,
    pub title: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub is_forced: bool,
    #[serde(default)]
    pub is_external: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub bit_rate: Option<i64>,
    pub channels: Option<i32>,
    pub channel_layout: Option<String>,
    pub video_range: Option<String>,
    pub video_do_vi_title: Option<String>,
    pub color_transfer: Option<String>,
    pub color_primaries: Option<String>,
    pub average_frame_rate: Option<f64>,
    pub real_frame_rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyMediaSource {
    pub id: String,
    pub name: Option<String>,
    pub path: Option<String>,
    pub protocol: Option<String>,
    pub container: Option<String>,
    pub size: Option<u64>,
    pub bitrate: Option<i64>,
    pub run_time_ticks: Option<i64>,
    pub direct_stream_url: Option<String>,
    pub transcoding_url: Option<String>,
    #[serde(default)]
    pub is_remote: bool,
    #[serde(default)]
    pub supports_direct_play: bool,
    #[serde(default)]
    pub supports_direct_stream: bool,
    #[serde(default)]
    pub required_http_headers: HashMap<String, String>,
    #[serde(default)]
    pub media_streams: Vec<EmbyMediaStream>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyChapterInfo {
    pub start_position_ticks: i64,
    pub name: Option<String>,
    pub marker_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyPerson {
    pub id: Option<String>,
    pub name: String,
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub person_type: Option<String>,
    pub primary_image_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyMediaItem {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub original_title: Option<String>,
    #[serde(rename = "Type")]
    pub item_type: String,
    pub collection_type: Option<String>,
    pub overview: Option<String>,
    pub taglines: Option<Vec<String>>,
    pub genres: Option<Vec<String>>,
    pub production_year: Option<i32>,
    pub official_rating: Option<String>,
    pub community_rating: Option<f64>,
    pub critic_rating: Option<f64>,
    pub run_time_ticks: Option<i64>,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub season_id: Option<String>,
    pub season_name: Option<String>,
    pub index_number: Option<u32>,
    pub parent_index_number: Option<u32>,
    pub parent_backdrop_item_id: Option<String>,
    #[serde(default)]
    pub parent_backdrop_image_tags: Vec<String>,
    pub parent_logo_item_id: Option<String>,
    pub parent_logo_image_tag: Option<String>,
    pub series_primary_image_tag: Option<String>,
    #[serde(default)]
    pub image_tags: HashMap<String, String>,
    #[serde(default)]
    pub backdrop_image_tags: Vec<String>,
    #[serde(default)]
    pub user_data: EmbyUserData,
    #[serde(default)]
    pub media_sources: Vec<EmbyMediaSource>,
    #[serde(default)]
    pub chapters: Vec<EmbyChapterInfo>,
    #[serde(default)]
    pub people: Vec<EmbyPerson>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyItemsEnvelope {
    #[serde(default)]
    pub items: Vec<EmbyMediaItem>,
    #[serde(default)]
    pub total_record_count: usize,
    /// Server-side raw `StartIndex` cursor for the next page (`None` when the end of the server list is reached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSectionRow {
    pub id: String,
    pub title: String,
    pub library_id: Option<String>,
    pub card_shape: String, // "backdrop" | "poster"
    pub items: Vec<EmbyMediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeDashboardData {
    pub hero_items: Vec<EmbyMediaItem>,
    pub sections: Vec<HomeSectionRow>,
    pub libraries: Vec<EmbyMediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntroCreditsSegment {
    pub intro_start_sec: Option<f64>,
    pub intro_end_sec: Option<f64>,
    pub credits_start_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPlaybackSession {
    pub play_session_id: String,
    pub media_source_id: String,
    pub direct_stream_url: String,
    pub user_agent: String,
    #[serde(skip_serializing, default)]
    pub stream_auth_header: Option<String>,
    pub start_position_sec: f64,
    pub duration_sec: f64,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    pub media_sources: Vec<EmbyMediaSource>,
    pub external_subtitles: Vec<EmbyMediaStream>,
    pub chapters: Vec<EmbyChapterInfo>,
    pub segments: IntroCreditsSegment,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQueryParams {
    pub parent_id: Option<String>,
    pub include_item_types: Option<String>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub search_term: Option<String>,
    pub is_favorite: Option<bool>,
    pub is_played: Option<bool>,
    pub genre: Option<String>,
    /// Comma-separated production years (e.g. "2026" or "2020,2021,2022")
    #[serde(default)]
    pub years: Option<String>,
    /// A-Z quick index filter ("A".."Z", or "#" for non-alphabetic / numeric / CJK sorting prefix)
    #[serde(default)]
    pub name_starts_with: Option<String>,
    /// Resolution tier filter: "4k" | "1080p" | "720p"
    #[serde(default)]
    pub resolution: Option<String>,
    /// Dynamic range filter: "hdr" | "dovi" | "sdr"
    #[serde(default)]
    pub video_range: Option<String>,
    #[serde(default)]
    pub start_index: usize,
    #[serde(default)]
    pub limit: usize,
}

pub struct EmbyClient {
    proxy: Arc<ProxyManager>,
    storage: Option<Arc<StorageManager>>,
}

const ITEM_DETAIL_FIELDS: &str = "Overview,Taglines,Genres,MediaSources,MediaStreams,Chapters,People,CommunityRating,CriticRating,OfficialRating,ProductionYear,OriginalTitle,ParentId";
const CARD_FIELDS: &str = "Overview,Genres,CommunityRating,OfficialRating,ProductionYear,MediaSources,MediaStreams,PrimaryImageAspectRatio,ParentId";

impl EmbyClient {
    pub fn new(proxy: Arc<ProxyManager>) -> Self {
        Self {
            proxy,
            storage: None,
        }
    }

    pub fn with_storage(proxy: Arc<ProxyManager>, storage: Arc<StorageManager>) -> Self {
        Self {
            proxy,
            storage: Some(storage),
        }
    }

    fn active_filter(&self) -> ContentFilterConfig {
        self.storage
            .as_ref()
            .map(|s| s.config.read().settings.content_filter.clone())
            .unwrap_or_default()
    }

    fn http(&self) -> &reqwest::Client {
        self.proxy.api_client()
    }

    pub fn build_auth_headers(
        device_id: &str,
        identity: &ClientIdentityConfig,
        token: Option<&str>,
    ) -> HeaderMap {
        Self::build_headers(device_id, identity, token)
    }

    fn format_mediabrowser_auth_value(
        device_id: &str,
        identity: &ClientIdentityConfig,
        token: Option<&str>,
    ) -> String {
        let (client, device, version, _) = identity.resolve();
        let mut auth = format!(
            "MediaBrowser Client=\"{client}\", Device=\"{device}\", DeviceId=\"{device_id}\", Version=\"{version}\""
        );
        if let Some(tok) = token {
            auth.push_str(&format!(", Token=\"{tok}\""));
        }
        auth
    }

    fn build_headers(
        device_id: &str,
        identity: &ClientIdentityConfig,
        token: Option<&str>,
    ) -> HeaderMap {
        let (_, _, _, ua) = identity.resolve();
        let auth = Self::format_mediabrowser_auth_value(device_id, identity, token);

        let mut headers = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&ua) {
            headers.insert(USER_AGENT, v);
        }
        if let Ok(v) = HeaderValue::from_str(&auth) {
            headers.insert("X-Emby-Authorization", v.clone());
            headers.insert(reqwest::header::AUTHORIZATION, v);
        }
        if let Some(tok) = token {
            if let Ok(v) = HeaderValue::from_str(tok) {
                headers.insert("X-Emby-Token", v.clone());
                headers.insert("X-MediaBrowser-Token", v);
            }
        }
        headers
    }

    pub async fn authenticate_by_name(
        &self,
        base_url: &str,
        username: &str,
        password: &str,
        device_id: &str,
        identity: &ClientIdentityConfig,
        preferred_server_type: Option<&str>,
    ) -> Result<EmbyAuthResult, String> {
        let clean_base = normalize_server_url(base_url);
        let headers = Self::build_headers(device_id, identity, None);

        // Probe server public info to auto-detect Jellyfin vs Emby & prefix
        let mut detected_type = match preferred_server_type {
            Some(t) if t.eq_ignore_ascii_case("jellyfin") => "jellyfin".to_string(),
            _ => "emby".to_string(),
        };
        let mut server_name: Option<String> = None;

        let probe_order: &[(&str, &str)] = if detected_type == "jellyfin" {
            &[("", "jellyfin"), ("/emby", "emby")]
        } else {
            &[("/emby", "emby"), ("", "jellyfin")]
        };

        for (pfx, fallback_kind) in probe_order {
            let info_url = format!("{clean_base}{pfx}/System/Info/Public");
            if let Ok(r) = self.http().get(&info_url).headers(headers.clone()).send().await {
                if r.status().is_success() {
                    if let Ok(info_json) = r.json::<serde_json::Value>().await {
                        server_name = info_json
                            .get("ServerName")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let product = info_json
                            .get("ProductName")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if product.to_ascii_lowercase().contains("jellyfin") {
                            detected_type = "jellyfin".to_string();
                        } else if preferred_server_type.is_none() || preferred_server_type == Some("auto") {
                            detected_type = (*fallback_kind).to_string();
                        }
                        break;
                    }
                }
            }
        }

        let auth_prefixes: &[(&str, &str)] = if detected_type == "jellyfin" {
            &[("", "jellyfin"), ("/emby", "jellyfin")]
        } else {
            &[("/emby", "emby"), ("", "jellyfin")]
        };

        let body = serde_json::json!({
            "Username": username,
            "Pw": password,
        });

        let mut last_err = String::new();
        let mut auth_json: Option<serde_json::Value> = None;

        for (pfx, inferred_kind) in auth_prefixes {
            let auth_url = format!("{clean_base}{pfx}/Users/AuthenticateByName");
            match self
                .http()
                .post(&auth_url)
                .headers(headers.clone())
                .json(&body)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    if pfx.is_empty() && preferred_server_type.unwrap_or("auto") != "emby" {
                        detected_type = (*inferred_kind).to_string();
                    } else if pfx.is_empty() {
                        detected_type = "jellyfin".to_string();
                    }
                    auth_json = Some(
                        resp.json::<serde_json::Value>()
                            .await
                            .map_err(|e| format!("解析鉴权响应失败: {e}"))?,
                    );
                    break;
                }
                Ok(resp) => {
                    let status = resp.status();
                    let text = resp.text().await.unwrap_or_default();
                    // If 401 Unauthorized, credentials/UA rejected — no need to retry alternate prefix unless 404/405
                    last_err = format!(
                        "登录鉴权失败 (HTTP {status}): {}",
                        if text.is_empty() {
                            "请检查账号密码、线路域名或客户端兼容标识设置"
                        } else {
                            text.trim()
                        }
                    );
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        break;
                    }
                }
                Err(e) => {
                    last_err = format!("无法连接媒体服务器 ({clean_base}): {e}");
                    break;
                }
            }
        }

        let val = auth_json.ok_or_else(|| {
            if last_err.is_empty() {
                format!("无法连接媒体服务器 ({clean_base})")
            } else {
                last_err
            }
        })?;

        let access_token = val
            .get("AccessToken")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "响应缺少 AccessToken".to_string())?
            .to_string();

        let user_id = val
            .get("User")
            .and_then(|u| u.get("Id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| "响应缺少 User.Id".to_string())?
            .to_string();

        let resolved_username = val
            .get("User")
            .and_then(|u| u.get("Name"))
            .and_then(|v| v.as_str())
            .unwrap_or(username)
            .to_string();

        Ok(EmbyAuthResult {
            user_id,
            username: resolved_username,
            access_token,
            server_name,
            detected_server_type: detected_type,
        })
    }

    pub async fn ping_routes(
        &self,
        routes: &[ServerRoute],
        server_type: &str,
        device_id: &str,
        identity: &ClientIdentityConfig,
    ) -> Vec<RoutePingResult> {
        let prefix = if server_type.eq_ignore_ascii_case("jellyfin") {
            ""
        } else {
            "/emby"
        };
        let mut tasks = Vec::with_capacity(routes.len());
        for r in routes {
            let http = self.http().clone();
            let route_id = r.id.clone();
            let clean = normalize_server_url(&r.url);
            let headers = Self::build_headers(device_id, identity, None);

            tasks.push(tokio::spawn(async move {
                let url = format!("{clean}{prefix}/System/Info/Public");
                let start = Instant::now();
                match http.get(&url).headers(headers).send().await {
                    Ok(resp) if resp.status().is_success() || resp.status().as_u16() == 401 => {
                        let ms = start.elapsed().as_millis() as u64;
                        RoutePingResult {
                            route_id,
                            reachable: true,
                            latency_ms: Some(ms),
                            status_text: format!("{ms} ms"),
                        }
                    }
                    Ok(resp) => RoutePingResult {
                        route_id,
                        reachable: false,
                        latency_ms: None,
                        status_text: format!("HTTP {}", resp.status().as_u16()),
                    },
                    Err(_) => RoutePingResult {
                        route_id,
                        reachable: false,
                        latency_ms: None,
                        status_text: "超时".to_string(),
                    },
                }
            }));
        }

        let mut out = Vec::with_capacity(tasks.len());
        for t in tasks {
            if let Ok(res) = t.await {
                out.push(res);
            }
        }
        out
    }

    /// Unfiltered view list used by the Family Content Filter management panel so users can toggle hidden libraries back on.
    pub async fn get_views_raw(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/Views",
            server.active_url(),
            server.user_id
        );
        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取媒体库分类失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("获取媒体库分类返回 HTTP {}", resp.status()));
        }

        let env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .map_err(|e| format!("解析媒体库列表失败: {e}"))?;

        Ok(env
            .items
            .into_iter()
            .filter(|v| {
                !matches!(
                    v.collection_type.as_deref(),
                    Some("playlists") | Some("livetv") | Some("boxsets_hidden")
                )
            })
            .collect())
    }

    pub async fn get_views(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let filter = self.active_filter();
        let views = self.get_views_raw(server, device_id).await?;
        Ok(views
            .into_iter()
            .filter(|v| !filter.is_library_hidden(v))
            .collect())
    }

    pub async fn get_home_dashboard(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
    ) -> Result<HomeDashboardData, String> {
        let filter = self.active_filter();
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();
        let uid = &server.user_id;

        let raw_views = self.get_views_raw(server, device_id).await?;
        let libraries: Vec<EmbyMediaItem> = raw_views
            .iter()
            .filter(|v| !filter.is_library_hidden(v))
            .cloned()
            .collect();
        let has_hidden_libs = filter.enabled && libraries.len() < raw_views.len();

        let mut sections = Vec::new();
        let mut hero_items = Vec::new();

        if has_hidden_libs {
            // Strictly scope Resume & NextUp to visible library ParentIds so items inside hidden libraries never leak
            let mut resume_tasks = Vec::new();
            let mut nextup_tasks = Vec::new();
            for lib in libraries.iter().take(12) {
                let http1 = self.http().clone();
                let hdr1 = headers.clone();
                let r_url = format!(
                    "{base}{prefix}/Users/{uid}/Items/Resume?ParentId={}&Limit=12&Recursive=true&Fields={CARD_FIELDS}&MediaTypes=Video&EnableImageTypes=Primary,Backdrop,Thumb,Logo",
                    lib.id
                );
                resume_tasks.push(tokio::spawn(async move {
                    if let Ok(r) = http1.get(&r_url).headers(hdr1).send().await {
                        if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                            return env.items;
                        }
                    }
                    Vec::new()
                }));

                let http2 = self.http().clone();
                let hdr2 = headers.clone();
                let n_url = format!(
                    "{base}{prefix}/Shows/NextUp?UserId={uid}&ParentId={}&Limit=12&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop,Thumb,Logo",
                    lib.id
                );
                nextup_tasks.push(tokio::spawn(async move {
                    if let Ok(r) = http2.get(&n_url).headers(hdr2).send().await {
                        if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                            return env.items;
                        }
                    }
                    Vec::new()
                }));
            }

            let mut resume_merged = Vec::new();
            for t in resume_tasks {
                if let Ok(items) = t.await {
                    for it in items {
                        if !filter.is_emby_item_hidden(&it)
                            && !resume_merged.iter().any(|e: &EmbyMediaItem| e.id == it.id)
                        {
                            resume_merged.push(it);
                        }
                    }
                }
            }
            resume_merged.truncate(16);
            if !resume_merged.is_empty() {
                sections.push(HomeSectionRow {
                    id: "resume".to_string(),
                    title: "继续观看".to_string(),
                    library_id: None,
                    card_shape: "backdrop".to_string(),
                    items: resume_merged,
                });
            }

            let mut nextup_merged = Vec::new();
            for t in nextup_tasks {
                if let Ok(items) = t.await {
                    for it in items {
                        if !filter.is_emby_item_hidden(&it)
                            && !nextup_merged.iter().any(|e: &EmbyMediaItem| e.id == it.id)
                        {
                            nextup_merged.push(it);
                        }
                    }
                }
            }
            nextup_merged.truncate(16);
            if !nextup_merged.is_empty() {
                sections.push(HomeSectionRow {
                    id: "nextup".to_string(),
                    title: "接下来播放".to_string(),
                    library_id: None,
                    card_shape: "backdrop".to_string(),
                    items: nextup_merged,
                });
            }
        } else {
            let resume_url = format!(
                "{base}{prefix}/Users/{uid}/Items/Resume?Limit=16&Recursive=true&Fields={CARD_FIELDS}&MediaTypes=Video&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
            );
            let hero_url = format!(
                "{base}{prefix}/Users/{uid}/Items?IncludeItemTypes=Movie,Series&Recursive=true&SortBy=DateCreated,CommunityRating&SortOrder=Descending&Limit=12&Fields={CARD_FIELDS}&ImageTypes=Backdrop&EnableImageTypes=Primary,Backdrop,Logo"
            );
            let nextup_url = format!(
                "{base}{prefix}/Shows/NextUp?UserId={uid}&Limit=16&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
            );

            let (resume_resp, hero_resp, nextup_resp) = tokio::join!(
                self.http().get(&resume_url).headers(headers.clone()).send(),
                self.http().get(&hero_url).headers(headers.clone()).send(),
                self.http().get(&nextup_url).headers(headers.clone()).send(),
            );

            if let Ok(r) = resume_resp {
                if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                    let filtered: Vec<EmbyMediaItem> = env
                        .items
                        .into_iter()
                        .filter(|i| !filter.is_emby_item_hidden(i))
                        .collect();
                    if !filtered.is_empty() {
                        sections.push(HomeSectionRow {
                            id: "resume".to_string(),
                            title: "继续观看".to_string(),
                            library_id: None,
                            card_shape: "backdrop".to_string(),
                            items: filtered,
                        });
                    }
                }
            }

            if let Ok(r) = nextup_resp {
                if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                    let filtered: Vec<EmbyMediaItem> = env
                        .items
                        .into_iter()
                        .filter(|i| !filter.is_emby_item_hidden(i))
                        .collect();
                    if !filtered.is_empty() {
                        sections.push(HomeSectionRow {
                            id: "nextup".to_string(),
                            title: "接下来播放".to_string(),
                            library_id: None,
                            card_shape: "backdrop".to_string(),
                            items: filtered,
                        });
                    }
                }
            }

            if let Ok(r) = hero_resp {
                if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                    hero_items = env
                        .items
                        .into_iter()
                        .filter(|i| !filter.is_emby_item_hidden(i))
                        .filter(|i| {
                            !i.backdrop_image_tags.is_empty()
                                || i.image_tags.contains_key("Primary")
                        })
                        .take(6)
                        .collect();
                }
            }
        }

        // Concurrently load "Latest" for up to 8 visible libraries
        let mut latest_tasks = Vec::new();
        for lib in libraries.iter().take(8) {
            let http = self.http().clone();
            let hdrs = headers.clone();
            let lib_id = lib.id.clone();
            let lib_name = lib.name.clone();
            let filter_cl = filter.clone();
            let url = format!(
                "{base}{prefix}/Users/{uid}/Items/Latest?ParentId={lib_id}&Limit=18&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop,Logo"
            );
            latest_tasks.push(tokio::spawn(async move {
                if let Ok(resp) = http.get(&url).headers(hdrs).send().await {
                    if let Ok(items) = resp.json::<Vec<EmbyMediaItem>>().await {
                        let clean: Vec<EmbyMediaItem> = items
                            .into_iter()
                            .filter(|i| !filter_cl.is_emby_item_hidden(i))
                            .collect();
                        if !clean.is_empty() {
                            return Some(HomeSectionRow {
                                id: format!("latest_{lib_id}"),
                                title: format!("最新添加 · {lib_name}"),
                                library_id: Some(lib_id),
                                card_shape: "poster".to_string(),
                                items: clean,
                            });
                        }
                    }
                }
                None
            }));
        }

        for task in latest_tasks {
            if let Ok(Some(row)) = task.await {
                if hero_items.len() < 6 {
                    for candidate in &row.items {
                        if hero_items.len() >= 6 {
                            break;
                        }
                        if !hero_items.iter().any(|h| h.id == candidate.id)
                            && (!candidate.backdrop_image_tags.is_empty()
                                || candidate.image_tags.contains_key("Primary"))
                        {
                            hero_items.push(candidate.clone());
                        }
                    }
                }
                sections.push(row);
            }
        }

        Ok(HomeDashboardData {
            hero_items,
            sections,
            libraries,
        })
    }

    pub async fn query_items(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        params: &LibraryQueryParams,
    ) -> Result<EmbyItemsEnvelope, String> {
        let filter = self.active_filter();
        if let Some(pid) = params.parent_id.as_deref().filter(|s| !s.is_empty()) {
            if filter.is_library_id_hidden(pid) {
                return Ok(EmbyItemsEnvelope::default());
            }
            return self
                .query_items_single(server, device_id, params, &filter)
                .await;
        }

        // Unscoped query (e.g. Global Search): if any library on this server is hidden,
        // fan out strictly across visible libraries so hidden library items never appear in search!
        if filter.enabled {
            if let Ok(raw_views) = self.get_views_raw(server, device_id).await {
                let visible: Vec<EmbyMediaItem> = raw_views
                    .iter()
                    .filter(|v| !filter.is_library_hidden(v))
                    .cloned()
                    .collect();
                if visible.len() < raw_views.len() {
                    let mut merged_items = Vec::new();
                    for lib in visible.iter().take(12) {
                        let mut scoped = LibraryQueryParams {
                            parent_id: Some(lib.id.clone()),
                            ..params.clone()
                        };
                        scoped.limit = params.limit.clamp(1, 200);
                        if let Ok(env) = self
                            .query_items_single(server, device_id, &scoped, &filter)
                            .await
                        {
                            for it in env.items {
                                if !merged_items.iter().any(|e: &EmbyMediaItem| e.id == it.id) {
                                    merged_items.push(it);
                                }
                            }
                        }
                    }
                    let total = merged_items.len();
                    merged_items.truncate(params.limit.clamp(1, 200));
                    return Ok(EmbyItemsEnvelope {
                        items: merged_items,
                        total_record_count: total,
                        next_start_index: None,
                    });
                }
            }
        }

        self.query_items_single(server, device_id, params, &filter)
            .await
    }

    async fn query_items_single(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        params: &LibraryQueryParams,
        filter: &ContentFilterConfig,
    ) -> Result<EmbyItemsEnvelope, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/Items",
            server.active_url(),
            server.user_id
        );

        let req_limit = params.limit.clamp(1, 200);
        let mut cur_start = params.start_index;
        let mut collected: Vec<EmbyMediaItem> = Vec::new();
        let mut server_total: usize = 0;
        let mut total_removed: usize = 0;
        let mut reached_end = false;

        let has_client_media_filter = params
            .video_range
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
            || params
                .resolution
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty());
        let needs_lookahead = filter.enabled || has_client_media_filter;
        let max_hops = if needs_lookahead { 5 } else { 1 };
        for _ in 0..max_hops {
            let mut query: Vec<(&str, String)> = vec![
                ("Recursive", "true".to_string()),
                ("Fields", CARD_FIELDS.to_string()),
                ("EnableImageTypes", "Primary,Backdrop,Logo,Thumb".to_string()),
                ("StartIndex", cur_start.to_string()),
                ("Limit", req_limit.to_string()),
                (
                    "SortBy",
                    params
                        .sort_by
                        .clone()
                        .unwrap_or_else(|| "DateCreated,SortName".to_string()),
                ),
                (
                    "SortOrder",
                    params
                        .sort_order
                        .clone()
                        .unwrap_or_else(|| "Descending".to_string()),
                ),
            ];

            if let Some(pid) = &params.parent_id {
                if !pid.is_empty() {
                    query.push(("ParentId", pid.clone()));
                }
            }
            if let Some(types) = &params.include_item_types {
                if !types.is_empty() {
                    query.push(("IncludeItemTypes", types.clone()));
                }
            } else {
                query.push(("IncludeItemTypes", "Movie,Series".to_string()));
            }
            if let Some(term) = &params.search_term {
                if !term.trim().is_empty() {
                    query.push(("SearchTerm", term.trim().to_string()));
                }
            }
            if let Some(fav) = params.is_favorite {
                if fav {
                    query.push(("Filters", "IsFavorite".to_string()));
                }
            }
            if let Some(played) = params.is_played {
                query.push(("IsPlayed", played.to_string()));
            }
            if let Some(genre) = &params.genre {
                if !genre.is_empty() {
                    query.push(("Genres", genre.clone()));
                }
            }
            if let Some(years) = params.years.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                query.push(("Years", years.to_string()));
            }
            if let Some(letter) = params
                .name_starts_with
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if letter == "#" {
                    query.push(("NameLessThan", "A".to_string()));
                } else {
                    query.push(("NameStartsWith", letter.to_uppercase()));
                }
            }
            if let Some(res) = params
                .resolution
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match res.to_ascii_lowercase().as_str() {
                    "4k" | "2160p" => query.push(("MinWidth", "3800".to_string())),
                    "1080p" => {
                        query.push(("MinWidth", "1900".to_string()));
                        query.push(("MaxWidth", "3799".to_string()));
                    }
                    "720p" | "sd" => query.push(("MaxWidth", "1899".to_string())),
                    _ => {}
                }
            }

            let resp = self
                .http()
                .get(&url)
                .headers(headers.clone())
                .query(&query)
                .send()
                .await
                .map_err(|e| format!("查询媒体列表失败: {e}"))?;

            if !resp.status().is_success() {
                return Err(format!("查询媒体列表返回 HTTP {}", resp.status()));
            }

            let mut page_env = resp
                .json::<EmbyItemsEnvelope>()
                .await
                .map_err(|e| format!("解析媒体列表失败: {e}"))?;

            server_total = page_env.total_record_count;
            let raw_count = page_env.items.len();
            cur_start += raw_count;

            if raw_count == 0 || cur_start >= server_total || raw_count < req_limit {
                reached_end = true;
            }

            if filter.enabled {
                page_env.items.retain(|i| !filter.is_emby_item_hidden(i));
            }
            if has_client_media_filter {
                page_env.items.retain(|i| {
                    matches_client_media_filter(
                        i,
                        params.resolution.as_deref(),
                        params.video_range.as_deref(),
                    )
                });
            }
            total_removed += raw_count.saturating_sub(page_env.items.len());
            collected.extend(page_env.items);

            if !needs_lookahead || reached_end || !collected.is_empty() {
                break;
            }
        }

        let adjusted_total = if needs_lookahead {
            if params.start_index == 0 && reached_end {
                collected.len()
            } else {
                server_total
                    .saturating_sub(total_removed)
                    .max(collected.len() + usize::from(!reached_end))
            }
        } else {
            server_total
        };

        Ok(EmbyItemsEnvelope {
            items: collected,
            total_record_count: adjusted_total,
            next_start_index: if reached_end { None } else { Some(cur_start) },
        })
    }

    pub async fn get_library_genres(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let filter = self.active_filter();
        if let Some(pid) = parent_id.filter(|s| !s.is_empty()) {
            if filter.is_library_id_hidden(pid) {
                return Ok(Vec::new());
            }
        }
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!("{}{prefix}/Genres", server.active_url());
        let mut query: Vec<(&str, String)> = vec![
            ("UserId", server.user_id.clone()),
            ("Recursive", "true".to_string()),
            ("IncludeItemTypes", "Movie,Series".to_string()),
            ("SortBy", "SortName".to_string()),
            ("SortOrder", "Ascending".to_string()),
        ];
        if let Some(pid) = parent_id.filter(|s| !s.is_empty()) {
            query.push(("ParentId", pid.to_string()));
        }
        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .query(&query)
            .send()
            .await
            .map_err(|e| format!("获取流派列表失败: {e}"))?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .unwrap_or_default();
        let mut names = Vec::new();
        for g in env.items {
            let trimmed = g.name.trim();
            if trimmed.is_empty() {
                continue;
            }
            if filter.enabled && filter.is_text_blocked(trimmed) {
                continue;
            }
            if !names.iter().any(|existing: &String| existing.eq_ignore_ascii_case(trimmed)) {
                names.push(trimmed.to_string());
            }
        }
        Ok(names)
    }

    pub async fn get_item_detail(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
    ) -> Result<EmbyMediaItem, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/Items/{}?Fields={ITEM_DETAIL_FIELDS}",
            server.active_url(),
            server.user_id,
            item_id
        );

        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取影片详情失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("影片详情接口返回 HTTP {}", resp.status()));
        }

        resp.json::<EmbyMediaItem>()
            .await
            .map_err(|e| format!("解析影片详情失败: {e}"))
    }

    pub async fn get_seasons(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        series_id: &str,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Shows/{}/Seasons?UserId={}&Fields=Overview",
            server.active_url(),
            series_id,
            server.user_id
        );

        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取分季信息失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("获取分季返回 HTTP {}", resp.status()));
        }

        let env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .map_err(|e| e.to_string())?;
        Ok(env.items)
    }

    pub async fn get_episodes(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        series_id: &str,
        season_id: Option<&str>,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let mut url = format!(
            "{}{prefix}/Shows/{}/Episodes?UserId={}&Fields=Overview,MediaSources,MediaStreams,Chapters",
            server.active_url(),
            series_id,
            server.user_id
        );
        if let Some(sid) = season_id {
            if !sid.is_empty() {
                url.push_str(&format!("&SeasonId={sid}"));
            }
        }

        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取剧集列表失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("获取剧集列表返回 HTTP {}", resp.status()));
        }

        let env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .map_err(|e| e.to_string())?;
        Ok(env.items)
    }

    pub async fn get_similar_items(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        limit: u32,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let base = server.active_url();
        let url = format!(
            "{base}{prefix}/Items/{item_id}/Similar?UserId={}&Limit={}&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop",
            server.user_id,
            limit.clamp(1, 30)
        );
        let resp = self
            .http()
            .get(&url)
            .headers(headers.clone())
            .send()
            .await
            .map_err(|e| format!("获取相似影片失败: {e}"))?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let mut env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .unwrap_or_default();
        let filter = self.active_filter();
        if filter.enabled {
            env.items.retain(|i| !filter.is_emby_item_hidden(i));
            // When any library is hidden on this server, intersect candidate IDs against visible
            // libraries so items residing inside hidden libraries never leak into Similar recommendations.
            if !env.items.is_empty() {
                if let Ok(raw_views) = self.get_views_raw(server, device_id).await {
                    let visible_libs: Vec<EmbyMediaItem> = raw_views
                        .iter()
                        .filter(|v| !filter.is_library_hidden(v))
                        .cloned()
                        .collect();
                    if visible_libs.len() < raw_views.len() {
                        let ids_csv = env
                            .items
                            .iter()
                            .map(|i| i.id.as_str())
                            .collect::<Vec<_>>()
                            .join(",");
                        let mut verify_tasks = Vec::new();
                        for lib in visible_libs.iter().take(12) {
                            let http = self.http().clone();
                            let hdrs = headers.clone();
                            let check_url = format!(
                                "{base}{prefix}/Users/{}/Items?ParentId={}&Recursive=true&Ids={ids_csv}",
                                server.user_id, lib.id
                            );
                            verify_tasks.push(tokio::spawn(async move {
                                if let Ok(r) = http.get(&check_url).headers(hdrs).send().await {
                                    if let Ok(e) = r.json::<EmbyItemsEnvelope>().await {
                                        return e.items.into_iter().map(|x| x.id).collect::<Vec<_>>();
                                    }
                                }
                                Vec::new()
                            }));
                        }
                        let mut allowed_ids = std::collections::HashSet::new();
                        for t in verify_tasks {
                            if let Ok(ids) = t.await {
                                allowed_ids.extend(ids);
                            }
                        }
                        env.items.retain(|i| allowed_ids.contains(&i.id));
                    }
                }
            }
        }
        Ok(env.items)
    }

    pub async fn get_person_credits(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        person_id: &str,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let filter = self.active_filter();
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let base = server.active_url();

        if filter.enabled {
            if let Ok(raw_views) = self.get_views_raw(server, device_id).await {
                let visible_libs: Vec<EmbyMediaItem> = raw_views
                    .iter()
                    .filter(|v| !filter.is_library_hidden(v))
                    .cloned()
                    .collect();
                if visible_libs.len() < raw_views.len() {
                    let mut tasks = Vec::new();
                    for lib in visible_libs.iter().take(12) {
                        let http = self.http().clone();
                        let hdrs = headers.clone();
                        let scoped_url = format!(
                            "{base}{prefix}/Users/{}/Items?PersonIds={person_id}&ParentId={}&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=PremiereDate,SortName&SortOrder=Descending&Limit=40&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop",
                            server.user_id, lib.id
                        );
                        tasks.push(tokio::spawn(async move {
                            if let Ok(r) = http.get(&scoped_url).headers(hdrs).send().await {
                                if let Ok(e) = r.json::<EmbyItemsEnvelope>().await {
                                    return e.items;
                                }
                            }
                            Vec::new()
                        }));
                    }
                    let mut merged = Vec::new();
                    for t in tasks {
                        if let Ok(items) = t.await {
                            for it in items {
                                if !filter.is_emby_item_hidden(&it)
                                    && !merged.iter().any(|e: &EmbyMediaItem| e.id == it.id)
                                {
                                    merged.push(it);
                                }
                            }
                        }
                    }
                    merged.truncate(40);
                    return Ok(merged);
                }
            }
        }

        let url = format!(
            "{base}{prefix}/Users/{}/Items?PersonIds={person_id}&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=PremiereDate,SortName&SortOrder=Descending&Limit=40&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop",
            server.user_id
        );
        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取演职员作品失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("获取演职员作品返回 HTTP {}", resp.status()));
        }
        let mut env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .map_err(|e| e.to_string())?;
        if filter.enabled {
            env.items.retain(|i| !filter.is_emby_item_hidden(i));
        }
        Ok(env.items)
    }

    pub async fn get_collection_items(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        collection_id: &str,
    ) -> Result<Vec<EmbyMediaItem>, String> {
        let filter = self.active_filter();
        if filter.is_library_id_hidden(collection_id) {
            return Ok(Vec::new());
        }
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/Items?ParentId={collection_id}&SortBy=PremiereDate,SortName&SortOrder=Ascending&Limit=100&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop",
            server.active_url(),
            server.user_id
        );
        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("获取合集内容失败: {e}"))?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let mut env = resp
            .json::<EmbyItemsEnvelope>()
            .await
            .unwrap_or_default();
        if filter.enabled {
            env.items.retain(|i| !filter.is_emby_item_hidden(i));
        }
        Ok(env.items)
    }

    /// Negotiates 100% Direct-Play PlaybackInfo so Emby Server NEVER transcodes and always yields
    /// the static stream endpoint compatible with 302 Alist / Cloud Drive redirects.
    pub async fn resolve_direct_playback(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        preferred_media_source_id: Option<&str>,
        resume_from_saved: bool,
    ) -> Result<ResolvedPlaybackSession, String> {
        self.resolve_playback_for_client(
            server,
            device_id,
            item_id,
            preferred_media_source_id,
            resume_from_saved,
            false,
        )
        .await
    }

    /// Resolves playback session with optional Apple `AVPlayer` container-compatibility negotiation:
    /// when `prefer_avplayer_compatible` is true, native `.mp4`/`.m4v`/`.mov`/`.m3u8` sources still use
    /// 100% DirectPlay + 302 Range relay, while non-AVPlayer containers (`.mkv`/`.avi`/`.webm`) request
    /// lossless `AllowVideoStreamCopy: true` fMP4 HLS remuxing from Emby / Jellyfin.
    pub async fn resolve_playback_for_client(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        preferred_media_source_id: Option<&str>,
        resume_from_saved: bool,
        prefer_avplayer_compatible: bool,
    ) -> Result<ResolvedPlaybackSession, String> {
        let token = server.access_token()?;
        let (_, _, _, ua) = server.identity.resolve();
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();

        let item = self.get_item_detail(server, device_id, item_id).await?;
        let saved_ticks = item.user_data.playback_position_ticks;
        let total_ticks = item.run_time_ticks.unwrap_or(0);
        let near_end_finished =
            total_ticks > 300_000_000 && saved_ticks >= (total_ticks / 100) * 96;
        let start_position_sec = if resume_from_saved && saved_ticks > 0 && !near_end_finished {
            (saved_ticks as f64) / 10_000_000.0
        } else {
            0.0
        };

        let mut segments = extract_intro_credits_segments(&item.chapters, item.run_time_ticks);

        // Jellyfin 10.10+ Media Segments API (`GET /MediaSegments/{itemId}`) for accurate Intro / Outro markers
        if server.server_type.eq_ignore_ascii_case("jellyfin")
            && (segments.intro_end_sec.is_none() || segments.credits_start_sec.is_none())
        {
            if let Some(jf_seg) = self
                .fetch_jellyfin_media_segments(server, device_id, item_id, &token)
                .await
            {
                merge_intro_credits_segments(&mut segments, &jf_seg);
            }
        }

        let preview_src = if let Some(pref_id) = preferred_media_source_id {
            item.media_sources
                .iter()
                .find(|m| m.id == pref_id)
                .or_else(|| item.media_sources.first())
        } else {
            item.media_sources.first()
        };
        let needs_avplayer_remux = prefer_avplayer_compatible
            && preview_src.is_some_and(|src| {
                let ext = normalize_stream_container_ext(src.container.as_deref(), src.path.as_deref());
                let is_hls = src
                    .path
                    .as_deref()
                    .is_some_and(is_hls_playlist_url);
                !is_hls && !matches!(ext.as_str(), "mp4" | "m4v" | "mov")
            });

        let playback_info_url = format!(
            "{base}{prefix}/Items/{item_id}/PlaybackInfo?UserId={}",
            server.user_id
        );

        let mut payload = if needs_avplayer_remux {
            serde_json::json!({
                "UserId": server.user_id,
                "AutoOpenLiveStream": true,
                "EnableDirectPlay": false,
                "EnableDirectStream": true,
                "EnableTranscoding": true,
                "AllowVideoStreamCopy": true,
                "AllowAudioStreamCopy": true,
                "MaxStreamingBitrate": 1_000_000_000i64,
                "DeviceProfile": build_apple_avplayer_remux_device_profile()
            })
        } else {
            serde_json::json!({
                "UserId": server.user_id,
                "AutoOpenLiveStream": false,
                "EnableDirectPlay": true,
                "EnableDirectStream": true,
                "EnableTranscoding": false,
                "AllowVideoStreamCopy": true,
                "AllowAudioStreamCopy": true,
                "MaxStreamingBitrate": 1_000_000_000i64,
                "DeviceProfile": build_direct_play_device_profile()
            })
        };

        if let Some(ms_id) = preferred_media_source_id {
            if !ms_id.is_empty() {
                payload["MediaSourceId"] = serde_json::Value::String(ms_id.to_string());
            }
        }

        let resp = self
            .http()
            .post(&playback_info_url)
            .headers(headers)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("协商 PlaybackInfo 失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("PlaybackInfo 接口返回 HTTP {}", resp.status()));
        }

        let pb_val = resp
            .json::<serde_json::Value>()
            .await
            .map_err(|e| format!("解析 PlaybackInfo 失败: {e}"))?;

        let play_session_id = pb_val
            .get("PlaySessionId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        let media_sources: Vec<EmbyMediaSource> = pb_val
            .get("MediaSources")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_else(|| item.media_sources.clone());

        let selected = if let Some(pref_id) = preferred_media_source_id {
            media_sources
                .iter()
                .find(|m| m.id == pref_id)
                .or_else(|| media_sources.first())
        } else {
            media_sources.first()
        }
        .ok_or_else(|| "当前影片没有可用的媒体源 (MediaSources 为空)".to_string())?;

        let (direct_stream_url, is_external_http_stream) = if needs_avplayer_remux {
            if let Some(tr) = selected
                .transcoding_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                (resolve_relative_server_media_url(&base, prefix, tr, &token), false)
            } else {
                build_direct_stream_url(&base, prefix, item_id, selected, &token, &play_session_id)
            }
        } else {
            build_direct_stream_url(&base, prefix, item_id, selected, &token, &play_session_id)
        };

        let effective_ua = selected
            .required_http_headers
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case("user-agent") && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or(ua);

        let required_auth = selected
            .required_http_headers
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case("authorization") && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string());

        let stream_auth_header = if let Some(custom_auth) = required_auth {
            Some(custom_auth)
        } else if is_external_http_stream {
            None
        } else {
            Some(Self::format_mediabrowser_auth_value(
                device_id,
                &server.identity,
                Some(&token),
            ))
        };

        let external_subtitles = selected
            .media_streams
            .iter()
            .filter(|s| s.stream_type == "Subtitle" && s.is_external)
            .cloned()
            .collect();

        let file_name = extract_clean_display_file_name(selected, &item.name);

        let resolved_ticks = selected
            .run_time_ticks
            .filter(|&t| t > 0)
            .or_else(|| item.run_time_ticks.filter(|&t| t > 0))
            .unwrap_or(0);
        let duration_sec = (resolved_ticks as f64) / 10_000_000.0;

        Ok(ResolvedPlaybackSession {
            play_session_id,
            media_source_id: selected.id.clone(),
            direct_stream_url,
            user_agent: effective_ua,
            stream_auth_header,
            start_position_sec,
            duration_sec,
            file_name,
            file_size: selected.size,
            media_sources,
            external_subtitles,
            chapters: item.chapters,
            segments,
        })
    }

    async fn fetch_jellyfin_media_segments(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        token: &str,
    ) -> Option<IntroCreditsSegment> {
        let headers = Self::build_headers(device_id, &server.identity, Some(token));
        let base = server.active_url();
        let prefix = server.api_prefix();
        let url = format!("{base}{prefix}/MediaSegments/{item_id}");
        let resp = tokio::time::timeout(
            Duration::from_millis(2200),
            self.http().get(&url).headers(headers).send(),
        )
        .await
        .ok()?
        .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body = resp.json::<serde_json::Value>().await.ok()?;
        parse_jellyfin_media_segments_json(&body)
    }

    pub async fn report_playing(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
        play_session_id: &str,
        position_sec: f64,
    ) -> Result<(), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!("{}{prefix}/Sessions/Playing", server.active_url());
        let ticks = (position_sec.max(0.0) * 10_000_000.0) as i64;

        let body = serde_json::json!({
            "ItemId": item_id,
            "MediaSourceId": media_source_id,
            "PlaySessionId": play_session_id,
            "PositionTicks": ticks,
            "PlayMethod": "DirectPlay",
            "CanSeek": true,
            "IsPaused": false,
        });

        let resp = self
            .http()
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Report playing HTTP {}", resp.status()));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn report_progress(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
        play_session_id: &str,
        position_sec: f64,
        is_paused: bool,
        event_name: &str,
    ) -> Result<(), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!("{}{prefix}/Sessions/Playing/Progress", server.active_url());
        let ticks = (position_sec.max(0.0) * 10_000_000.0) as i64;

        let body = serde_json::json!({
            "ItemId": item_id,
            "MediaSourceId": media_source_id,
            "PlaySessionId": play_session_id,
            "PositionTicks": ticks,
            "IsPaused": is_paused,
            "PlayMethod": "DirectPlay",
            "EventName": event_name,
        });

        let resp = self
            .http()
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Report progress HTTP {}", resp.status()));
        }
        Ok(())
    }

    pub async fn report_stopped(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
        play_session_id: &str,
        position_sec: f64,
    ) -> Result<(), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let base = server.active_url();
        let url = format!("{base}{prefix}/Sessions/Playing/Stopped");
        let ticks = (position_sec.max(0.0) * 10_000_000.0) as i64;

        let body = serde_json::json!({
            "ItemId": item_id,
            "MediaSourceId": media_source_id,
            "PlaySessionId": play_session_id,
            "PositionTicks": ticks,
        });

        let resp = self
            .http()
            .post(&url)
            .headers(headers.clone())
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Report stopped HTTP {}", resp.status()));
        }

        // Best-effort cleanup of any active HLS remux / transcode job (`ffmpeg`) on Emby/Jellyfin
        // (e.g. Apple AVPlayer lossless fMP4 HLS remuxing for MKV/AVI/WebM containers).
        if !play_session_id.trim().is_empty() {
            let enc_url = format!("{base}{prefix}/Videos/ActiveEncodings");
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                self.http()
                    .delete(&enc_url)
                    .headers(headers)
                    .query(&[
                        ("DeviceId", device_id),
                        ("PlaySessionId", play_session_id.trim()),
                    ])
                    .send(),
            )
            .await;
        }
        Ok(())
    }

    pub async fn report_offline_progress_flush(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
        position_sec: f64,
        completed: bool,
    ) -> Result<(), String> {
        if completed {
            self.set_played_status(server, device_id, item_id, true)
                .await?;
        } else {
            let sid = uuid::Uuid::new_v4().simple().to_string();
            let _ = self
                .report_playing(server, device_id, item_id, media_source_id, &sid, position_sec)
                .await;
            self.report_stopped(server, device_id, item_id, media_source_id, &sid, position_sec)
                .await?;
        }
        Ok(())
    }

    pub async fn set_played_status(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        played: bool,
    ) -> Result<(), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/PlayedItems/{}",
            server.active_url(),
            server.user_id,
            item_id
        );
        let req = if played {
            self.http().post(&url).headers(headers)
        } else {
            self.http().delete(&url).headers(headers)
        };
        req.send().await.map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn set_favorite_status(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        favorite: bool,
    ) -> Result<(), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/FavoriteItems/{}",
            server.active_url(),
            server.user_id,
            item_id
        );
        let req = if favorite {
            self.http().post(&url).headers(headers)
        } else {
            self.http().delete(&url).headers(headers)
        };
        req.send().await.map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn fetch_image_bytes(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        image_type: &str,
        tag: Option<&str>,
        max_width: Option<u32>,
    ) -> Result<(Vec<u8>, String), String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let mut url = format!(
            "{}{prefix}/Items/{item_id}/Images/{image_type}?quality=90",
            server.active_url()
        );
        if let Some(w) = max_width {
            url.push_str(&format!("&maxWidth={w}"));
        }
        if let Some(t) = tag {
            if !t.is_empty() {
                url.push_str(&format!("&tag={t}"));
            }
        }

        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("Image HTTP {}", resp.status()));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/webp")
            .to_string();

        let bytes = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        Ok((bytes, content_type))
    }
}

pub fn normalize_server_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/').trim_end_matches("/emby");
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn is_known_media_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mkv"
            | "mp4"
            | "m4v"
            | "mov"
            | "avi"
            | "ts"
            | "m2ts"
            | "webm"
            | "flv"
            | "wmv"
            | "mpg"
            | "mpeg"
            | "rmvb"
            | "iso"
    )
}

pub fn normalize_stream_container_ext(container: Option<&str>, path: Option<&str>) -> String {
    if let Some(p) = path.map(str::trim).filter(|s| !s.is_empty()) {
        let no_query = p.split(['?', '#']).next().unwrap_or(p);
        if let Some(leaf) = no_query.rsplit(['/', '\\']).next() {
            if let Some((_, raw_ext)) = leaf.rsplit_once('.') {
                let lower = raw_ext.trim().to_ascii_lowercase();
                if is_known_media_ext(&lower) {
                    return lower;
                }
            }
        }
    }

    if let Some(raw_cont) = container.map(str::trim).filter(|s| !s.is_empty()) {
        let tokens: Vec<String> = raw_cont
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();

        // FFprobe reports MP4 as "mov,mp4,m4a,3gp,3g2,mj2" and MKV as "matroska,webm"
        if tokens.iter().any(|t| t == "mp4") {
            return "mp4".to_string();
        }
        if tokens.iter().any(|t| t == "mkv" || t == "matroska") {
            return "mkv".to_string();
        }
        if tokens.iter().any(|t| t == "webm") {
            return "webm".to_string();
        }
        if tokens.iter().any(|t| t == "m2ts") {
            return "m2ts".to_string();
        }
        if tokens.iter().any(|t| t == "ts" || t == "mpegts") {
            return "ts".to_string();
        }
        for preferred in ["m4v", "avi", "flv", "wmv", "mov", "mpg", "mpeg", "rmvb", "iso"] {
            if tokens.iter().any(|t| t == preferred) {
                return preferred.to_string();
            }
        }
        if let Some(first) = tokens
            .first()
            .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric()))
        {
            return first.clone();
        }
    }

    "mkv".to_string()
}

fn is_private_or_local_host(host: &str) -> bool {
    let bare = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if bare.is_empty() || bare == "localhost" || bare.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    // Single-label internal Docker service hostname (e.g. `http://alist:5244/...`)
    !bare.contains('.')
}

/// Checks whether an HTTP(S) `.strm` (`Protocol == "Http"`) URL in `MediaSource.Path` can be
/// streamed directly by the client. Public `.strm` gateways (e.g. Jellyfin Tanhua / CDN signed
/// URLs) MUST be streamed directly because Jellyfin returns `HTTP 400 Bad Request` on
/// `/Videos/{id}/stream?static=true` for `Protocol == "Http"` sources; conversely, internal
/// Docker URLs (`http://127.0.0.1:5244`, `http://alist:5244`) on a public server must fall
/// through to `/Videos/{id}/stream` so the server's `emby2Alist` reverse proxy can rewrite them.
fn is_client_reachable_http_strm_path(raw_path: &str, server_base: &str) -> bool {
    let Ok(strm_url) = reqwest::Url::parse(raw_path) else {
        return false;
    };
    if !matches!(strm_url.scheme(), "http" | "https") {
        return false;
    }
    let Some(strm_host) = strm_url.host_str() else {
        return false;
    };

    let server_host = reqwest::Url::parse(server_base)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default();

    if !server_host.is_empty() && strm_host.eq_ignore_ascii_case(&server_host) {
        return true;
    }

    if is_private_or_local_host(strm_host) {
        // Only reachable if the Emby/Jellyfin server itself is on a private/local LAN
        return !server_host.is_empty() && is_private_or_local_host(&server_host);
    }

    true
}

fn extract_clean_display_file_name(
    source: &EmbyMediaSource,
    fallback_title: &str,
) -> Option<String> {
    if let Some(p) = source.path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if p.starts_with("http://") || p.starts_with("https://") {
            let no_query = p.split(['?', '#']).next().unwrap_or(p);
            if let Some(leaf) = no_query.rsplit('/').next().filter(|s| !s.is_empty()) {
                if let Some((_, ext)) = leaf.rsplit_once('.') {
                    if is_known_media_ext(&ext.to_ascii_lowercase()) {
                        return Some(leaf.to_string());
                    }
                }
            }
            return source
                .name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| Some(fallback_title.to_string()));
        }
        if let Some(leaf) = p.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()) {
            return Some(leaf.to_string());
        }
    }
    source
        .name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| Some(fallback_title.to_string()))
}

fn resolve_relative_server_media_url(base: &str, prefix: &str, rel_or_abs: &str, token: &str) -> String {
    let trimmed = rel_or_abs.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    let rel = trimmed.trim_start_matches('/');
    let sep = if trimmed.contains('?') { '&' } else { '?' };
    let lower = trimmed.to_ascii_lowercase();
    let with_key = if lower.contains("api_key=") || lower.contains("apikey=") {
        String::new()
    } else {
        format!("{sep}api_key={token}")
    };
    if rel.starts_with("emby/") || prefix.is_empty() {
        format!("{base}/{rel}{with_key}")
    } else {
        format!("{base}{prefix}/{rel}{with_key}")
    }
}

/// Returns `(resolved_stream_url, is_external_http_stream)`.
fn build_direct_stream_url(
    base: &str,
    prefix: &str,
    item_id: &str,
    source: &EmbyMediaSource,
    token: &str,
    play_session_id: &str,
) -> (String, bool) {
    // 1. Remote HTTP `.strm` / external signed URL (`Protocol == "Http"` or HTTP(S) `Path`):
    // Jellyfin rejects `/Videos/{id}/stream?static=true` with HTTP 400 on `Protocol == "Http"`
    // sources and expects clients (Infuse / Hills / Lumina) to stream `source.path` directly.
    if let Some(raw_path) = source.path.as_deref().map(str::trim) {
        if (raw_path.starts_with("http://") || raw_path.starts_with("https://"))
            && is_client_reachable_http_strm_path(raw_path, base)
        {
            return (raw_path.to_string(), true);
        }
    }

    // 2. Explicit `DirectStreamUrl` returned by Emby / Jellyfin `PlaybackInfo`
    if let Some(ds) = source
        .direct_stream_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let is_abs_external = (ds.starts_with("http://") || ds.starts_with("https://"))
            && !ds.starts_with(base);
        return (
            resolve_relative_server_media_url(base, prefix, ds, token),
            is_abs_external,
        );
    }

    // 3. Transcoding URL fallback ONLY when server explicitly disallowed both DirectPlay & DirectStream
    if !source.supports_direct_play && !source.supports_direct_stream {
        if let Some(tr) = source
            .transcoding_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return (
                resolve_relative_server_media_url(base, prefix, tr, token),
                false,
            );
        }
    }

    // 4. Standard Emby / Jellyfin static Direct-Play endpoint
    let container =
        normalize_stream_container_ext(source.container.as_deref(), source.path.as_deref());
    (
        format!(
            "{base}{prefix}/Videos/{item_id}/stream.{container}?static=true&MediaSourceId={}&PlaySessionId={play_session_id}&api_key={token}",
            source.id
        ),
        false,
    )
}

pub fn is_hls_playlist_url(url: &str) -> bool {
    let path_only = url.split(['?', '#']).next().unwrap_or(url);
    path_only.to_ascii_lowercase().ends_with(".m3u8")
}

fn build_apple_avplayer_remux_device_profile() -> serde_json::Value {
    serde_json::json!({
        "Name": "Lumina Apple AVPlayer Remux Profile",
        "MaxStreamingBitrate": 1_000_000_000i64,
        "MaxStaticBitrate": 1_000_000_000i64,
        "DirectPlayProfiles": [
            {
                "Container": "mp4,m4v,mov",
                "Type": "Video",
                "VideoCodec": "hevc,h264,av1",
                "AudioCodec": "aac,ac3,eac3,alac,mp3,flac"
            }
        ],
        "TranscodingProfiles": [
            {
                "Container": "mp4",
                "Type": "Video",
                "VideoCodec": "hevc,h264,av1",
                "AudioCodec": "aac,ac3,eac3",
                "Protocol": "hls",
                "Context": "Streaming",
                "MaxAudioChannels": "8",
                "MinSegments": 1,
                "BreakOnNonKeyFrames": false,
                "CopyTimestamps": true
            }
        ],
        "SubtitleProfiles": [
            { "Format": "vtt", "Method": "Hls" },
            { "Format": "srt", "Method": "External" },
            { "Format": "ass", "Method": "Encode" },
            { "Format": "pgssub", "Method": "Encode" }
        ]
    })
}

fn build_direct_play_device_profile() -> serde_json::Value {
    serde_json::json!({
        "Name": "Lumina DirectPlay Native Profile",
        "MaxStreamingBitrate": 1_000_000_000i64,
        "MaxStaticBitrate": 1_000_000_000i64,
        "DirectPlayProfiles": [
            {
                "Container": "mkv,mp4,m4v,mov,avi,ts,m2ts,webm,flv,wmv,mpg,mpeg,rmvb,iso",
                "Type": "Video",
                "VideoCodec": "hevc,h264,av1,vp9,vp8,mpeg4,mpeg2video,vc1",
                "AudioCodec": "aac,ac3,eac3,truehd,dts,dca,dtshd,flac,alac,mp3,opus,vorbis,pcm,pcm_s16le,pcm_s24le"
            },
            {
                "Container": "flac,mp3,aac,m4a,ogg,opus,wav",
                "Type": "Audio"
            }
        ],
        "SubtitleProfiles": [
            { "Format": "ass", "Method": "Embed" },
            { "Format": "ssa", "Method": "Embed" },
            { "Format": "srt", "Method": "Embed" },
            { "Format": "subrip", "Method": "Embed" },
            { "Format": "pgssub", "Method": "Embed" },
            { "Format": "PGSSUB", "Method": "Embed" },
            { "Format": "dvdsub", "Method": "Embed" },
            { "Format": "vtt", "Method": "Embed" },
            { "Format": "ass", "Method": "External" },
            { "Format": "ssa", "Method": "External" },
            { "Format": "srt", "Method": "External" },
            { "Format": "subrip", "Method": "External" },
            { "Format": "vtt", "Method": "External" },
            { "Format": "sup", "Method": "External" }
        ]
    })
}

fn extract_intro_credits_segments(
    chapters: &[EmbyChapterInfo],
    run_time_ticks: Option<i64>,
) -> IntroCreditsSegment {
    let mut intro_start_sec = None;
    let mut intro_end_sec = None;
    let mut credits_start_sec = None;

    for (idx, ch) in chapters.iter().enumerate() {
        let sec = (ch.start_position_ticks as f64) / 10_000_000.0;
        if let Some(mt) = ch.marker_type.as_deref() {
            match mt {
                "IntroStart" => intro_start_sec = Some(sec),
                "IntroEnd" => intro_end_sec = Some(sec),
                "CreditsStart" => credits_start_sec = Some(sec),
                _ => {}
            }
        }

        if let Some(name) = ch.name.as_deref() {
            let lower = name.trim().to_lowercase();
            if intro_start_sec.is_none()
                && (lower == "op"
                    || lower == "intro"
                    || lower == "opening"
                    || lower.contains("片头")
                    || lower.starts_with("opening "))
            {
                intro_start_sec = Some(sec);
                if let Some(next_ch) = chapters.get(idx + 1) {
                    let next_sec = (next_ch.start_position_ticks as f64) / 10_000_000.0;
                    if next_sec > sec && (next_sec - sec) <= 180.0 {
                        intro_end_sec = Some(next_sec);
                    }
                }
            }
            if credits_start_sec.is_none()
                && (lower == "ed"
                    || lower == "ending"
                    || lower == "credits"
                    || lower.contains("片尾"))
            {
                if let Some(total_ticks) = run_time_ticks {
                    let total_sec = (total_ticks as f64) / 10_000_000.0;
                    if sec > total_sec * 0.65 {
                        credits_start_sec = Some(sec);
                    }
                } else {
                    credits_start_sec = Some(sec);
                }
            }
        }
    }

    IntroCreditsSegment {
        intro_start_sec,
        intro_end_sec,
        credits_start_sec,
    }
}

fn parse_jellyfin_media_segments_json(val: &serde_json::Value) -> Option<IntroCreditsSegment> {
    let items = val.get("Items").and_then(|v| v.as_array())?;
    let mut intro_start_sec = None;
    let mut intro_end_sec = None;
    let mut credits_start_sec = None;

    for seg in items {
        let seg_type = seg
            .get("Type")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let start_ticks = seg.get("StartTicks").and_then(|v| v.as_i64());
        let end_ticks = seg.get("EndTicks").and_then(|v| v.as_i64());
        match seg_type {
            "Intro" | "Recap" => {
                if let (Some(s), Some(e)) = (start_ticks, end_ticks) {
                    if e > s && intro_end_sec.is_none() {
                        intro_start_sec = Some(s as f64 / 10_000_000.0);
                        intro_end_sec = Some(e as f64 / 10_000_000.0);
                    }
                }
            }
            "Outro" | "Preview" => {
                if let Some(s) = start_ticks {
                    if s > 0 && credits_start_sec.is_none() {
                        credits_start_sec = Some(s as f64 / 10_000_000.0);
                    }
                }
            }
            _ => {}
        }
    }

    if intro_end_sec.is_some() || credits_start_sec.is_some() {
        Some(IntroCreditsSegment {
            intro_start_sec,
            intro_end_sec,
            credits_start_sec,
        })
    } else {
        None
    }
}

fn merge_intro_credits_segments(
    target: &mut IntroCreditsSegment,
    fallback: &IntroCreditsSegment,
) {
    if target.intro_end_sec.is_none() && fallback.intro_end_sec.is_some() {
        target.intro_start_sec = fallback.intro_start_sec;
        target.intro_end_sec = fallback.intro_end_sec;
    }
    if target.credits_start_sec.is_none() && fallback.credits_start_sec.is_some() {
        target.credits_start_sec = fallback.credits_start_sec;
    }
}

/// Extracts source video frame rate (e.g. `23.976`, `24.0`, `59.94`) and dynamic range
/// (`"dovi" | "hdr10" | "hlg" | "sdr"`) for tvOS / Android TV Auto Frame Rate & HDR matching.
pub fn extract_video_stream_display_meta(sources: &[EmbyMediaSource]) -> (Option<f64>, String) {
    let mut fps: Option<f64> = None;
    let mut dynamic_range = "sdr".to_string();

    for src in sources {
        for st in &src.media_streams {
            if !st.stream_type.eq_ignore_ascii_case("Video") {
                continue;
            }
            if fps.is_none() {
                fps = st
                    .real_frame_rate
                    .filter(|&f| f > 1.0 && f < 240.0)
                    .or_else(|| st.average_frame_rate.filter(|&f| f > 1.0 && f < 240.0));
            }
            let vr = st
                .video_range
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let dt = st
                .display_title
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let ct = st
                .color_transfer
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let has_dovi = st
                .video_do_vi_title
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
                || vr.contains("dovi")
                || vr.contains("dolby")
                || dt.contains("dolby vision")
                || dt.contains("dovi");

            if has_dovi {
                dynamic_range = "dovi".to_string();
                return (fps, dynamic_range);
            } else if vr.contains("hlg") || ct.contains("arib-std-b67") || dt.contains("hlg") {
                dynamic_range = "hlg".to_string();
            } else if vr.contains("hdr") || ct.contains("smpte2084") || dt.contains("hdr") {
                dynamic_range = "hdr10".to_string();
            }
        }
    }

    (fps, dynamic_range)
}

fn matches_client_media_filter(
    item: &EmbyMediaItem,
    resolution: Option<&str>,
    video_range: Option<&str>,
) -> bool {
    if let Some(res_raw) = resolution.map(str::trim).filter(|s| !s.is_empty()) {
        let res = res_raw.to_ascii_lowercase();
        let max_w = item
            .media_sources
            .iter()
            .flat_map(|s| s.media_streams.iter())
            .filter(|st| st.stream_type.eq_ignore_ascii_case("Video"))
            .filter_map(|st| st.width)
            .max();
        let max_h = item
            .media_sources
            .iter()
            .flat_map(|s| s.media_streams.iter())
            .filter(|st| st.stream_type.eq_ignore_ascii_case("Video"))
            .filter_map(|st| st.height)
            .max();

        // Only reject when stream dimensions are present and outside the requested tier
        if let Some(w) = max_w {
            let h = max_h.unwrap_or(0);
            let ok = match res.as_str() {
                "4k" | "2160p" => w >= 3600 || h >= 2000,
                "1080p" => (1800..3600).contains(&w) || (950..2000).contains(&h),
                "720p" | "sd" => w < 1800 && h < 950,
                _ => true,
            };
            if !ok {
                return false;
            }
        }
    }

    if let Some(vr_raw) = video_range.map(str::trim).filter(|s| !s.is_empty()) {
        let vr_want = vr_raw.to_ascii_lowercase();
        let (_, detected) = extract_video_stream_display_meta(&item.media_sources);
        let ok = match vr_want.as_str() {
            "dovi" | "dv" => detected == "dovi",
            "hdr" => matches!(detected.as_str(), "dovi" | "hdr10" | "hlg"),
            "sdr" => detected == "sdr",
            _ => true,
        };
        if !ok {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jellyfin_http_strm_direct_play_and_ffprobe_containers() {
        let jf_strm = EmbyMediaSource {
            id: "c925bfb75eb03391efc00acb2f837b86".to_string(),
            name: Some("Episode 01".to_string()),
            protocol: Some("Http".to_string()),
            container: Some("mov,mp4,m4a,3gp,3g2,mj2".to_string()),
            path: Some(
                "https://tanhuatv.site/Tanhua/Play/amVsbHlmaW4vMTIz?t=signed_token_123".to_string(),
            ),
            supports_direct_play: true,
            supports_direct_stream: true,
            ..Default::default()
        };

        let (url, is_ext) = build_direct_stream_url(
            "https://tanhuatv.site",
            "",
            "c925bfb75eb03391efc00acb2f837b86",
            &jf_strm,
            "jf_secret",
            "ps_1",
        );
        assert!(is_ext);
        assert_eq!(
            url,
            "https://tanhuatv.site/Tanhua/Play/amVsbHlmaW4vMTIz?t=signed_token_123"
        );
        assert_eq!(
            normalize_stream_container_ext(jf_strm.container.as_deref(), jf_strm.path.as_deref()),
            "mp4"
        );
        assert_eq!(
            extract_clean_display_file_name(&jf_strm, "Fallback Title").as_deref(),
            Some("Episode 01")
        );

        // Internal Docker Alist URL on a public Emby server MUST NOT be returned directly
        let docker_internal_strm = EmbyMediaSource {
            id: "ms_docker".to_string(),
            protocol: Some("Http".to_string()),
            container: Some("matroska,webm".to_string()),
            path: Some("http://172.17.0.1:5244/d/Movies/Dune.mkv".to_string()),
            supports_direct_play: true,
            ..Default::default()
        };
        let (docker_url, docker_ext) = build_direct_stream_url(
            "https://emby.example.com",
            "/emby",
            "item_99",
            &docker_internal_strm,
            "tok_99",
            "ps_99",
        );
        assert!(!docker_ext);
        assert_eq!(
            docker_url,
            "https://emby.example.com/emby/Videos/item_99/stream.mkv?static=true&MediaSourceId=ms_docker&PlaySessionId=ps_99&api_key=tok_99"
        );

        // Home LAN NAS `.strm` pointing to LAN Alist MUST still be allowed directly
        let lan_strm = EmbyMediaSource {
            id: "ms_lan".to_string(),
            protocol: Some("Http".to_string()),
            container: Some("matroska,webm".to_string()),
            path: Some("http://192.168.1.50:5244/d/Movies/Dune.mkv".to_string()),
            supports_direct_play: true,
            ..Default::default()
        };
        let (lan_url, lan_ext) = build_direct_stream_url(
            "http://192.168.1.50:8096",
            "",
            "item_lan",
            &lan_strm,
            "tok_lan",
            "ps_lan",
        );
        assert!(lan_ext);
        assert_eq!(lan_url, "http://192.168.1.50:5244/d/Movies/Dune.mkv");
    }

    #[test]
    fn test_jellyfin_media_segments_parsing_and_merge() {
        let payload = serde_json::json!({
            "Items": [
                { "Id": "1", "Type": "Intro", "StartTicks": 120_000_000i64, "EndTicks": 1_020_000_000i64 },
                { "Id": "2", "Type": "Outro", "StartTicks": 13_200_000_000i64, "EndTicks": 14_100_000_000i64 }
            ]
        });
        let parsed = parse_jellyfin_media_segments_json(&payload).expect("should parse segments");
        assert_eq!(parsed.intro_start_sec, Some(12.0));
        assert_eq!(parsed.intro_end_sec, Some(102.0));
        assert_eq!(parsed.credits_start_sec, Some(1320.0));

        let mut target = IntroCreditsSegment {
            intro_start_sec: Some(5.0),
            intro_end_sec: Some(90.0),
            credits_start_sec: None,
        };
        merge_intro_credits_segments(&mut target, &parsed);
        assert_eq!(target.intro_end_sec, Some(90.0));
        assert_eq!(target.credits_start_sec, Some(1320.0));
    }

    #[test]
    fn test_video_stream_display_meta_and_multidimensional_filter() {
        let dovi_4k_item = EmbyMediaItem {
            id: "1".to_string(),
            name: "Dune Part Two".to_string(),
            item_type: "Movie".to_string(),
            media_sources: vec![EmbyMediaSource {
                id: "ms1".to_string(),
                media_streams: vec![EmbyMediaStream {
                    index: 0,
                    stream_type: "Video".to_string(),
                    width: Some(3840),
                    height: Some(2160),
                    real_frame_rate: Some(23.976),
                    video_range: Some("HDR".to_string()),
                    video_do_vi_title: Some("DV Profile 8.1".to_string()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };

        let (fps, dr) = extract_video_stream_display_meta(&dovi_4k_item.media_sources);
        assert_eq!(fps, Some(23.976));
        assert_eq!(dr, "dovi");
        assert!(matches_client_media_filter(
            &dovi_4k_item,
            Some("4k"),
            Some("dovi")
        ));
        assert!(matches_client_media_filter(
            &dovi_4k_item,
            Some("4k"),
            Some("hdr")
        ));
        assert!(!matches_client_media_filter(
            &dovi_4k_item,
            Some("1080p"),
            None
        ));
        assert!(!matches_client_media_filter(
            &dovi_4k_item,
            None,
            Some("sdr")
        ));
    }
}
