pub mod compositor;
pub mod danmaku;
pub mod emby;
pub mod mpv;
pub mod proxy;
pub mod storage;
pub mod subtitle;

use compositor::{MonitorHdrInfo, WindowCompositor};
use danmaku::{DanmakuEpisodeCandidate, DanmakuLoadResult, DanmakuService};
use emby::{
    normalize_server_url, EmbyClient, EmbyItemsEnvelope, EmbyMediaItem, HomeDashboardData,
    LibraryQueryParams, ResolvedPlaybackSession, RoutePingResult,
};
use md5::{Digest, Md5};
use mpv::{MpvEngine, MpvTelemetryState};
use parking_lot::Mutex;
use proxy::{ProxyManager, ProxyStatusInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use storage::{
    dpapi_encrypt, ClientIdentityConfig, EmbyServerProfile, PlayerSettings, PublicServerProfile,
    SeriesSkipRule, ServerRoute, StorageManager,
};
use subtitle::{OnlineSubtitleCandidate, SubtitleService};
use tauri::{http, AppHandle, Manager, State};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Debug, Clone)]
struct ActiveSessionTracker {
    server_id: String,
    item_id: String,
    media_source_id: String,
    play_session_id: String,
}

pub struct AppState {
    pub storage: Arc<StorageManager>,
    pub proxy: Arc<ProxyManager>,
    pub emby: Arc<EmbyClient>,
    pub danmaku: Arc<DanmakuService>,
    pub subtitle: Arc<SubtitleService>,
    pub compositor: Arc<WindowCompositor>,
    pub mpv: Arc<MpvEngine>,
    pub image_semaphore: Arc<Semaphore>,
    active_session: Arc<Mutex<Option<ActiveSessionTracker>>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPayload {
    pub servers: Vec<PublicServerProfile>,
    pub active_server_id: Option<String>,
    pub settings: PlayerSettings,
    pub proxy_status: ProxyStatusInfo,
    pub series_skip_rules: HashMap<String, SeriesSkipRule>,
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

#[tauri::command]
fn get_bootstrap_state(state: State<'_, AppState>) -> BootstrapPayload {
    let cfg = state.storage.config.read();
    let servers = cfg.servers.iter().map(PublicServerProfile::from).collect();
    let mpv_st = state.mpv.state.lock();
    BootstrapPayload {
        servers,
        active_server_id: cfg.active_server_id.clone(),
        settings: cfg.settings.clone(),
        proxy_status: state.proxy.current_status(),
        series_skip_rules: cfg.series_skip_rules.clone(),
        mpv_available: mpv_st.available,
        mpv_dll_path: mpv_st.dll_path.clone(),
        monitor_hdr: state.compositor.probe_hdr_status(),
        cache_size_bytes: state.storage.cache_size_bytes(),
    }
}

#[tauri::command]
fn get_proxy_status(state: State<'_, AppState>) -> ProxyStatusInfo {
    state.proxy.current_status()
}

#[tauri::command]
fn set_player_fullscreen(state: State<'_, AppState>, fullscreen: bool) -> bool {
    state.compositor.set_borderless_fullscreen(fullscreen)
}

#[tauri::command]
fn toggle_player_fullscreen(state: State<'_, AppState>) -> bool {
    let curr = state.compositor.is_borderless_fullscreen();
    state.compositor.set_borderless_fullscreen(!curr)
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
    Ok(state.storage.cache_size_bytes())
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

    let display_name = if !payload.name.trim().is_empty() {
        payload.name.trim().to_string()
    } else {
        auth.server_name
            .clone()
            .unwrap_or_else(|| "Emby 媒体服".to_string())
    };

    let server_profile = EmbyServerProfile {
        id: Uuid::new_v4().to_string(),
        name: display_name,
        server_system_name: auth.server_name,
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
        .ping_routes(&server.routes, &device_id, &server.identity)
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
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "请先选择或添加 Emby 服务器".to_string())?;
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
async fn start_playback(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    series_id: Option<String>,
    media_source_id: Option<String>,
    start_from_beginning: bool,
    override_start_sec: Option<f64>,
) -> Result<ResolvedPlaybackSession, String> {
    let device_id = state.storage.device_id();

    // Flush previous session stop if switching episodes directly
    let prev_session = state.active_session.lock().take();
    if let Some(prev) = prev_session {
        let last_pos = state.mpv.state.lock().time_pos;
        if let Some(prev_srv) = state.storage.get_server(&prev.server_id) {
            let _ = state
                .emby
                .report_stopped(
                    &prev_srv,
                    &device_id,
                    &prev.item_id,
                    &prev.media_source_id,
                    &prev.play_session_id,
                    last_pos,
                )
                .await;
        }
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

    // Merge per-series custom intro/outro skip rule if server had no native markers
    if let Some(sid) = &series_id {
        let key = format!("{server_id}:{sid}");
        let rule_opt = state.storage.config.read().series_skip_rules.get(&key).cloned();
        if let Some(rule) = rule_opt {
            if resolved.segments.intro_end_sec.is_none() && rule.intro_skip_sec > 0 {
                resolved.segments.intro_start_sec = Some(0.0);
                resolved.segments.intro_end_sec = Some(rule.intro_skip_sec as f64);
            }
            if resolved.segments.credits_start_sec.is_none() && rule.outro_skip_sec > 0 {
                // Store negative sentinel or frontend computes duration - outro_skip_sec
                resolved.segments.credits_start_sec = Some(-(rule.outro_skip_sec as f64));
            }
        }
    }

    let settings = state.storage.config.read().settings.clone();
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

    *state.active_session.lock() = Some(ActiveSessionTracker {
        server_id: server_id.clone(),
        item_id: item_id.clone(),
        media_source_id: resolved.media_source_id.clone(),
        play_session_id: resolved.play_session_id.clone(),
    });

    // Spawn background task to report Playing start & mount Emby external subtitles cleanly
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
    if let Some(sess) = active {
        if let Some(server) = state.storage.get_server(&sess.server_id) {
            let device_id = state.storage.device_id();
            let _ = state
                .emby
                .report_progress(
                    &server,
                    &device_id,
                    &sess.item_id,
                    &sess.media_source_id,
                    &sess.play_session_id,
                    position_sec,
                    is_paused,
                    &event_name,
                )
                .await;
        }
    }
    Ok(())
}

#[tauri::command]
async fn stop_and_close_playback(
    state: State<'_, AppState>,
    final_position_sec: Option<f64>,
) -> Result<(), String> {
    let last_pos = final_position_sec.unwrap_or_else(|| state.mpv.state.lock().time_pos);
    if state.compositor.is_borderless_fullscreen() {
        state.compositor.set_borderless_fullscreen(false);
    }
    state.mpv.stop_playback();

    let active = state.active_session.lock().take();
    if let Some(sess) = active {
        if let Some(server) = state.storage.get_server(&sess.server_id) {
            let device_id = state.storage.device_id();
            let _ = state
                .emby
                .report_stopped(
                    &server,
                    &device_id,
                    &sess.item_id,
                    &sess.media_source_id,
                    &sess.play_session_id,
                    last_pos,
                )
                .await;
        }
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
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let assrt_token = state.storage.config.read().settings.assrt_api_token.clone();
    state
        .subtitle
        .search_online_subtitles(
            &server,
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
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let assrt_token = state.storage.config.read().settings.assrt_api_token.clone();
    let local_path = state
        .subtitle
        .download_online_subtitle(
            &server,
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

            let storage = Arc::new(StorageManager::new(app_data_dir, app_cache_dir));
            let initial_settings = storage.config.read().settings.clone();
            let proxy = ProxyManager::new(
                initial_settings.proxy_mode.clone(),
                initial_settings.custom_proxy_url.clone(),
            );
            let emby = Arc::new(EmbyClient::new(proxy.clone()));
            let danmaku = Arc::new(DanmakuService::new(proxy.clone()));
            let subtitle = Arc::new(SubtitleService::new(proxy.clone()));

            let main_win = app
                .get_webview_window("main")
                .expect("main webview window missing");
            let main_hwnd_isize = main_win
                .hwnd()
                .map(|h| h.0 as isize)
                .unwrap_or(0);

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
                compositor,
                mpv,
                image_semaphore: Arc::new(Semaphore::new(8)),
                active_session: Arc::new(Mutex::new(None)),
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.try_state::<AppState>() {
                    let last_pos = state.mpv.state.lock().time_pos;
                    state.mpv.stop_playback();
                    let active = state.active_session.lock().take();
                    if let Some(sess) = active {
                        if let Some(server) = state.storage.get_server(&sess.server_id) {
                            let device_id = state.storage.device_id();
                            let emby = state.emby.clone();
                            tauri::async_runtime::block_on(async move {
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_millis(1200),
                                    emby.report_stopped(
                                        &server,
                                        &device_id,
                                        &sess.item_id,
                                        &sess.media_source_id,
                                        &sess.play_session_id,
                                        last_pos,
                                    ),
                                )
                                .await;
                            });
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            get_proxy_status,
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
            start_playback,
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

    // Expected URI path: /{serverId}/{itemId}/{imageType}?tag=...&maxWidth=...
    let uri = request.uri();
    let segs: Vec<&str> = uri
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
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

    // 1. Sub-millisecond local disk cache hit
    if cache_file.exists() {
        if let Ok(bytes) = tokio::fs::read(&cache_file).await {
            if !bytes.is_empty() {
                return http::Response::builder()
                    .status(200)
                    .header(http::header::CONTENT_TYPE, sniff_image_mime(&bytes))
                    .header(
                        http::header::CACHE_CONTROL,
                        "public, max-age=31536000, immutable",
                    )
                    .header("Access-Control-Allow-Origin", "*")
                    .body(bytes)
                    .unwrap();
            }
        }
    }

    // 2. Upstream Emby fetch guarded by concurrency semaphore (anti-429 rate-limit protection)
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
        _ => empty_response(404),
    }
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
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
