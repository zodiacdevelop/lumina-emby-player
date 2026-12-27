pub mod compositor;
pub mod danmaku;
pub mod dialogs;
pub mod downloads;
pub mod emby;
pub mod iptv;
pub mod mpv;
pub mod proxy;
pub mod sources;
pub mod storage;
pub mod subtitle;
pub mod thumbnailer;
pub mod trickplay;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use compositor::{MonitorHdrInfo, WindowCompositor};
use danmaku::{DanmakuEpisodeCandidate, DanmakuLoadResult, DanmakuService};
use dialogs::{is_supported_video_path, pick_folder_dialog, pick_open_file_dialog};
use downloads::{DownloadManager, DownloadTask};
use emby::{
    normalize_server_url, EmbyClient, EmbyChapterInfo, EmbyItemsEnvelope, EmbyMediaItem,
    EmbyMediaSource, EmbyMediaStream, HomeDashboardData, IntroCreditsSegment, LibraryQueryParams,
    ResolvedPlaybackSession, RoutePingResult,
};
use iptv::{IptvManager, LiveTvStatePayload};
use md5::{Digest, Md5};
use mpv::{MpvEngine, MpvTelemetryState};
use parking_lot::Mutex;
use proxy::{ProxyManager, ProxyStatusInfo};
use serde::{Deserialize, Serialize};
use sources::{
    find_local_sibling_subtitles, ExternalSourceManager, ExternalSourcesPayload,
    ScrapedEpisodeItem, ScrapedMediaGroup,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use storage::{
    dpapi_encrypt, ClientIdentityConfig, EmbyServerProfile, LocalPlaybackRecord, PlayerSettings,
    PublicServerProfile, SeriesSkipRule, ServerRoute, StorageManager,
};
use subtitle::{OnlineSubtitleCandidate, SubtitleService};
use tauri::{http, AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;
use trickplay::{TrickplayMeta, TrickplayService};
use uuid::Uuid;

#[derive(Debug, Clone)]
enum ActiveSessionTracker {
    Server {
        server_id: String,
        item_id: String,
        media_source_id: String,
        play_session_id: String,
    },
    LocalFile {
        file_path: String,
    },
    ExternalSource {
        group_id: String,
        episode_id: String,
    },
    LiveTv,
}

pub struct AppState {
    pub storage: Arc<StorageManager>,
    pub proxy: Arc<ProxyManager>,
    pub emby: Arc<EmbyClient>,
    pub danmaku: Arc<DanmakuService>,
    pub subtitle: Arc<SubtitleService>,
    pub trickplay: Arc<TrickplayService>,
    pub downloads: Arc<DownloadManager>,
    pub iptv: Arc<IptvManager>,
    pub sources: Arc<ExternalSourceManager>,
    pub compositor: Arc<WindowCompositor>,
    pub mpv: Arc<MpvEngine>,
    pub main_hwnd: isize,
    pub image_semaphore: Arc<Semaphore>,
    active_session: Arc<Mutex<Option<ActiveSessionTracker>>>,
    startup_video_consumed: Arc<Mutex<bool>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPayload {
    pub servers: Vec<PublicServerProfile>,
    pub active_server_id: Option<String>,
    pub settings: PlayerSettings,
    pub proxy_status: ProxyStatusInfo,
    pub series_skip_rules: HashMap<String, SeriesSkipRule>,
    pub local_history: Vec<LocalPlaybackRecord>,
    pub downloads: Vec<DownloadTask>,
    pub pending_sync_count: usize,
    pub startup_video_path: Option<String>,
    pub mpv_available: bool,
    pub mpv_dll_path: Option<String>,
    pub monitor_hdr: MonitorHdrInfo,
    pub cache_size_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraRouteInput {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginServerPayload {
    pub name: String,
    pub primary_url: String,
    /// "auto" | "emby" | "jellyfin"
    pub server_type: Option<String>,
    #[serde(default)]
    pub extra_routes: Vec<ExtraRouteInput>,
    pub username: String,
    pub password: String,
    pub identity: ClientIdentityConfig,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonsAndEpisodesPayload {
    pub seasons: Vec<EmbyMediaItem>,
    pub episodes: Vec<EmbyMediaItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlaybackLaunchResult {
    pub file_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub start_position_sec: f64,
    pub local_history: Vec<LocalPlaybackRecord>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPlaybackLaunchResult {
    pub group: ScrapedMediaGroup,
    pub episode: ScrapedEpisodeItem,
    pub stream_url_or_path: String,
    pub start_position_sec: f64,
}

async fn flush_previous_session_on_switch(state: &AppState) {
    let prev_opt = state.active_session.lock().take();
    let Some(prev) = prev_opt else {
        return;
    };
    let (last_pos, last_dur) = {
        let st = state.mpv.state.lock();
        (st.time_pos, st.duration)
    };

    match prev {
        ActiveSessionTracker::Server {
            server_id,
            item_id,
            media_source_id,
            play_session_id,
        } => {
            if let Some(prev_srv) = state.storage.get_server(&server_id) {
                let device_id = state.storage.device_id();
                let res = state
                    .emby
                    .report_stopped(
                        &prev_srv,
                        &device_id,
                        &item_id,
                        &media_source_id,
                        &play_session_id,
                        last_pos,
                    )
                    .await;
                state.downloads.record_local_and_queue_sync(
                    &server_id,
                    &item_id,
                    &media_source_id,
                    last_pos,
                    res.is_err(),
                );
            }
        }
        ActiveSessionTracker::LocalFile { file_path } => {
            state
                .storage
                .upsert_local_history(&file_path, last_pos, last_dur);
        }
        ActiveSessionTracker::ExternalSource {
            group_id,
            episode_id,
        } => {
            state
                .sources
                .update_watch_progress(&group_id, &episode_id, last_pos, last_dur);
        }
        ActiveSessionTracker::LiveTv => {}
    }
}

#[tauri::command]
fn get_bootstrap_state(state: State<'_, AppState>) -> BootstrapPayload {
    let cfg = state.storage.config.read();
    let servers = cfg.servers.iter().map(PublicServerProfile::from).collect();
    let mpv_st = state.mpv.state.lock();

    let mut startup_video_path = None;
    {
        let mut consumed = state.startup_video_consumed.lock();
        if !*consumed {
            *consumed = true;
            startup_video_path = std::env::args()
                .skip(1)
                .find(|arg| !arg.starts_with('-') && is_supported_video_path(arg) && Path::new(arg).exists());
        }
    }

    BootstrapPayload {
        servers,
        active_server_id: cfg.active_server_id.clone(),
        settings: cfg.settings.clone(),
        proxy_status: state.proxy.current_status(),
        series_skip_rules: cfg.series_skip_rules.clone(),
        local_history: cfg.local_history.clone(),
        downloads: state.downloads.list_tasks(),
        pending_sync_count: state.downloads.pending_sync_count(),
        startup_video_path,
        mpv_available: mpv_st.available,
        mpv_dll_path: mpv_st.dll_path.clone(),
        monitor_hdr: state.compositor.probe_hdr_status(),
        cache_size_bytes: state.storage.cache_size_bytes() + state.trickplay.cache_size_bytes(),
    }
}

#[tauri::command]
fn get_proxy_status(state: State<'_, AppState>) -> ProxyStatusInfo {
    state.proxy.current_status()
}

#[tauri::command]
fn get_player_fullscreen(state: State<'_, AppState>) -> bool {
    state.compositor.is_borderless_fullscreen()
}

#[tauri::command]
fn set_player_fullscreen(app: AppHandle, state: State<'_, AppState>, fullscreen: bool) -> bool {
    let next = state.compositor.set_borderless_fullscreen(fullscreen);
    let _ = app.emit("fullscreen-changed", next);
    next
}

#[tauri::command]
fn toggle_player_fullscreen(app: AppHandle, state: State<'_, AppState>) -> bool {
    let curr = state.compositor.is_borderless_fullscreen();
    let next = state.compositor.set_borderless_fullscreen(!curr);
    let _ = app.emit("fullscreen-changed", next);
    next
}

#[tauri::command]
fn get_mpv_telemetry(state: State<'_, AppState>) -> MpvTelemetryState {
    state.mpv.state.lock().clone()
}

#[tauri::command]
fn update_player_settings(
    state: State<'_, AppState>,
    settings: PlayerSettings,
) -> Result<PlayerSettings, String> {
    {
        let mut cfg = state.storage.config.write();
        cfg.settings = settings.clone();
    }
    state.storage.save();
    state
        .proxy
        .update_config(settings.proxy_mode.clone(), settings.custom_proxy_url.clone());
    state.mpv.apply_hdr_and_audio_settings(&settings);
    Ok(settings)
}

#[tauri::command]
fn save_series_skip_rule(
    state: State<'_, AppState>,
    server_id: String,
    series_id: String,
    intro_skip_sec: u32,
    outro_skip_sec: u32,
) -> HashMap<String, SeriesSkipRule> {
    let key = format!("{server_id}:{series_id}");
    let out = {
        let mut cfg = state.storage.config.write();
        if intro_skip_sec == 0 && outro_skip_sec == 0 {
            cfg.series_skip_rules.remove(&key);
        } else {
            cfg.series_skip_rules.insert(
                key,
                SeriesSkipRule {
                    intro_skip_sec,
                    outro_skip_sec,
                },
            );
        }
        cfg.series_skip_rules.clone()
    };
    state.storage.save();
    out
}

#[tauri::command]
fn clear_local_cache(state: State<'_, AppState>) -> Result<u64, String> {
    state.storage.clear_image_cache()?;
    state.trickplay.clear_cache();
    Ok(state.storage.cache_size_bytes() + state.trickplay.cache_size_bytes())
}

#[tauri::command]
async fn login_emby_server(
    state: State<'_, AppState>,
    payload: LoginServerPayload,
) -> Result<PublicServerProfile, String> {
    let device_id = state.storage.device_id();
    let clean_primary = normalize_server_url(&payload.primary_url);

    let auth = state
        .emby
        .authenticate_by_name(
            &clean_primary,
            &payload.username,
            &payload.password,
            &device_id,
            &payload.identity,
            payload.server_type.as_deref(),
        )
        .await?;

    let encrypted_token = dpapi_encrypt(&auth.access_token)?;
    let primary_route_id = Uuid::new_v4().to_string();

    let mut routes = vec![ServerRoute {
        id: primary_route_id.clone(),
        label: "主线路".to_string(),
        url: clean_primary,
        last_ping_ms: None,
    }];

    for extra in payload.extra_routes {
        if !extra.url.trim().is_empty() {
            routes.push(ServerRoute {
                id: Uuid::new_v4().to_string(),
                label: if extra.label.trim().is_empty() {
                    format!("备用线路 {}", routes.len())
                } else {
                    extra.label.trim().to_string()
                },
                url: normalize_server_url(&extra.url),
                last_ping_ms: None,
            });
        }
    }

    let fallback_name = if auth.detected_server_type == "jellyfin" {
        "Jellyfin 媒体服"
    } else {
        "Emby 媒体服"
    };

    let display_name = if !payload.name.trim().is_empty() {
        payload.name.trim().to_string()
    } else {
        auth.server_name
            .clone()
            .unwrap_or_else(|| fallback_name.to_string())
    };

    let server_profile = EmbyServerProfile {
        id: Uuid::new_v4().to_string(),
        name: display_name,
        server_system_name: auth.server_name,
        server_type: auth.detected_server_type,
        routes,
        active_route_id: primary_route_id,
        username: auth.username,
        user_id: auth.user_id,
        encrypted_token,
        identity: payload.identity,
    };

    let pub_profile = PublicServerProfile::from(&server_profile);
    {
        let mut cfg = state.storage.config.write();
        cfg.active_server_id = Some(server_profile.id.clone());
        cfg.servers.push(server_profile);
    }
    state.storage.save();
    Ok(pub_profile)
}

#[tauri::command]
fn switch_active_server(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<PublicServerProfile, String> {
    let mut cfg = state.storage.config.write();
    let found = cfg
        .servers
        .iter()
        .find(|s| s.id == server_id)
        .cloned()
        .ok_or_else(|| "未找到目标服务器".to_string())?;
    cfg.active_server_id = Some(server_id);
    drop(cfg);
    state.storage.save();
    Ok(PublicServerProfile::from(&found))
}

#[tauri::command]
fn remove_server(state: State<'_, AppState>, server_id: String) -> Option<String> {
    let next_active = {
        let mut cfg = state.storage.config.write();
        cfg.servers.retain(|s| s.id != server_id);
        if cfg.active_server_id.as_deref() == Some(server_id.as_str()) {
            cfg.active_server_id = cfg.servers.first().map(|s| s.id.clone());
        }
        cfg.active_server_id.clone()
    };
    state.storage.save();
    next_active
}

#[tauri::command]
async fn ping_server_routes(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<RoutePingResult>, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到服务器配置".to_string())?;
    let device_id = state.storage.device_id();
    let results = state
        .emby
        .ping_routes(
            &server.routes,
            &server.server_type,
            &device_id,
            &server.identity,
        )
        .await;

    {
        let mut cfg = state.storage.config.write();
        if let Some(srv) = cfg.servers.iter_mut().find(|s| s.id == server_id) {
            for r in &mut srv.routes {
                if let Some(hit) = results.iter().find(|p| p.route_id == r.id) {
                    r.last_ping_ms = hit.latency_ms;
                }
            }
        }
    }
    state.storage.save();
    Ok(results)
}

#[tauri::command]
fn switch_server_route(
    state: State<'_, AppState>,
    server_id: String,
    route_id: String,
) -> Result<PublicServerProfile, String> {
    let updated = {
        let mut cfg = state.storage.config.write();
        let srv = cfg
            .servers
            .iter_mut()
            .find(|s| s.id == server_id)
            .ok_or_else(|| "未找到服务器配置".to_string())?;
        if !srv.routes.iter().any(|r| r.id == route_id) {
            return Err("目标线路不存在".to_string());
        }
        srv.active_route_id = route_id;
        PublicServerProfile::from(&*srv)
    };
    state.storage.save();
    Ok(updated)
}

#[tauri::command]
fn add_server_route(
    state: State<'_, AppState>,
    server_id: String,
    label: String,
    url: String,
) -> Result<PublicServerProfile, String> {
    if url.trim().is_empty() {
        return Err("线路地址不能为空".to_string());
    }
    let updated = {
        let mut cfg = state.storage.config.write();
        let srv = cfg
            .servers
            .iter_mut()
            .find(|s| s.id == server_id)
            .ok_or_else(|| "未找到服务器配置".to_string())?;
        srv.routes.push(ServerRoute {
            id: Uuid::new_v4().to_string(),
            label: if label.trim().is_empty() {
                format!("线路 {}", srv.routes.len() + 1)
            } else {
                label.trim().to_string()
            },
            url: normalize_server_url(&url),
            last_ping_ms: None,
        });
        PublicServerProfile::from(&*srv)
    };
    state.storage.save();
    Ok(updated)
}

#[tauri::command]
fn update_server_identity(
    state: State<'_, AppState>,
    server_id: String,
    identity: ClientIdentityConfig,
) -> Result<PublicServerProfile, String> {
    let updated = {
        let mut cfg = state.storage.config.write();
        let srv = cfg
            .servers
            .iter_mut()
            .find(|s| s.id == server_id)
            .ok_or_else(|| "未找到服务器配置".to_string())?;
        srv.identity = identity;
        PublicServerProfile::from(&*srv)
    };
    state.storage.save();
    Ok(updated)
}

#[tauri::command]
async fn fetch_home_dashboard(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<HomeDashboardData, String> {
    let dl_cl = state.downloads.clone();
    tokio::spawn(async move {
        let _ = dl_cl.flush_pending_syncs().await;
    });

    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "请先选择或添加媒体服务器".to_string())?;
    let device_id = state.storage.device_id();
    state.emby.get_home_dashboard(&server, &device_id).await
}

#[tauri::command]
async fn fetch_library_items(
    state: State<'_, AppState>,
    server_id: String,
    params: LibraryQueryParams,
) -> Result<EmbyItemsEnvelope, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state.emby.query_items(&server, &device_id, &params).await
}

#[tauri::command]
async fn fetch_item_detail(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
) -> Result<EmbyMediaItem, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state.emby.get_item_detail(&server, &device_id, &item_id).await
}

#[tauri::command]
async fn fetch_series_seasons_episodes(
    state: State<'_, AppState>,
    server_id: String,
    series_id: String,
    season_id: Option<String>,
) -> Result<SeasonsAndEpisodesPayload, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();

    let seasons = state.emby.get_seasons(&server, &device_id, &series_id).await?;
    let target_season = season_id
        .filter(|s| !s.is_empty())
        .or_else(|| seasons.first().map(|s| s.id.clone()));

    let episodes = state
        .emby
        .get_episodes(&server, &device_id, &series_id, target_season.as_deref())
        .await?;

    Ok(SeasonsAndEpisodesPayload { seasons, episodes })
}

#[tauri::command]
async fn toggle_item_played(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    played: bool,
) -> Result<(), String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .set_played_status(&server, &device_id, &item_id, played)
        .await
}

#[tauri::command]
async fn toggle_item_favorite(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    favorite: bool,
) -> Result<(), String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .set_favorite_status(&server, &device_id, &item_id, favorite)
        .await
}

#[tauri::command]
async fn fetch_trickplay_info(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    media_source_id: String,
) -> Result<TrickplayMeta, String> {
    let Some(server) = state.storage.get_server(&server_id) else {
        return Ok(TrickplayMeta::None);
    };
    let device_id = state.storage.device_id();
    Ok(state
        .trickplay
        .resolve_trickplay(&server, &device_id, &item_id, &media_source_id)
        .await)
}

#[tauri::command]
async fn generate_timeline_thumbnail(
    state: State<'_, AppState>,
    target_sec: f64,
    bucket_step_sec: u32,
) -> Result<Option<String>, String> {
    let Some(th) = state.mpv.thumbnailer.clone() else {
        return Ok(None);
    };
    let (vw, vh) = {
        let st = state.mpv.state.lock();
        (st.video_width, st.video_height)
    };
    Ok(th
        .request_thumbnail(target_sec, bucket_step_sec, vw, vh)
        .await)
}

#[tauri::command]
async fn start_playback(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    series_id: Option<String>,
    media_source_id: Option<String>,
    start_from_beginning: bool,
    override_start_sec: Option<f64>,
) -> Result<ResolvedPlaybackSession, String> {
    flush_previous_session_on_switch(&state).await;

    let device_id = state.storage.device_id();
    let settings = state.storage.config.read().settings.clone();

    // Check if an offline download exists on disk first (instant 0ms launch & works offline!)
    if let Some(offline_task) = state.downloads.find_completed_download(
        &server_id,
        &item_id,
        media_source_id.as_deref(),
    ) {
        let snap = &offline_task.item_snapshot;
        let saved_sec = if start_from_beginning {
            0.0
        } else {
            (snap.user_data.playback_position_ticks as f64 / 10_000_000.0).max(0.0)
        };
        let start_pos = override_start_sec.unwrap_or(saved_sec).max(0.0);
        let dur_sec = (snap.run_time_ticks.unwrap_or(0) as f64 / 10_000_000.0).max(0.0);

        let mut segments = extract_segments_from_chapters(&snap.chapters, snap.run_time_ticks);
        apply_custom_series_skip_rule(&state, &server_id, series_id.as_deref(), &mut segments);

        state.mpv.load_stream(
            &offline_task.local_file_path,
            "LuminaOfflineCache/1.0",
            start_pos,
            dur_sec,
            &settings,
        )?;

        for (idx, sp) in offline_task.external_subtitle_paths.iter().enumerate() {
            if Path::new(sp).exists() {
                let _ = state.mpv.add_external_subtitle(sp, idx == 0);
            }
        }

        let play_session_id = Uuid::new_v4().simple().to_string();
        *state.active_session.lock() = Some(ActiveSessionTracker::Server {
            server_id: server_id.clone(),
            item_id: item_id.clone(),
            media_source_id: offline_task.media_source_id.clone(),
            play_session_id: play_session_id.clone(),
        });

        if let Some(server) = state.storage.get_server(&server_id) {
            let emby_cl = state.emby.clone();
            let dev_cl = device_id.clone();
            let item_cl = item_id.clone();
            let ms_cl = offline_task.media_source_id.clone();
            let ps_cl = play_session_id.clone();
            tokio::spawn(async move {
                let _ = emby_cl
                    .report_playing(&server, &dev_cl, &item_cl, &ms_cl, &ps_cl, start_pos)
                    .await;
            });
        }

        let file_name = Path::new(&offline_task.local_file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());

        return Ok(ResolvedPlaybackSession {
            play_session_id,
            media_source_id: offline_task.media_source_id,
            direct_stream_url: offline_task.local_file_path,
            user_agent: "LuminaOfflineCache/1.0".to_string(),
            start_position_sec: start_pos,
            duration_sec: dur_sec,
            file_name,
            file_size: Some(offline_task.downloaded_bytes),
            media_sources: snap.media_sources.clone(),
            external_subtitles: Vec::new(),
            chapters: snap.chapters.clone(),
            segments,
        });
    }

    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;

    let mut resolved = state
        .emby
        .resolve_direct_playback(
            &server,
            &device_id,
            &item_id,
            media_source_id.as_deref(),
            !start_from_beginning,
        )
        .await?;

    if let Some(custom_start) = override_start_sec {
        resolved.start_position_sec = custom_start.max(0.0);
    }

    apply_custom_series_skip_rule(
        &state,
        &server_id,
        series_id.as_deref(),
        &mut resolved.segments,
    );

    let container_ext = resolved
        .media_sources
        .iter()
        .find(|m| m.id == resolved.media_source_id)
        .and_then(|m| m.container.as_deref());
    let local_relay_stream_url = state.proxy.register_stream(
        resolved.direct_stream_url.clone(),
        resolved.user_agent.clone(),
        container_ext,
    );

    state.mpv.load_stream(
        &local_relay_stream_url,
        &resolved.user_agent,
        resolved.start_position_sec,
        resolved.duration_sec,
        &settings,
    )?;

    *state.active_session.lock() = Some(ActiveSessionTracker::Server {
        server_id: server_id.clone(),
        item_id: item_id.clone(),
        media_source_id: resolved.media_source_id.clone(),
        play_session_id: resolved.play_session_id.clone(),
    });

    let emby_cl = state.emby.clone();
    let sub_svc = state.subtitle.clone();
    let mpv_cl = state.mpv.clone();
    let sub_dir = state.storage.sub_cache_dir.clone();
    let srv_cl = server.clone();
    let dev_cl = device_id.clone();
    let item_cl = item_id.clone();
    let ms_cl = resolved.media_source_id.clone();
    let ps_cl = resolved.play_session_id.clone();
    let start_pos = resolved.start_position_sec;
    let ext_subs = resolved.external_subtitles.clone();

    tokio::spawn(async move {
        let _ = emby_cl
            .report_playing(&srv_cl, &dev_cl, &item_cl, &ms_cl, &ps_cl, start_pos)
            .await;

        for (idx, sub) in ext_subs.iter().enumerate() {
            let codec = sub.codec.as_deref().unwrap_or("srt");
            if let Ok(local_path) = sub_svc
                .fetch_emby_external_subtitle(
                    &srv_cl,
                    &item_cl,
                    &ms_cl,
                    sub.index,
                    codec,
                    &sub_dir,
                )
                .await
            {
                let select_first = idx == 0 && sub.is_default;
                let _ = mpv_cl.add_external_subtitle(&local_path.display().to_string(), select_first);
            }
        }
    });

    Ok(resolved)
}

fn apply_custom_series_skip_rule(
    state: &AppState,
    server_id: &str,
    series_id: Option<&str>,
    segments: &mut IntroCreditsSegment,
) {
    if let Some(sid) = series_id {
        let key = format!("{server_id}:{sid}");
        let rule_opt = state.storage.config.read().series_skip_rules.get(&key).cloned();
        if let Some(rule) = rule_opt {
            if segments.intro_end_sec.is_none() && rule.intro_skip_sec > 0 {
                segments.intro_start_sec = Some(0.0);
                segments.intro_end_sec = Some(rule.intro_skip_sec as f64);
            }
            if segments.credits_start_sec.is_none() && rule.outro_skip_sec > 0 {
                segments.credits_start_sec = Some(-(rule.outro_skip_sec as f64));
            }
        }
    }
}

fn extract_segments_from_chapters(
    chapters: &[EmbyChapterInfo],
    run_time_ticks: Option<i64>,
) -> IntroCreditsSegment {
    let mut intro_start_sec = None;
    let mut intro_end_sec = None;
    let mut credits_start_sec = None;

    for ch in chapters {
        let sec = (ch.start_position_ticks as f64) / 10_000_000.0;
        if let Some(mt) = ch.marker_type.as_deref() {
            match mt {
                "IntroStart" => intro_start_sec = Some(sec),
                "IntroEnd" => intro_end_sec = Some(sec),
                "CreditsStart" => credits_start_sec = Some(sec),
                _ => {}
            }
        }
    }
    let _ = run_time_ticks;
    IntroCreditsSegment {
        intro_start_sec,
        intro_end_sec,
        credits_start_sec,
    }
}

// ============================================================================
// Standalone Local Video Playback & Native Dialogs
// ============================================================================

#[tauri::command]
async fn pick_local_video_file(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let hwnd = state.main_hwnd;
    tokio::task::spawn_blocking(move || {
        pick_open_file_dialog(
            hwnd,
            "选择本地视频文件",
            &[
                (
                    "视频文件 (*.mkv;*.mp4;*.avi;*.ts;*.m2ts;*.mov;*.wmv;*.webm;*.flv;*.iso)",
                    "*.mkv;*.mp4;*.m4v;*.mov;*.avi;*.ts;*.m2ts;*.mts;*.webm;*.flv;*.wmv;*.mpg;*.mpeg;*.rmvb;*.iso",
                ),
                ("所有文件 (*.*)", "*.*"),
            ],
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_local_playlist_file(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let hwnd = state.main_hwnd;
    tokio::task::spawn_blocking(move || {
        pick_open_file_dialog(
            hwnd,
            "选择本地 M3U / TXT 直播源文件",
            &[
                ("直播源列表 (*.m3u;*.m3u8;*.txt)", "*.m3u;*.m3u8;*.txt"),
                ("所有文件 (*.*)", "*.*"),
            ],
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_local_media_folder(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let hwnd = state.main_hwnd;
    tokio::task::spawn_blocking(move || pick_folder_dialog(hwnd, "选择本地视频目录或网络映射文件夹"))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_local_file_playback(
    state: State<'_, AppState>,
    file_path: String,
    start_from_beginning: bool,
) -> Result<LocalPlaybackLaunchResult, String> {
    let path = Path::new(&file_path);
    if !path.exists() {
        return Err(format!("文件不存在：{file_path}"));
    }
    flush_previous_session_on_switch(&state).await;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_path)
        .to_string();
    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let resume_sec = if start_from_beginning {
        0.0
    } else {
        state.storage.get_local_resume_sec(&file_path)
    };
    let settings = state.storage.config.read().settings.clone();

    state
        .mpv
        .load_stream(&file_path, "LuminaLocal/1.0", resume_sec, 0.0, &settings)?;

    for (idx, sub_path) in find_local_sibling_subtitles(path).into_iter().enumerate() {
        let _ = state.mpv.add_external_subtitle(&sub_path, idx == 0);
    }

    *state.active_session.lock() = Some(ActiveSessionTracker::LocalFile {
        file_path: file_path.clone(),
    });
    let local_history = state.storage.upsert_local_history(&file_path, resume_sec, 0.0);

    Ok(LocalPlaybackLaunchResult {
        file_path,
        file_name,
        file_size,
        start_position_sec: resume_sec,
        local_history,
    })
}

#[tauri::command]
fn remove_local_history_item(
    state: State<'_, AppState>,
    file_path: String,
) -> Vec<LocalPlaybackRecord> {
    state.storage.remove_local_history(&file_path)
}

// ============================================================================
// Offline Downloads & Deferred Sync
// ============================================================================

#[tauri::command]
fn list_downloads(state: State<'_, AppState>) -> Vec<DownloadTask> {
    state.downloads.list_tasks()
}

#[tauri::command]
async fn enqueue_offline_download(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    media_source_id: Option<String>,
) -> Result<DownloadTask, String> {
    state
        .downloads
        .enqueue_download(&server_id, &item_id, media_source_id.as_deref())
        .await
}

#[tauri::command]
fn pause_offline_download(state: State<'_, AppState>, task_id: String) -> Vec<DownloadTask> {
    state.downloads.pause_task(&task_id)
}

#[tauri::command]
fn resume_offline_download(state: State<'_, AppState>, task_id: String) -> Vec<DownloadTask> {
    state.downloads.resume_task(&task_id)
}

#[tauri::command]
fn delete_offline_download(state: State<'_, AppState>, task_id: String) -> Vec<DownloadTask> {
    state.downloads.delete_task(&task_id)
}

#[tauri::command]
async fn flush_offline_progress(state: State<'_, AppState>) -> Result<usize, String> {
    Ok(state.downloads.flush_pending_syncs().await)
}

// ============================================================================
// IPTV Live TV Subscriptions & Live Playback
// ============================================================================

#[tauri::command]
fn get_iptv_state(state: State<'_, AppState>) -> LiveTvStatePayload {
    state.iptv.get_state_payload()
}

#[tauri::command]
async fn add_or_refresh_iptv_subscription(
    state: State<'_, AppState>,
    existing_id: Option<String>,
    name: String,
    kind: String,
    source_url_or_path: String,
    epg_url: Option<String>,
) -> Result<LiveTvStatePayload, String> {
    state
        .iptv
        .add_or_refresh_subscription(existing_id, name, kind, source_url_or_path, epg_url)
        .await
}

#[tauri::command]
fn remove_iptv_subscription(
    state: State<'_, AppState>,
    subscription_id: String,
) -> LiveTvStatePayload {
    state.iptv.remove_subscription(&subscription_id)
}

#[tauri::command]
fn toggle_iptv_favorite(state: State<'_, AppState>, channel_id: String) -> LiveTvStatePayload {
    state.iptv.toggle_favorite_channel(&channel_id)
}

#[tauri::command]
async fn refresh_iptv_epg(state: State<'_, AppState>) -> Result<LiveTvStatePayload, String> {
    Ok(state.iptv.refresh_all_epg().await)
}

#[tauri::command]
async fn start_live_channel_playback(
    state: State<'_, AppState>,
    url: String,
    user_agent: Option<String>,
    referrer: Option<String>,
) -> Result<(), String> {
    flush_previous_session_on_switch(&state).await;

    let settings = state.storage.config.read().settings.clone();
    let live_proxy = state.iptv.resolve_live_proxy_for_url(&url);

    state.mpv.load_live_stream(
        &url,
        user_agent.as_deref(),
        referrer.as_deref(),
        live_proxy.as_deref(),
        &settings,
    )?;

    *state.active_session.lock() = Some(ActiveSessionTracker::LiveTv);
    Ok(())
}

// ============================================================================
// External Storage Sources (WebDAV / Local / SMB) + Built-in TMDB Scraper
// ============================================================================

#[tauri::command]
fn get_external_sources_state(state: State<'_, AppState>) -> ExternalSourcesPayload {
    state.sources.get_payload()
}

#[tauri::command]
async fn add_external_source(
    state: State<'_, AppState>,
    name: String,
    kind: String,
    endpoint: String,
    username: Option<String>,
    password: Option<String>,
) -> Result<ExternalSourcesPayload, String> {
    state
        .sources
        .add_and_scan_source(name, kind, endpoint, username, password)
        .await
}

#[tauri::command]
fn remove_external_source(
    state: State<'_, AppState>,
    source_id: String,
) -> ExternalSourcesPayload {
    state.sources.remove_source(&source_id)
}

#[tauri::command]
async fn rescan_external_source(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<ExternalSourcesPayload, String> {
    state.sources.rescan_source(&source_id).await
}

#[tauri::command]
async fn rescrape_external_sources_tmdb(
    state: State<'_, AppState>,
) -> Result<ExternalSourcesPayload, String> {
    state.sources.rescrape_all_with_tmdb().await
}

#[tauri::command]
async fn start_external_source_playback(
    state: State<'_, AppState>,
    group_id: String,
    episode_id: Option<String>,
    start_from_beginning: bool,
) -> Result<ExternalPlaybackLaunchResult, String> {
    flush_previous_session_on_switch(&state).await;

    let (kind, group, episode) = state
        .sources
        .find_episode_for_playback(&group_id, episode_id.as_deref())
        .ok_or_else(|| "未找到目标媒体条目".to_string())?;

    let start_pos = if start_from_beginning {
        0.0
    } else if episode.duration_sec > 30.0 && episode.position_sec >= episode.duration_sec * 0.94 {
        0.0
    } else {
        episode.position_sec.max(0.0)
    };

    let settings = state.storage.config.read().settings.clone();
    let ext = Path::new(&episode.file_name)
        .extension()
        .and_then(|s| s.to_str());

    let play_target = if kind == "webdav" {
        let auth_hdr = state.sources.get_source_basic_auth_header(&group.source_id);
        state.proxy.register_authenticated_stream(
            episode.stream_target.clone(),
            "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)".to_string(),
            auth_hdr,
            ext,
        )
    } else {
        episode.stream_target.clone()
    };

    state.mpv.load_stream(
        &play_target,
        "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)",
        start_pos,
        episode.duration_sec,
        &settings,
    )?;

    // Mount sibling subtitles (local files directly, or WebDAV subtitles downloaded to cache)
    if kind == "webdav" {
        let auth_opt = state.sources.get_source_basic_auth_header(&group.source_id);
        let http = state.proxy.api_client().clone();
        let mpv_cl = state.mpv.clone();
        let sub_cache = state.storage.sub_cache_dir.clone();
        let subs = episode.sibling_subtitles.clone();
        let ep_id_cl = episode.id.clone();
        tokio::spawn(async move {
            for (idx, sub_url) in subs.iter().enumerate() {
                let sub_ext = sub_url
                    .rsplit('.')
                    .next()
                    .filter(|e| e.len() <= 5)
                    .unwrap_or("srt");
                let dest = sub_cache.join(format!("webdav_{ep_id_cl}_{idx}.{sub_ext}"));
                if !dest.exists() {
                    let mut req = http.get(sub_url);
                    if let Some(a) = &auth_opt {
                        req = req.header(reqwest::header::AUTHORIZATION, a);
                    }
                    if let Ok(r) = req.send().await {
                        if r.status().is_success() {
                            if let Ok(b) = r.bytes().await {
                                let _ = tokio::fs::write(&dest, &b).await;
                            }
                        }
                    }
                }
                if dest.exists() {
                    let _ = mpv_cl.add_external_subtitle(&dest.display().to_string(), idx == 0);
                }
            }
        });
    } else {
        for (idx, sub_p) in episode.sibling_subtitles.iter().enumerate() {
            let _ = state.mpv.add_external_subtitle(sub_p, idx == 0);
        }
    }

    *state.active_session.lock() = Some(ActiveSessionTracker::ExternalSource {
        group_id: group.id.clone(),
        episode_id: episode.id.clone(),
    });

    Ok(ExternalPlaybackLaunchResult {
        group,
        episode,
        stream_url_or_path: play_target,
        start_position_sec: start_pos,
    })
}

// ============================================================================
// Core MPV Controls, Heartbeat, Danmaku & Online Subtitles
// ============================================================================

#[tauri::command]
fn mpv_toggle_pause(state: State<'_, AppState>) -> Result<bool, String> {
    let next = !state.mpv.state.lock().paused;
    state.mpv.set_prop_flag("pause", next)?;
    state.mpv.state.lock().paused = next;
    Ok(next)
}

#[tauri::command]
fn mpv_set_pause(state: State<'_, AppState>, paused: bool) -> Result<(), String> {
    state.mpv.set_prop_flag("pause", paused)?;
    state.mpv.state.lock().paused = paused;
    Ok(())
}

#[tauri::command]
fn mpv_seek(state: State<'_, AppState>, position_sec: f64, relative: bool) -> Result<(), String> {
    let mode = if relative { "relative" } else { "absolute" };
    state
        .mpv
        .command(&["seek", &format!("{position_sec:.3}"), mode, "exact"])
}

#[tauri::command]
fn mpv_set_volume(state: State<'_, AppState>, volume: f64, muted: bool) -> Result<(), String> {
    state.mpv.set_prop_double("volume", volume.clamp(0.0, 150.0))?;
    state.mpv.set_prop_flag("mute", muted)?;
    Ok(())
}

#[tauri::command]
fn mpv_set_speed(state: State<'_, AppState>, speed: f64) -> Result<(), String> {
    state.mpv.set_prop_double("speed", speed.clamp(0.25, 4.0))
}

#[tauri::command]
fn mpv_select_track(
    state: State<'_, AppState>,
    track_type: String,
    track_id: Option<i64>,
) -> Result<(), String> {
    let prop = match track_type.as_str() {
        "audio" => "aid",
        "sub" | "subtitle" => "sid",
        _ => return Err("不支持的轨道类型".to_string()),
    };
    let val = match track_id {
        Some(id) if id > 0 => id.to_string(),
        _ => "no".to_string(),
    };
    state.mpv.set_prop_str(prop, &val)
}

#[tauri::command]
fn mpv_set_sub_delay(state: State<'_, AppState>, delay_sec: f64) -> Result<(), String> {
    state.mpv.set_prop_double("sub-delay", delay_sec)
}

#[tauri::command]
fn mpv_add_local_subtitle(state: State<'_, AppState>, file_path: String) -> Result<(), String> {
    state.mpv.add_external_subtitle(&file_path, true)
}

#[tauri::command]
fn mpv_frame_step(state: State<'_, AppState>, backward: bool) -> Result<(), String> {
    if backward {
        state.mpv.command(&["frame-back-step"])
    } else {
        state.mpv.command(&["frame-step"])
    }
}

#[tauri::command]
async fn report_playback_heartbeat(
    state: State<'_, AppState>,
    position_sec: f64,
    is_paused: bool,
    event_name: String,
) -> Result<(), String> {
    let active = state.active_session.lock().clone();
    let curr_dur = state.mpv.state.lock().duration;

    match active {
        Some(ActiveSessionTracker::Server {
            server_id,
            item_id,
            media_source_id,
            play_session_id,
        }) => {
            if let Some(server) = state.storage.get_server(&server_id) {
                let device_id = state.storage.device_id();
                let res = state
                    .emby
                    .report_progress(
                        &server,
                        &device_id,
                        &item_id,
                        &media_source_id,
                        &play_session_id,
                        position_sec,
                        is_paused,
                        &event_name,
                    )
                    .await;
                state.downloads.record_local_and_queue_sync(
                    &server_id,
                    &item_id,
                    &media_source_id,
                    position_sec,
                    res.is_err(),
                );
            }
        }
        Some(ActiveSessionTracker::LocalFile { file_path }) => {
            state
                .storage
                .upsert_local_history(&file_path, position_sec, curr_dur);
        }
        Some(ActiveSessionTracker::ExternalSource {
            group_id,
            episode_id,
        }) => {
            state
                .sources
                .update_watch_progress(&group_id, &episode_id, position_sec, curr_dur);
        }
        Some(ActiveSessionTracker::LiveTv) | None => {}
    }
    Ok(())
}

#[tauri::command]
async fn stop_and_close_playback(
    app: AppHandle,
    state: State<'_, AppState>,
    final_position_sec: Option<f64>,
) -> Result<(), String> {
    let (mpv_pos, mpv_dur) = {
        let st = state.mpv.state.lock();
        (st.time_pos, st.duration)
    };
    let last_pos = final_position_sec.unwrap_or(mpv_pos);

    if state.compositor.is_borderless_fullscreen() {
        state.compositor.set_borderless_fullscreen(false);
        let _ = app.emit("fullscreen-changed", false);
    }
    state.mpv.stop_playback();

    let active = state.active_session.lock().take();
    match active {
        Some(ActiveSessionTracker::Server {
            server_id,
            item_id,
            media_source_id,
            play_session_id,
        }) => {
            if let Some(server) = state.storage.get_server(&server_id) {
                let device_id = state.storage.device_id();
                let res = state
                    .emby
                    .report_stopped(
                        &server,
                        &device_id,
                        &item_id,
                        &media_source_id,
                        &play_session_id,
                        last_pos,
                    )
                    .await;
                state.downloads.record_local_and_queue_sync(
                    &server_id,
                    &item_id,
                    &media_source_id,
                    last_pos,
                    res.is_err(),
                );
            }
        }
        Some(ActiveSessionTracker::LocalFile { file_path }) => {
            state
                .storage
                .upsert_local_history(&file_path, last_pos, mpv_dur);
        }
        Some(ActiveSessionTracker::ExternalSource {
            group_id,
            episode_id,
        }) => {
            state
                .sources
                .update_watch_progress(&group_id, &episode_id, last_pos, mpv_dur);
        }
        Some(ActiveSessionTracker::LiveTv) | None => {}
    }
    Ok(())
}

#[tauri::command]
async fn auto_load_danmaku(
    state: State<'_, AppState>,
    title: String,
    season_number: Option<u32>,
    episode_number: Option<u32>,
    file_name: Option<String>,
    file_size: Option<u64>,
    stream_url: Option<String>,
    user_agent: Option<String>,
) -> Result<DanmakuLoadResult, String> {
    state
        .danmaku
        .auto_match_and_load(
            &title,
            season_number,
            episode_number,
            file_name.as_deref(),
            file_size,
            stream_url.as_deref(),
            user_agent.as_deref(),
        )
        .await
}

#[tauri::command]
async fn search_danmaku_episodes(
    state: State<'_, AppState>,
    keyword: String,
) -> Result<Vec<DanmakuEpisodeCandidate>, String> {
    state.danmaku.search_episodes(&keyword).await
}

#[tauri::command]
async fn load_danmaku_by_episode_id(
    state: State<'_, AppState>,
    episode_id: i64,
    title_label: String,
) -> Result<DanmakuLoadResult, String> {
    state.danmaku.load_by_episode_id(episode_id, title_label).await
}

#[tauri::command]
async fn search_online_subtitles(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    title: String,
    stream_url: Option<String>,
    file_size: Option<u64>,
) -> Result<Vec<OnlineSubtitleCandidate>, String> {
    let server = if server_id.is_empty() || server_id.starts_with("__") {
        None
    } else {
        state.storage.get_server(&server_id)
    };
    let assrt_token = state.storage.config.read().settings.assrt_api_token.clone();
    state
        .subtitle
        .search_online_subtitles(
            server.as_ref(),
            &item_id,
            &title,
            stream_url.as_deref(),
            file_size,
            assrt_token.as_deref(),
        )
        .await
}

#[tauri::command]
async fn download_and_mount_online_subtitle(
    state: State<'_, AppState>,
    server_id: String,
    candidate: OnlineSubtitleCandidate,
) -> Result<String, String> {
    let server = if server_id.is_empty() || server_id.starts_with("__") {
        None
    } else {
        state.storage.get_server(&server_id)
    };
    let assrt_token = state.storage.config.read().settings.assrt_api_token.clone();
    let local_path = state
        .subtitle
        .download_online_subtitle(
            server.as_ref(),
            &candidate,
            assrt_token.as_deref(),
            &state.storage.sub_cache_dir,
        )
        .await?;
    let path_str = local_path.display().to_string();
    state.mpv.add_external_subtitle(&path_str, true)?;
    Ok(path_str)
}

pub fn run() {
    let _ = (&EmbyMediaSource::default, &EmbyMediaStream::default);
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("embyimg", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let response = handle_emby_image_protocol(&app, request).await;
                responder.respond(response);
            });
        })
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("lumina-emby-data"));
            let app_cache_dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("lumina-emby-cache"));

            let storage = Arc::new(StorageManager::new(app_data_dir, app_cache_dir.clone()));
            let initial_settings = storage.config.read().settings.clone();
            let proxy = ProxyManager::new(
                initial_settings.proxy_mode.clone(),
                initial_settings.custom_proxy_url.clone(),
            );
            let emby = Arc::new(EmbyClient::new(proxy.clone()));
            let danmaku = Arc::new(DanmakuService::new(proxy.clone()));
            let subtitle = Arc::new(SubtitleService::new(proxy.clone()));
            let trickplay = TrickplayService::new(proxy.clone(), &app_cache_dir);
            let downloads = DownloadManager::new(
                app.handle().clone(),
                storage.clone(),
                proxy.clone(),
                emby.clone(),
                subtitle.clone(),
            );
            let iptv = IptvManager::new(storage.clone(), proxy.clone(), emby.clone());
            let sources = ExternalSourceManager::new(storage.clone(), proxy.clone());

            let main_win = app
                .get_webview_window("main")
                .expect("main webview window missing");
            let main_hwnd_isize = main_win.hwnd().map(|h| h.0 as isize).unwrap_or(0);

            let compositor = WindowCompositor::new(main_hwnd_isize)
                .expect("Failed to initialize Win32 video host compositor");

            let mpv = MpvEngine::new(app.handle().clone(), compositor.clone(), &initial_settings)
                .unwrap_or_else(|err| {
                    eprintln!("MpvEngine warning: {err}");
                    MpvEngine::new(
                        app.handle().clone(),
                        compositor.clone(),
                        &PlayerSettings::default(),
                    )
                    .expect("Fallback MpvEngine struct creation")
                });

            app.manage(AppState {
                storage,
                proxy,
                emby,
                danmaku,
                subtitle,
                trickplay,
                downloads,
                iptv,
                sources,
                compositor,
                mpv,
                main_hwnd: main_hwnd_isize,
                image_semaphore: Arc::new(Semaphore::new(8)),
                active_session: Arc::new(Mutex::new(None)),
                startup_video_consumed: Arc::new(Mutex::new(false)),
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.try_state::<AppState>() {
                    let (last_pos, last_dur) = {
                        let st = state.mpv.state.lock();
                        (st.time_pos, st.duration)
                    };
                    state.mpv.stop_playback();
                    let active = state.active_session.lock().take();
                    match active {
                        Some(ActiveSessionTracker::Server {
                            server_id,
                            item_id,
                            media_source_id,
                            play_session_id,
                        }) => {
                            if let Some(server) = state.storage.get_server(&server_id) {
                                let device_id = state.storage.device_id();
                                let emby = state.emby.clone();
                                let dl = state.downloads.clone();
                                tauri::async_runtime::block_on(async move {
                                    let res = tokio::time::timeout(
                                        std::time::Duration::from_millis(1200),
                                        emby.report_stopped(
                                            &server,
                                            &device_id,
                                            &item_id,
                                            &media_source_id,
                                            &play_session_id,
                                            last_pos,
                                        ),
                                    )
                                    .await;
                                    let offline = !matches!(res, Ok(Ok(())));
                                    dl.record_local_and_queue_sync(
                                        &server_id,
                                        &item_id,
                                        &media_source_id,
                                        last_pos,
                                        offline,
                                    );
                                });
                            }
                        }
                        Some(ActiveSessionTracker::LocalFile { file_path }) => {
                            state
                                .storage
                                .upsert_local_history(&file_path, last_pos, last_dur);
                        }
                        Some(ActiveSessionTracker::ExternalSource {
                            group_id,
                            episode_id,
                        }) => {
                            state
                                .sources
                                .update_watch_progress(&group_id, &episode_id, last_pos, last_dur);
                        }
                        Some(ActiveSessionTracker::LiveTv) | None => {}
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            get_proxy_status,
            get_player_fullscreen,
            set_player_fullscreen,
            toggle_player_fullscreen,
            get_mpv_telemetry,
            update_player_settings,
            save_series_skip_rule,
            clear_local_cache,
            login_emby_server,
            switch_active_server,
            remove_server,
            ping_server_routes,
            switch_server_route,
            add_server_route,
            update_server_identity,
            fetch_home_dashboard,
            fetch_library_items,
            fetch_item_detail,
            fetch_series_seasons_episodes,
            toggle_item_played,
            toggle_item_favorite,
            fetch_trickplay_info,
            generate_timeline_thumbnail,
            start_playback,
            pick_local_video_file,
            pick_local_playlist_file,
            pick_local_media_folder,
            start_local_file_playback,
            remove_local_history_item,
            list_downloads,
            enqueue_offline_download,
            pause_offline_download,
            resume_offline_download,
            delete_offline_download,
            flush_offline_progress,
            get_iptv_state,
            add_or_refresh_iptv_subscription,
            remove_iptv_subscription,
            toggle_iptv_favorite,
            refresh_iptv_epg,
            start_live_channel_playback,
            get_external_sources_state,
            add_external_source,
            remove_external_source,
            rescan_external_source,
            rescrape_external_sources_tmdb,
            start_external_source_playback,
            mpv_toggle_pause,
            mpv_set_pause,
            mpv_seek,
            mpv_set_volume,
            mpv_set_speed,
            mpv_select_track,
            mpv_set_sub_delay,
            mpv_add_local_subtitle,
            mpv_frame_step,
            report_playback_heartbeat,
            stop_and_close_playback,
            auto_load_danmaku,
            search_danmaku_episodes,
            load_danmaku_by_episode_id,
            search_online_subtitles,
            download_and_mount_online_subtitle,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lumina Emby Player");
}

async fn handle_emby_image_protocol(
    app: &AppHandle,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let Some(state) = app.try_state::<AppState>() else {
        return empty_response(503);
    };

    let uri = request.uri();
    let segs: Vec<&str> = uri
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    if segs.is_empty() {
        return empty_response(400);
    }

    // Special Route 0: Real-time libmpv offscreen keyframe thumbnail -> /__live_thumb/{cache_key}
    if segs[0] == "__live_thumb" && segs.len() >= 2 {
        if let Some(th) = &state.mpv.thumbnailer {
            if let Some(bmp) = th.get_cached_bmp(segs[1]) {
                return image_bytes_response(bmp, "image/bmp");
            }
        }
        return empty_response(404);
    }

    // Special Route 1: Emby .bif Trickplay frame -> /__bif/{cache_key}/{frame_idx}
    if segs[0] == "__bif" && segs.len() >= 3 {
        if let Ok(idx) = segs[2].parse::<usize>() {
            if let Some(jpeg) = state.trickplay.get_bif_frame_jpeg(segs[1], idx).await {
                return image_bytes_response(jpeg, "image/jpeg");
            }
        }
        return empty_response(404);
    }

    // Special Route 2: Jellyfin Trickplay tile grid -> /__jftile/{server_id}/{item_id}/{ms_id}/{width}/{tile_idx}
    if segs[0] == "__jftile" && segs.len() >= 6 {
        let (Ok(w), Ok(t_idx)) = (segs[4].parse::<u32>(), segs[5].parse::<u32>()) else {
            return empty_response(400);
        };
        if let Some(server) = state.storage.get_server(segs[1]) {
            let device_id = state.storage.device_id();
            if let Some(jpeg) = state
                .trickplay
                .fetch_jellyfin_tile_jpeg(&server, &device_id, segs[2], segs[3], w, t_idx)
                .await
            {
                return image_bytes_response(jpeg, "image/jpeg");
            }
        }
        return empty_response(404);
    }

    // Special Route 3: External proxied & disk-cached image (TMDB posters / backdrops) -> /__extimg/{url_safe_b64}
    if segs[0] == "__extimg" && segs.len() >= 2 {
        let Ok(raw_url_bytes) = URL_SAFE_NO_PAD.decode(segs[1]) else {
            return empty_response(400);
        };
        let Ok(remote_url) = String::from_utf8(raw_url_bytes) else {
            return empty_response(400);
        };
        if !remote_url.starts_with("http://") && !remote_url.starts_with("https://") {
            return empty_response(400);
        }

        let mut hasher = Md5::new();
        hasher.update(remote_url.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let cache_file = state
            .storage
            .image_cache_dir
            .join(format!("ext_{hash_hex}.img"));

        if cache_file.exists() {
            if let Ok(bytes) = tokio::fs::read(&cache_file).await {
                if !bytes.is_empty() {
                    let mime = sniff_image_mime(&bytes);
                    return image_bytes_response(bytes, mime);
                }
            }
        }

        let _permit = state.image_semaphore.acquire().await;
        if let Ok(resp) = state.proxy.api_client().get(&remote_url).send().await {
            if resp.status().is_success() {
                if let Ok(b) = resp.bytes().await {
                    let vec = b.to_vec();
                    if !vec.is_empty() {
                        let _ = tokio::fs::write(&cache_file, &vec).await;
                        let mime = sniff_image_mime(&vec);
                        return image_bytes_response(vec, mime);
                    }
                }
            }
        }
        return empty_response(404);
    }

    if segs.len() < 3 {
        return empty_response(400);
    }

    let server_id = segs[0];
    let item_id = segs[1];
    let image_type = segs[2];

    let mut tag: Option<String> = None;
    let mut max_width: Option<u32> = None;
    if let Some(q) = uri.query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "tag" if !v.is_empty() => tag = Some(v.to_string()),
                    "maxWidth" => max_width = v.parse::<u32>().ok(),
                    _ => {}
                }
            }
        }
    }

    let cache_key_raw = format!(
        "{server_id}_{item_id}_{image_type}_{}_{}",
        tag.as_deref().unwrap_or("notag"),
        max_width.unwrap_or(0)
    );
    let mut hasher = Md5::new();
    hasher.update(cache_key_raw.as_bytes());
    let hash_hex = hex::encode(hasher.finalize());
    let cache_file = state.storage.image_cache_dir.join(format!("{hash_hex}.img"));

    if cache_file.exists() {
        if let Ok(bytes) = tokio::fs::read(&cache_file).await {
            if !bytes.is_empty() {
                let mime = sniff_image_mime(&bytes);
                return image_bytes_response(bytes, mime);
            }
        }
    }

    let Some(server) = state.storage.get_server(server_id) else {
        return empty_response(404);
    };
    let _permit = state.image_semaphore.acquire().await;
    let device_id = state.storage.device_id();

    match state
        .emby
        .fetch_image_bytes(
            &server,
            &device_id,
            item_id,
            image_type,
            tag.as_deref(),
            max_width,
        )
        .await
    {
        Ok((bytes, content_type)) if !bytes.is_empty() => {
            let _ = tokio::fs::write(&cache_file, &bytes).await;
            image_bytes_response(bytes, &content_type)
        }
        _ => empty_response(404),
    }
}

fn image_bytes_response(bytes: Vec<u8>, content_type: &str) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(200)
        .header(http::header::CONTENT_TYPE, content_type)
        .header(
            http::header::CACHE_CONTROL,
            "public, max-age=31536000, immutable",
        )
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .unwrap()
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn empty_response(status: u16) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .body(Vec::new())
        .unwrap()
}
