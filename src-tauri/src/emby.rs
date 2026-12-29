use crate::proxy::ProxyManager;
use crate::storage::{ClientIdentityConfig, EmbyServerProfile, ServerRoute};
use reqwest::header::{HeaderMap, HeaderValue, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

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
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyMediaSource {
    pub id: String,
    pub name: Option<String>,
    pub path: Option<String>,
    pub container: Option<String>,
    pub size: Option<u64>,
    pub bitrate: Option<i64>,
    pub run_time_ticks: Option<i64>,
    pub direct_stream_url: Option<String>,
    #[serde(default)]
    pub supports_direct_play: bool,
    #[serde(default)]
    pub supports_direct_stream: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct EmbyItemsEnvelope {
    #[serde(default)]
    pub items: Vec<EmbyMediaItem>,
    #[serde(default)]
    pub total_record_count: usize,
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
    pub start_position_sec: f64,
    pub duration_sec: f64,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    pub media_sources: Vec<EmbyMediaSource>,
    pub external_subtitles: Vec<EmbyMediaStream>,
    pub chapters: Vec<EmbyChapterInfo>,
    pub segments: IntroCreditsSegment,
}

#[derive(Debug, Clone, Deserialize)]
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
    pub start_index: usize,
    pub limit: usize,
}

pub struct EmbyClient {
    proxy: Arc<ProxyManager>,
}

const ITEM_DETAIL_FIELDS: &str = "Overview,Taglines,Genres,MediaSources,MediaStreams,Chapters,People,CommunityRating,CriticRating,OfficialRating,ProductionYear,OriginalTitle,ParentId";
const CARD_FIELDS: &str = "Overview,Genres,CommunityRating,OfficialRating,ProductionYear,MediaSources,PrimaryImageAspectRatio";

impl EmbyClient {
    pub fn new(proxy: Arc<ProxyManager>) -> Self {
        Self { proxy }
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

    fn build_headers(
        device_id: &str,
        identity: &ClientIdentityConfig,
        token: Option<&str>,
    ) -> HeaderMap {
        let (client, device, version, ua) = identity.resolve();
        let mut auth = format!(
            "MediaBrowser Client=\"{client}\", Device=\"{device}\", DeviceId=\"{device_id}\", Version=\"{version}\""
        );
        if let Some(tok) = token {
            auth.push_str(&format!(", Token=\"{tok}\""));
        }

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

    pub async fn get_views(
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

    pub async fn get_home_dashboard(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
    ) -> Result<HomeDashboardData, String> {
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();
        let uid = &server.user_id;

        let views_fut = self.get_views(server, device_id);

        let resume_url = format!(
            "{base}{prefix}/Users/{uid}/Items/Resume?Limit=16&Recursive=true&Fields={CARD_FIELDS}&MediaTypes=Video&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
        );
        let hero_url = format!(
            "{base}{prefix}/Users/{uid}/Items?IncludeItemTypes=Movie,Series&Recursive=true&SortBy=DateCreated,CommunityRating&SortOrder=Descending&Limit=8&Fields={CARD_FIELDS}&ImageTypes=Backdrop&EnableImageTypes=Primary,Backdrop,Logo"
        );
        let nextup_url = format!(
            "{base}{prefix}/Shows/NextUp?UserId={uid}&Limit=16&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
        );

        let h1 = headers.clone();
        let h2 = headers.clone();
        let h3 = headers.clone();

        let (views_res, resume_resp, hero_resp, nextup_resp) = tokio::join!(
            views_fut,
            self.http().get(&resume_url).headers(h1).send(),
            self.http().get(&hero_url).headers(h2).send(),
            self.http().get(&nextup_url).headers(h3).send(),
        );

        let libraries = views_res?;
        let mut sections = Vec::new();

        if let Ok(r) = resume_resp {
            if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                if !env.items.is_empty() {
                    sections.push(HomeSectionRow {
                        id: "resume".to_string(),
                        title: "继续观看".to_string(),
                        library_id: None,
                        card_shape: "backdrop".to_string(),
                        items: env.items,
                    });
                }
            }
        }

        if let Ok(r) = nextup_resp {
            if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                if !env.items.is_empty() {
                    sections.push(HomeSectionRow {
                        id: "nextup".to_string(),
                        title: "接下来播放".to_string(),
                        library_id: None,
                        card_shape: "backdrop".to_string(),
                        items: env.items,
                    });
                }
            }
        }

        let mut hero_items = Vec::new();
        if let Ok(r) = hero_resp {
            if let Ok(env) = r.json::<EmbyItemsEnvelope>().await {
                hero_items = env
                    .items
                    .into_iter()
                    .filter(|i| !i.backdrop_image_tags.is_empty() || i.image_tags.contains_key("Primary"))
                    .take(6)
                    .collect();
            }
        }

        // Concurrently load "Latest" for up to 8 primary libraries
        let mut latest_tasks = Vec::new();
        for lib in libraries.iter().take(8) {
            let http = self.http().clone();
            let hdrs = headers.clone();
            let lib_id = lib.id.clone();
            let lib_name = lib.name.clone();
            let url = format!(
                "{base}{prefix}/Users/{uid}/Items/Latest?ParentId={lib_id}&Limit=18&Fields={CARD_FIELDS}&EnableImageTypes=Primary,Backdrop,Logo"
            );
            latest_tasks.push(tokio::spawn(async move {
                if let Ok(resp) = http.get(&url).headers(hdrs).send().await {
                    if let Ok(items) = resp.json::<Vec<EmbyMediaItem>>().await {
                        if !items.is_empty() {
                            return Some(HomeSectionRow {
                                id: format!("latest_{lib_id}"),
                                title: format!("最新添加 · {lib_name}"),
                                library_id: Some(lib_id),
                                card_shape: "poster".to_string(),
                                items,
                            });
                        }
                    }
                }
                None
            }));
        }

        for task in latest_tasks {
            if let Ok(Some(row)) = task.await {
                if hero_items.is_empty() {
                    hero_items = row.items.iter().take(5).cloned().collect();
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
        let token = server.access_token()?;
        let headers = Self::build_headers(device_id, &server.identity, Some(&token));
        let prefix = server.api_prefix();
        let url = format!(
            "{}{prefix}/Users/{}/Items",
            server.active_url(),
            server.user_id
        );

        let mut query: Vec<(&str, String)> = vec![
            ("Recursive", "true".to_string()),
            ("Fields", CARD_FIELDS.to_string()),
            ("EnableImageTypes", "Primary,Backdrop,Logo,Thumb".to_string()),
            ("StartIndex", params.start_index.to_string()),
            ("Limit", params.limit.clamp(1, 200).to_string()),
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

        let resp = self
            .http()
            .get(&url)
            .headers(headers)
            .query(&query)
            .send()
            .await
            .map_err(|e| format!("查询媒体列表失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("查询媒体列表返回 HTTP {}", resp.status()));
        }

        resp.json::<EmbyItemsEnvelope>()
            .await
            .map_err(|e| format!("解析媒体列表失败: {e}"))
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

        let segments = extract_intro_credits_segments(&item.chapters, item.run_time_ticks);

        let playback_info_url = format!(
            "{base}{prefix}/Items/{item_id}/PlaybackInfo?UserId={}",
            server.user_id
        );

        let mut payload = serde_json::json!({
            "UserId": server.user_id,
            "AutoOpenLiveStream": false,
            "EnableDirectPlay": true,
            "EnableDirectStream": true,
            "EnableTranscoding": false,
            "AllowVideoStreamCopy": true,
            "AllowAudioStreamCopy": true,
            "MaxStreamingBitrate": 1_000_000_000i64,
            "DeviceProfile": build_direct_play_device_profile()
        });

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

        let direct_stream_url =
            build_direct_stream_url(&base, prefix, item_id, selected, &token, &play_session_id);

        let external_subtitles = selected
            .media_streams
            .iter()
            .filter(|s| s.stream_type == "Subtitle" && s.is_external)
            .cloned()
            .collect();

        let file_name = selected
            .path
            .as_deref()
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .map(|s| s.to_string())
            .or_else(|| selected.name.clone());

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
            user_agent: ua,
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
        let url = format!("{}{prefix}/Sessions/Playing/Stopped", server.active_url());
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
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Report stopped HTTP {}", resp.status()));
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

fn build_direct_stream_url(
    base: &str,
    prefix: &str,
    item_id: &str,
    source: &EmbyMediaSource,
    token: &str,
    play_session_id: &str,
) -> String {
    if let Some(ds) = &source.direct_stream_url {
        if ds.starts_with("http://") || ds.starts_with("https://") {
            return ds.clone();
        }
        let rel = ds.trim_start_matches('/');
        let sep = if ds.contains('?') { '&' } else { '?' };
        let with_key = if ds.contains("api_key=") {
            String::new()
        } else {
            format!("{sep}api_key={token}")
        };
        return if rel.starts_with("emby/") || prefix.is_empty() {
            format!("{base}/{rel}{with_key}")
        } else {
            format!("{base}{prefix}/{rel}{with_key}")
        };
    }

    let container = source
        .container
        .as_deref()
        .unwrap_or("mkv")
        .split(',')
        .next()
        .unwrap_or("mkv")
        .trim();
    format!(
        "{base}{prefix}/Videos/{item_id}/stream.{container}?static=true&MediaSourceId={}&PlaySessionId={play_session_id}&api_key={token}",
        source.id
    )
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
