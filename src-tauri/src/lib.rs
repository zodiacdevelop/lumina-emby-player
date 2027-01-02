pub mod compositor;
pub mod dialogs;
pub mod media_controls;
pub mod mpv;
pub mod protocol;
pub mod thumbnailer;
pub mod updater;

pub use lumina_core::{
    content_filter, danmaku, downloads, emby, fs_utils, iptv, media_ext, proxy, scrobble, shaders,
    sources, storage, subtitle, sync, traits, trickplay,
};

struct TauriEventSink(AppHandle);

impl traits::CoreEventSink for TauriEventSink {
    fn emit_json(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}

struct TauriSpawner;

impl traits::CoreSpawner for TauriSpawner {
    fn spawn(&self, fut: traits::BoxFuture) {
        tauri::async_runtime::spawn(fut);
    }
}

use compositor::{MonitorHdrInfo, WindowCompositor};
use danmaku::{
    DanmakuEndpointAuth, DanmakuEpisodeCandidate, DanmakuLoadResult, DanmakuService,
};
use dialogs::{is_supported_video_path, pick_folder_dialog, pick_open_file_dialog};
use downloads::{DownloadManager, DownloadTask};
use emby::{
    normalize_server_url, normalize_stream_container_ext, EmbyChapterInfo, EmbyClient,
    EmbyItemsEnvelope, EmbyMediaItem, EmbyMediaSource, EmbyMediaStream, HomeDashboardData,
    IntroCreditsSegment, LibraryQueryParams, ResolvedPlaybackSession, RoutePingResult,
};
use iptv::{IptvManager, LiveTvStatePayload};
use mpv::{MpvEngine, MpvTelemetryState};
use parking_lot::Mutex;
use proxy::{ProxyManager, ProxyStatusInfo};
use scrobble::{ScrobbleMediaEvent, ScrobbleService};
use serde::{Deserialize, Serialize};
use sources::{
    find_local_sibling_subtitles, ExternalSourceManager, ExternalSourcesPayload,
    ScrapedEpisodeItem, ScrapedMediaGroup, TmdbMatchCandidate,
};
use sync::{CloudSyncOutcome, CloudSyncService};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use storage::{
    ClientIdentityConfig, EmbyServerProfile, LocalPlaybackRecord, PlayerSettings,
    PublicServerProfile, SeriesSkipRule, ServerRoute, StorageManager, VaultHandle,
};
use subtitle::{OnlineSubtitleCandidate, SubtitleService};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;
use trickplay::{TrickplayMeta, TrickplayService};
use updater::{UpdateApplyRequest, UpdateCheckResult, UpdaterService};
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

#[derive(Debug, Clone)]
struct SavedMiniPlayerBounds {
    logical_x: f64,
    logical_y: f64,
    logical_width: f64,
    logical_height: f64,
    was_maximized: bool,
}

#[derive(Debug, Clone)]
struct PrefetchedEpisodeEntry {
    server_id: String,
    item_id: String,
    resolved: ResolvedPlaybackSession,
    local_relay_stream_url: String,
    created_at: std::time::Instant,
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
    pub sync: Arc<CloudSyncService>,
    pub scrobble: Arc<ScrobbleService>,
    pub compositor: Arc<WindowCompositor>,
    pub media_controls: Arc<media_controls::OsMediaControlsManager>,
    pub mpv: Arc<MpvEngine>,
    pub updater: Arc<UpdaterService>,
    pub main_hwnd: isize,
    pub image_semaphore: Arc<Semaphore>,
    pub playback_gen: Arc<AtomicU64>,
    pub allow_process_exit: Arc<AtomicBool>,
    active_session: Arc<Mutex<Option<ActiveSessionTracker>>>,
    prefetched_session: Arc<Mutex<Option<PrefetchedEpisodeEntry>>>,
    mini_player_active: Arc<AtomicBool>,
    mini_player_saved_bounds: Arc<Mutex<Option<SavedMiniPlayerBounds>>>,
    pending_opened_video: Arc<Mutex<Option<String>>>,
    startup_video_consumed: Arc<Mutex<bool>>,
}

fn bump_playback_gen(state: &AppState) -> u64 {
    state.playback_gen.fetch_add(1, Ordering::SeqCst) + 1
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPayload {
    pub servers: Vec<PublicServerProfile>,
    pub active_server_id: Option<String>,
    pub settings: PlayerSettings,
    pub content_filter_has_pin: bool,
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
    pub platform: String,
    pub arch: String,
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
                state.sync.trigger_auto_push_debounced();
                let scrobble_cfg = state.storage.config.read().settings.scrobble.clone();
                if scrobble_cfg.has_any_active_target() {
                    if let Ok(item) = state.emby.get_item_detail(&prev_srv, &device_id, &item_id).await {
                        let dur_sec = if last_dur > 1.0 {
                            last_dur
                        } else {
                            (item.run_time_ticks.unwrap_or(0).max(0) as f64) / 10_000_000.0
                        };
                        let ev = ScrobbleMediaEvent {
                            title: item.series_name.clone().unwrap_or_else(|| item.name.clone()),
                            original_title: item.original_title.clone(),
                            year: item.production_year.and_then(|y| u32::try_from(y).ok()),
                            media_type: if item.item_type.eq_ignore_ascii_case("Episode") {
                                "episode".to_string()
                            } else {
                                "movie".to_string()
                            },
                            tmdb_id: None,
                            season_number: item.parent_index_number,
                            episode_number: item.index_number,
                            position_sec: last_pos,
                            duration_sec: dur_sec,
                            completed_override: false,
                        };
                        let _ = state.scrobble.scrobble_if_eligible(&scrobble_cfg, &ev).await;
                    }
                }
            }
        }
        ActiveSessionTracker::LocalFile { file_path } => {
            state
                .storage
                .upsert_local_history(&file_path, last_pos, last_dur);
            state.sync.trigger_auto_push_debounced();
        }
        ActiveSessionTracker::ExternalSource {
            group_id,
            episode_id,
        } => {
            state
                .sources
                .update_watch_progress(&group_id, &episode_id, last_pos, last_dur);
            state.sync.trigger_auto_push_debounced();
            dispatch_external_scrobble(&state, &group_id, &episode_id, last_pos, last_dur).await;
        }
        ActiveSessionTracker::LiveTv => {}
    }
}

async fn dispatch_external_scrobble(
    state: &AppState,
    group_id: &str,
    episode_id: &str,
    pos_sec: f64,
    dur_sec: f64,
) {
    let scrobble_cfg = state.storage.config.read().settings.scrobble.clone();
    if !scrobble_cfg.has_any_active_target() {
        return;
    }
    if let Some((_, grp, ep)) = state
        .sources
        .find_episode_for_playback(group_id, Some(episode_id))
    {
        let ev = ScrobbleMediaEvent {
            title: grp.title,
            original_title: grp.original_title,
            year: grp.year,
            media_type: if grp.media_type == "tv" {
                "episode".to_string()
            } else {
                "movie".to_string()
            },
            tmdb_id: grp.tmdb_id,
            season_number: if grp.media_type == "tv" {
                Some(ep.season_number)
            } else {
                None
            },
            episode_number: if grp.media_type == "tv" {
                Some(ep.episode_number)
            } else {
                None
            },
            position_sec: pos_sec,
            duration_sec: if dur_sec > 1.0 { dur_sec } else { ep.duration_sec },
            completed_override: false,
        };
        let _ = state.scrobble.scrobble_if_eligible(&scrobble_cfg, &ev).await;
    }
}

fn sanitize_settings_for_frontend(mut settings: PlayerSettings) -> PlayerSettings {
    settings.content_filter.pin_code = None;
    settings
}

fn dedup_trimmed_strings(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentFilterCatalogPayload {
    pub libraries: Vec<EmbyMediaItem>,
    pub iptv_groups: Vec<String>,
    pub external_sources: Vec<sources::ExternalStorageSource>,
    pub has_pin: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentFilterUpdatePayload {
    pub enabled: bool,
    #[serde(default)]
    pub default_enabled_on_sync: bool,
    #[serde(default = "default_true_flag")]
    pub hide_adult_content: bool,
    #[serde(default)]
    pub hidden_library_ids: Vec<String>,
    #[serde(default)]
    pub hidden_iptv_groups: Vec<String>,
    #[serde(default)]
    pub hidden_source_ids: Vec<String>,
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    #[serde(default)]
    pub current_pin: Option<String>,
    #[serde(default)]
    pub new_pin: Option<String>,
    #[serde(default)]
    pub clear_pin: bool,
}

fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentFilterSaveResult {
    pub settings: PlayerSettings,
    pub has_pin: bool,
    pub local_history: Vec<LocalPlaybackRecord>,
    pub downloads: Vec<DownloadTask>,
}

#[tauri::command]
fn get_bootstrap_state(state: State<'_, AppState>) -> BootstrapPayload {
    let (servers, active_server_id, content_filter_has_pin, clean_settings, series_skip_rules) = {
        let cfg = state.storage.config.read();
        (
            cfg.servers.iter().map(PublicServerProfile::from).collect(),
            cfg.active_server_id.clone(),
            cfg.settings.content_filter.has_pin(),
            sanitize_settings_for_frontend(cfg.settings.clone()),
            cfg.series_skip_rules.clone(),
        )
    };
    let local_history = state.storage.visible_local_history();
    let downloads = state.downloads.list_tasks();
    let mpv_st = state.mpv.state.lock();

    let mut startup_video_path = None;
    {
        let mut consumed = state.startup_video_consumed.lock();
        if !*consumed {
            *consumed = true;
            startup_video_path = std::env::args()
                .skip(1)
                .find(|arg| !arg.starts_with('-') && is_supported_video_path(arg) && Path::new(arg).exists())
                .or_else(|| state.pending_opened_video.lock().take());
        }
    }

    BootstrapPayload {
        servers,
        active_server_id,
        settings: clean_settings,
        content_filter_has_pin,
        proxy_status: state.proxy.current_status(),
        series_skip_rules,
        local_history,
        downloads,
        pending_sync_count: state.downloads.pending_sync_count(),
        startup_video_path,
        mpv_available: mpv_st.available,
        mpv_dll_path: mpv_st.dll_path.clone(),
        monitor_hdr: state.compositor.probe_hdr_status(),
        cache_size_bytes: state.storage.cache_size_bytes() + state.trickplay.cache_size_bytes(),
        platform: if cfg!(target_os = "macos") {
            "macos".to_string()
        } else if cfg!(windows) {
            "windows".to_string()
        } else {
            "linux".to_string()
        },
        arch: std::env::consts::ARCH.to_string(),
    }
}

#[tauri::command]
fn set_player_chrome_visible(state: State<'_, AppState>, visible: bool) {
    state.compositor.set_window_controls_visible(visible);
}

#[tauri::command]
fn get_proxy_status(state: State<'_, AppState>) -> ProxyStatusInfo {
    state.proxy.force_refresh_status()
}

#[tauri::command]
fn get_player_fullscreen(state: State<'_, AppState>) -> bool {
    state.compositor.is_borderless_fullscreen()
}

#[tauri::command]
fn set_player_fullscreen(app: AppHandle, state: State<'_, AppState>, fullscreen: bool) -> bool {
    if fullscreen && state.mini_player_active.load(Ordering::SeqCst) {
        let _ = apply_mini_player_mode(&app, &state, false);
    }
    let next = state.compositor.set_borderless_fullscreen(fullscreen);
    let _ = app.emit("fullscreen-changed", next);
    next
}

#[tauri::command]
fn toggle_player_fullscreen(app: AppHandle, state: State<'_, AppState>) -> bool {
    if state.mini_player_active.load(Ordering::SeqCst) {
        let _ = apply_mini_player_mode(&app, &state, false);
    }
    let curr = state.compositor.is_borderless_fullscreen();
    let next = state.compositor.set_borderless_fullscreen(!curr);
    let _ = app.emit("fullscreen-changed", next);
    next
}

fn apply_mini_player_mode(app: &AppHandle, state: &AppState, enabled: bool) -> bool {
    let curr = state.mini_player_active.load(Ordering::SeqCst);
    if curr == enabled {
        return curr;
    }
    // Never shrink the main library/settings UI into a chrome-less PiP window when nothing is playing
    if enabled && state.active_session.lock().is_none() {
        return false;
    }
    let Some(win) = app.get_webview_window("main") else {
        return curr;
    };

    if enabled {
        if state.compositor.is_borderless_fullscreen() {
            state.compositor.set_borderless_fullscreen(false);
            let _ = app.emit("fullscreen-changed", false);
        }
        let scale = win.scale_factor().unwrap_or(1.0).max(0.5);
        let was_maximized = win.is_maximized().unwrap_or(false);
        if was_maximized {
            *state.mini_player_saved_bounds.lock() = Some(SavedMiniPlayerBounds {
                logical_x: 120.0,
                logical_y: 80.0,
                logical_width: 1380.0,
                logical_height: 860.0,
                was_maximized: true,
            });
            let _ = win.unmaximize();
        } else if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
            *state.mini_player_saved_bounds.lock() = Some(SavedMiniPlayerBounds {
                logical_x: (pos.x as f64) / scale,
                logical_y: (pos.y as f64) / scale,
                logical_width: ((size.width as f64) / scale).max(1024.0),
                logical_height: ((size.height as f64) / scale).max(640.0),
                was_maximized: false,
            });
        }

        // Compute sleek 16:9 (or active video aspect ratio) PiP dimensions
        let (vw, vh) = {
            let st = state.mpv.state.lock();
            (st.video_width, st.video_height)
        };
        let aspect = if vw > 0 && vh > 0 {
            (vw as f64 / vh as f64).clamp(1.25, 2.40)
        } else {
            16.0 / 9.0
        };
        let pip_w = 480.0;
        let pip_h = (pip_w / aspect).round().clamp(200.0, 380.0);

        let _ = win.set_min_size(Some(tauri::LogicalSize::new(320.0, 180.0)));
        let _ = win.set_size(tauri::LogicalSize::new(pip_w, pip_h));
        let _ = win.set_always_on_top(true);
        state.compositor.set_macos_pip_space_behavior(true);
        state.mini_player_active.store(true, Ordering::SeqCst);
        state.compositor.notify_window_geometry_or_screen_changed();
        let _ = app.emit("mini-player-changed", true);
        true
    } else {
        state.compositor.set_macos_pip_space_behavior(false);
        let _ = win.set_always_on_top(false);
        let _ = win.set_min_size(Some(tauri::LogicalSize::new(1024.0, 640.0)));
        if let Some(saved) = state.mini_player_saved_bounds.lock().take() {
            let _ = win.set_size(tauri::LogicalSize::new(
                saved.logical_width.max(1024.0),
                saved.logical_height.max(640.0),
            ));
            if saved.was_maximized {
                let _ = win.maximize();
            } else {
                let _ = win.set_position(tauri::LogicalPosition::new(
                    saved.logical_x,
                    saved.logical_y,
                ));
            }
        } else {
            let _ = win.set_size(tauri::LogicalSize::new(1380.0, 860.0));
        }
        state.mini_player_active.store(false, Ordering::SeqCst);
        state.compositor.notify_window_geometry_or_screen_changed();
        let _ = app.emit("mini-player-changed", false);
        false
    }
}

#[tauri::command]
fn set_mini_player(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> bool {
    apply_mini_player_mode(&app, &state, enabled)
}

#[tauri::command]
fn toggle_mini_player(app: AppHandle, state: State<'_, AppState>) -> bool {
    let next = !state.mini_player_active.load(Ordering::SeqCst);
    apply_mini_player_mode(&app, &state, next)
}

#[tauri::command]
fn update_os_now_playing(
    state: State<'_, AppState>,
    title: String,
    artist: Option<String>,
    duration_sec: f64,
) {
    state
        .media_controls
        .set_now_playing_metadata(title, artist, duration_sec);
}

#[tauri::command]
fn get_mpv_telemetry(state: State<'_, AppState>) -> MpvTelemetryState {
    state.mpv.state.lock().clone()
}

fn mpv_relevant_settings_changed(a: &PlayerSettings, b: &PlayerSettings) -> bool {
    a.hdr_mode != b.hdr_mode
        || a.audio_exclusive_passthrough != b.audio_exclusive_passthrough
        || a.audio_night_mode != b.audio_night_mode
        || a.hwdec_mode != b.hwdec_mode
        || a.buffer_size_mb != b.buffer_size_mb
        || a.hdr_subtitle_peak_nits != b.hdr_subtitle_peak_nits
        || a.pgs_hdr_gray_dimming != b.pgs_hdr_gray_dimming
        || (a.subtitle_scale - b.subtitle_scale).abs() > 1e-4
        || a.secondary_sub_pos != b.secondary_sub_pos
        || a.secondary_sub_ass_override != b.secondary_sub_ass_override
        || a.shader_preset != b.shader_preset
        || a.custom_shader_paths != b.custom_shader_paths
        || a.custom_mpv_conf != b.custom_mpv_conf
}

#[tauri::command]
fn update_player_settings(
    state: State<'_, AppState>,
    mut settings: PlayerSettings,
) -> Result<PlayerSettings, String> {
    let (proxy_changed, mpv_changed, saved_clean) = {
        let mut cfg = state.storage.config.write();
        if cfg.settings.content_filter.has_pin() {
            // When PIN lock is active, content_filter mutations must pass through `save_content_filter_settings`
            settings.content_filter = cfg.settings.content_filter.clone();
        } else {
            settings.content_filter.pin_code = cfg.settings.content_filter.pin_code.clone();
        }
        let p_chg = cfg.settings.proxy_mode != settings.proxy_mode
            || cfg.settings.custom_proxy_url != settings.custom_proxy_url;
        let m_chg = mpv_relevant_settings_changed(&cfg.settings, &settings);
        cfg.settings = settings.clone();
        (p_chg, m_chg, sanitize_settings_for_frontend(cfg.settings.clone()))
    };
    state.storage.save();
    if proxy_changed {
        state
            .proxy
            .update_config(settings.proxy_mode.clone(), settings.custom_proxy_url.clone());
    }
    if mpv_changed {
        state.mpv.apply_hdr_and_audio_settings(&settings);
    }
    Ok(saved_clean)
}

#[tauri::command]
async fn get_content_filter_catalog(
    state: State<'_, AppState>,
    server_id: Option<String>,
) -> Result<ContentFilterCatalogPayload, String> {
    let resolved_sid = server_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| state.storage.config.read().active_server_id.clone());

    let mut libraries = Vec::new();
    if let Some(sid) = resolved_sid {
        if let Some(srv) = state.storage.get_server(&sid) {
            let dev = state.storage.device_id();
            if let Ok(views) = state.emby.get_views_raw(&srv, &dev).await {
                libraries = views;
            }
        }
    }

    let iptv_groups = state.iptv.list_all_raw_groups();
    let external_sources = state.sources.list_all_raw_sources();
    let has_pin = state.storage.config.read().settings.content_filter.has_pin();

    Ok(ContentFilterCatalogPayload {
        libraries,
        iptv_groups,
        external_sources,
        has_pin,
    })
}

#[tauri::command]
fn verify_content_filter_pin(state: State<'_, AppState>, pin: String) -> bool {
    state
        .storage
        .config
        .read()
        .settings
        .content_filter
        .verify_pin(&pin)
}

#[tauri::command]
fn save_content_filter_settings(
    state: State<'_, AppState>,
    payload: ContentFilterUpdatePayload,
) -> Result<ContentFilterSaveResult, String> {
    let clean_new_pin = payload
        .new_pin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref np) = clean_new_pin {
        if np.len() < 4 || np.len() > 8 || !np.chars().all(|c| c.is_ascii_digit()) {
            return Err("管理密码需为 4 至 8 位数字".to_string());
        }
    }

    let (clean_settings, has_pin) = {
        let mut cfg = state.storage.config.write();
        let cf = &mut cfg.settings.content_filter;
        if cf.has_pin() && !cf.verify_pin(payload.current_pin.as_deref().unwrap_or("")) {
            return Err("分类过滤管理密码错误".to_string());
        }
        cf.enabled = payload.enabled;
        cf.default_enabled_on_sync = payload.default_enabled_on_sync;
        cf.hide_adult_content = payload.hide_adult_content;
        cf.hidden_library_ids = dedup_trimmed_strings(payload.hidden_library_ids);
        cf.hidden_iptv_groups = dedup_trimmed_strings(payload.hidden_iptv_groups);
        cf.hidden_source_ids = dedup_trimmed_strings(payload.hidden_source_ids);
        cf.blocked_categories = dedup_trimmed_strings(payload.blocked_categories);
        if payload.clear_pin {
            cf.pin_code = None;
        } else if let Some(np) = clean_new_pin {
            cf.pin_code = Some(np);
        }
        let now_has_pin = cf.has_pin();
        (sanitize_settings_for_frontend(cfg.settings.clone()), now_has_pin)
    };
    state.storage.save();
    Ok(ContentFilterSaveResult {
        settings: clean_settings,
        has_pin,
        local_history: state.storage.visible_local_history(),
        downloads: state.downloads.list_tasks(),
    })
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

    let encrypted_token = state.storage.seal_secret(&auth.access_token)?;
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
        vault_override: Some(VaultHandle(state.storage.vault.clone())),
    };

    let saved_profile = state.storage.upsert_server_profile(server_profile);
    state.sync.trigger_auto_push_debounced();
    Ok(PublicServerProfile::from(&saved_profile))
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
async fn fetch_library_genres(
    state: State<'_, AppState>,
    server_id: String,
    parent_id: Option<String>,
) -> Result<Vec<String>, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .get_library_genres(&server, &device_id, parent_id.as_deref())
        .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederatedServerHit {
    pub server_id: String,
    pub server_name: String,
    pub server_type: String,
    pub item: EmbyMediaItem,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederatedSearchResult {
    pub server_hits: Vec<FederatedServerHit>,
    pub external_hits: Vec<ScrapedMediaGroup>,
}

#[tauri::command]
async fn federated_search(
    state: State<'_, AppState>,
    query: String,
) -> Result<FederatedSearchResult, String> {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return Ok(FederatedSearchResult {
            server_hits: Vec::new(),
            external_hits: Vec::new(),
        });
    }

    let servers = state.storage.config.read().servers.clone();
    let device_id = state.storage.device_id();
    let mut tasks = Vec::with_capacity(servers.len());

    for srv in servers {
        let emby = state.emby.clone();
        let dev = device_id.clone();
        let q = trimmed.clone();
        tasks.push(tokio::spawn(async move {
            let params = LibraryQueryParams {
                include_item_types: Some("Movie,Series,Episode,BoxSet".to_string()),
                search_term: Some(q),
                limit: 16,
                ..Default::default()
            };
            let res = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                emby.query_items(&srv, &dev, &params),
            )
            .await;
            match res {
                Ok(Ok(env)) => env
                    .items
                    .into_iter()
                    .map(|item| FederatedServerHit {
                        server_id: srv.id.clone(),
                        server_name: srv.name.clone(),
                        server_type: srv.server_type.clone(),
                        item,
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            }
        }));
    }

    let external_hits = state.sources.search_groups(&trimmed, 16);
    let mut server_hits = Vec::new();
    for t in tasks {
        if let Ok(hits) = t.await {
            server_hits.extend(hits);
        }
    }

    Ok(FederatedSearchResult {
        server_hits,
        external_hits,
    })
}

#[tauri::command]
async fn fetch_similar_items(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
) -> Result<Vec<EmbyMediaItem>, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .get_similar_items(&server, &device_id, &item_id, 14)
        .await
}

#[tauri::command]
async fn fetch_person_credits(
    state: State<'_, AppState>,
    server_id: String,
    person_id: String,
) -> Result<Vec<EmbyMediaItem>, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .get_person_credits(&server, &device_id, &person_id)
        .await
}

#[tauri::command]
async fn fetch_collection_items(
    state: State<'_, AppState>,
    server_id: String,
    collection_id: String,
) -> Result<Vec<EmbyMediaItem>, String> {
    let server = state
        .storage
        .get_server(&server_id)
        .ok_or_else(|| "未找到当前服务器".to_string())?;
    let device_id = state.storage.device_id();
    state
        .emby
        .get_collection_items(&server, &device_id, &collection_id)
        .await
}

#[tauri::command]
async fn search_external_tmdb_candidates(
    state: State<'_, AppState>,
    media_type: String,
    query: String,
    year: Option<u32>,
) -> Result<Vec<TmdbMatchCandidate>, String> {
    state
        .sources
        .search_tmdb_candidates(&media_type, &query, year)
        .await
}

#[tauri::command]
fn apply_external_tmdb_match(
    state: State<'_, AppState>,
    group_id: String,
    candidate: TmdbMatchCandidate,
) -> Result<ExternalSourcesPayload, String> {
    state.sources.apply_manual_tmdb_match(&group_id, candidate)
}

#[tauri::command]
async fn cloud_sync_push(state: State<'_, AppState>) -> Result<CloudSyncOutcome, String> {
    state.sync.push_snapshot().await
}

#[tauri::command]
async fn cloud_sync_pull(state: State<'_, AppState>) -> Result<CloudSyncOutcome, String> {
    let outcome = state.sync.pull_and_merge().await?;
    let merged_settings = state.storage.config.read().settings.clone();
    state.proxy.update_config(
        merged_settings.proxy_mode.clone(),
        merged_settings.custom_proxy_url.clone(),
    );
    state.mpv.apply_hdr_and_audio_settings(&merged_settings);
    Ok(outcome)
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
#[allow(clippy::too_many_arguments)]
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
    let expected_gen = bump_playback_gen(&state);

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
            stream_auth_header: None,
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

    // Check if the next episode was already pre-resolved & 302-warmed in the background
    let prefetched_hit = if media_source_id.is_none()
        && !start_from_beginning
        && override_start_sec.is_none()
    {
        let mut slot = state.prefetched_session.lock();
        let matches = slot.as_ref().is_some_and(|e| {
            e.server_id == server_id
                && e.item_id == item_id
                && e.created_at.elapsed() < std::time::Duration::from_secs(600)
        });
        if matches {
            slot.take()
        } else {
            None
        }
    } else {
        None
    };

    let (resolved, local_relay_stream_url) = if let Some(hit) = prefetched_hit {
        (hit.resolved, hit.local_relay_stream_url)
    } else {
        let mut fresh = state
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
            fresh.start_position_sec = custom_start.max(0.0);
        }

        apply_custom_series_skip_rule(
            &state,
            &server_id,
            series_id.as_deref(),
            &mut fresh.segments,
        );

        let selected_src = fresh
            .media_sources
            .iter()
            .find(|m| m.id == fresh.media_source_id)
            .or_else(|| fresh.media_sources.first());
        let container_ext = normalize_stream_container_ext(
            selected_src.and_then(|m| m.container.as_deref()),
            selected_src.and_then(|m| m.path.as_deref()),
        );
        let relay_url = state.proxy.register_authenticated_stream(
            fresh.direct_stream_url.clone(),
            fresh.user_agent.clone(),
            fresh.stream_auth_header.clone(),
            Some(&container_ext),
        );
        (fresh, relay_url)
    };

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
    let gen_cl = state.playback_gen.clone();

    tokio::spawn(async move {
        let _ = emby_cl
            .report_playing(&srv_cl, &dev_cl, &item_cl, &ms_cl, &ps_cl, start_pos)
            .await;

        for (idx, sub) in ext_subs.iter().enumerate() {
            if gen_cl.load(Ordering::SeqCst) != expected_gen {
                break;
            }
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
                if gen_cl.load(Ordering::SeqCst) != expected_gen {
                    break;
                }
                let select_first = idx == 0 && sub.is_default;
                let _ = mpv_cl.add_external_subtitle(&local_path.display().to_string(), select_first);
            }
        }
    });

    Ok(resolved)
}

#[tauri::command]
async fn prefetch_next_episode(
    state: State<'_, AppState>,
    server_id: String,
    item_id: String,
    series_id: Option<String>,
) -> Result<bool, String> {
    {
        let slot = state.prefetched_session.lock();
        if slot.as_ref().is_some_and(|e| {
            e.server_id == server_id
                && e.item_id == item_id
                && e.created_at.elapsed() < std::time::Duration::from_secs(300)
        }) {
            return Ok(true);
        }
    }

    // Skip network prefetch if already cached offline on disk
    if state
        .downloads
        .find_completed_download(&server_id, &item_id, None)
        .is_some()
    {
        return Ok(true);
    }

    let Some(server) = state.storage.get_server(&server_id) else {
        return Ok(false);
    };
    let device_id = state.storage.device_id();

    let mut resolved = state
        .emby
        .resolve_direct_playback(&server, &device_id, &item_id, None, true)
        .await?;
    apply_custom_series_skip_rule(
        &state,
        &server_id,
        series_id.as_deref(),
        &mut resolved.segments,
    );

    let selected_src = resolved
        .media_sources
        .iter()
        .find(|m| m.id == resolved.media_source_id)
        .or_else(|| resolved.media_sources.first());
    let container_ext = normalize_stream_container_ext(
        selected_src.and_then(|m| m.container.as_deref()),
        selected_src.and_then(|m| m.path.as_deref()),
    );
    let local_relay_stream_url = state.proxy.register_authenticated_stream(
        resolved.direct_stream_url.clone(),
        resolved.user_agent.clone(),
        resolved.stream_auth_header.clone(),
        Some(&container_ext),
    );

    // Pre-warm the local 302 relay & upstream CDN TLS connection with a tiny 64 KB probe
    let warm_url = local_relay_stream_url.clone();
    tokio::spawn(async move {
        if let Ok(client) = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(4))
            .build()
        {
            let _ = client
                .get(&warm_url)
                .header(reqwest::header::RANGE, "bytes=0-65535")
                .send()
                .await;
        }
    });

    *state.prefetched_session.lock() = Some(PrefetchedEpisodeEntry {
        server_id,
        item_id,
        resolved,
        local_relay_stream_url,
        created_at: std::time::Instant::now(),
    });
    Ok(true)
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
async fn pick_local_video_file(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = &state;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let picked = pick_open_file_dialog(
                0,
                "选择本地视频文件",
                &[(
                    "视频文件",
                    "*.mkv;*.mp4;*.m4v;*.mov;*.avi;*.ts;*.m2ts;*.mts;*.webm;*.flv;*.wmv;*.mpg;*.mpeg;*.rmvb;*.iso",
                )],
            );
            let _ = tx.send(picked);
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = &app;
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
}

#[tauri::command]
async fn pick_local_playlist_file(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = &state;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let picked = pick_open_file_dialog(
                0,
                "选择本地 M3U / TXT 直播源文件",
                &[("直播源列表", "*.m3u;*.m3u8;*.txt")],
            );
            let _ = tx.send(picked);
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = &app;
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
}

#[tauri::command]
async fn pick_local_media_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = &state;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let picked = pick_folder_dialog(0, "选择本地视频目录或已挂载的网络卷");
            let _ = tx.send(picked);
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = &app;
        let hwnd = state.main_hwnd;
        tokio::task::spawn_blocking(move || {
            pick_folder_dialog(hwnd, "选择本地视频目录或网络映射文件夹")
        })
        .await
        .map_err(|e| e.to_string())
    }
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
    let _ = bump_playback_gen(&state);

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
    let _ = bump_playback_gen(&state);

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
    let payload = state
        .sources
        .add_and_scan_source(name, kind, endpoint, username, password)
        .await?;
    state.sync.trigger_auto_push_debounced();
    Ok(payload)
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
    let expected_gen = bump_playback_gen(&state);

    let resolved = state
        .sources
        .resolve_external_playback(&group_id, episode_id.as_deref())
        .await?;
    let kind = resolved.kind;
    let group = resolved.group;
    let episode = resolved.episode;
    let play_target = resolved.playback_url_or_path;

    let start_pos = if start_from_beginning {
        0.0
    } else {
        resolved.start_position_sec
    };

    let settings = state.storage.config.read().settings.clone();

    state.mpv.load_stream(
        &play_target,
        "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)",
        start_pos,
        episode.duration_sec,
        &settings,
    )?;

    // Mount sibling subtitles (local files directly, or WebDAV subtitles downloaded to cache with generation guard)
    if kind == "webdav" {
        let auth_opt = state.sources.get_source_basic_auth_header(&group.source_id);
        let http = state.proxy.api_client().clone();
        let mpv_cl = state.mpv.clone();
        let sub_cache = state.storage.sub_cache_dir.clone();
        let subs = episode.sibling_subtitles.clone();
        let ep_id_cl = episode.id.clone();
        let gen_cl = state.playback_gen.clone();
        tokio::spawn(async move {
            for (idx, sub_url) in subs.iter().enumerate() {
                if gen_cl.load(Ordering::SeqCst) != expected_gen {
                    break;
                }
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
                        if r.status().is_success()
                            && r.content_length().unwrap_or(0) <= 25 * 1024 * 1024
                        {
                            if let Ok(b) = r.bytes().await {
                                if b.len() <= 25 * 1024 * 1024 {
                                    let _ = tokio::fs::write(&dest, &b).await;
                                }
                            }
                        }
                    }
                }
                if gen_cl.load(Ordering::SeqCst) != expected_gen {
                    break;
                }
                if dest.exists() {
                    let _ = mpv_cl.add_external_subtitle(&dest.display().to_string(), idx == 0);
                }
            }
        });
    } else if kind == "local_or_smb" {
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
        "secondary_sub" => "secondary-sid",
        _ => return Err("不支持的轨道类型".to_string()),
    };

    if prop == "sid" {
        if let Some(id) = track_id {
            if state.mpv.state.lock().secondary_sid == Some(id) {
                let _ = state.mpv.set_prop_str("secondary-sid", "no");
                state.mpv.state.lock().secondary_sid = None;
            }
        }
    } else if prop == "secondary-sid" {
        if let Some(id) = track_id {
            let is_primary = state
                .mpv
                .state
                .lock()
                .tracks
                .iter()
                .any(|t| t.track_type == "sub" && t.selected && t.id == id);
            if is_primary {
                return Err("该轨道已作为主字幕，请选择另一条字幕作为副字幕".to_string());
            }
        }
    }

    let val = match track_id {
        Some(id) if id > 0 => id.to_string(),
        _ => "no".to_string(),
    };
    state.mpv.set_prop_str(prop, &val)?;
    if prop == "secondary-sid" {
        state.mpv.state.lock().secondary_sid = track_id.filter(|&id| id > 0);
    }
    Ok(())
}

#[tauri::command]
fn mpv_set_sub_delay(state: State<'_, AppState>, delay_sec: f64) -> Result<(), String> {
    state.mpv.set_prop_double("sub-delay", delay_sec)
}

#[tauri::command]
fn mpv_set_secondary_sub_delay(state: State<'_, AppState>, delay_sec: f64) -> Result<(), String> {
    state.mpv.set_secondary_sub_delay(delay_sec)
}

#[tauri::command]
fn mpv_set_audio_delay(state: State<'_, AppState>, delay_sec: f64) -> Result<(), String> {
    state.mpv.set_audio_delay(delay_sec)
}

#[tauri::command]
fn mpv_set_video_eq(
    state: State<'_, AppState>,
    brightness: i64,
    contrast: i64,
    saturation: i64,
    gamma: i64,
    sharpen: f64,
) -> Result<(), String> {
    state
        .mpv
        .set_video_eq(brightness, contrast, saturation, gamma, sharpen)
}

#[tauri::command]
async fn mpv_take_screenshot(
    app: AppHandle,
    state: State<'_, AppState>,
    include_subtitles: bool,
    media_title: String,
) -> Result<String, String> {
    let base_dir = app
        .path()
        .picture_dir()
        .or_else(|_| app.path().download_dir())
        .unwrap_or_else(|_| state.storage.app_data_dir.clone())
        .join("Lumina Screenshots");
    std::fs::create_dir_all(&base_dir).map_err(|e| format!("无法创建截图目录: {e}"))?;

    let safe_title: String = media_title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(48)
        .collect();
    let title_part = if safe_title.is_empty() {
        "Capture".to_string()
    } else {
        safe_title
    };
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut file_path = base_dir.join(format!("Lumina_{title_part}_{ts_ms}.png"));
    if file_path.exists() {
        for suffix in 1..=99u32 {
            let candidate = base_dir.join(format!("Lumina_{title_part}_{ts_ms}_{suffix}.png"));
            if !candidate.exists() {
                file_path = candidate;
                break;
            }
        }
    }
    let mpv_cl = state.mpv.clone();
    let out_str = file_path.display().to_string();
    tokio::task::spawn_blocking(move || mpv_cl.take_screenshot(&file_path, include_subtitles))
        .await
        .map_err(|e| format!("截图任务异常: {e}"))??;
    Ok(out_str)
}

#[tauri::command]
async fn pick_shader_file(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = &state;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let picked = pick_open_file_dialog(
                0,
                "选择自定义 mpv GLSL 着色器文件",
                &[("GLSL 着色器", "*.glsl;*.hook")],
            );
            let _ = tx.send(picked);
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = &app;
        let hwnd = state.main_hwnd;
        tokio::task::spawn_blocking(move || {
            pick_open_file_dialog(
                hwnd,
                "选择自定义 mpv GLSL 着色器文件",
                &[
                    ("mpv GLSL 着色器 (*.glsl;*.hook)", "*.glsl;*.hook"),
                    ("所有文件 (*.*)", "*.*"),
                ],
            )
        })
        .await
        .map_err(|e| e.to_string())
    }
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
fn mpv_set_aspect_and_panscan(
    state: State<'_, AppState>,
    aspect: String,
    panscan: f64,
) -> Result<(), String> {
    state.mpv.set_aspect_and_panscan(&aspect, panscan)
}

// ============================================================================
// System Tray, Window Close Lifecycle, Explorer Reveal & GitHub Self-Updater
// ============================================================================

fn hide_window_to_tray_inner(app: &AppHandle, state: &AppState) {
    if state.mini_player_active.load(Ordering::SeqCst) {
        let _ = apply_mini_player_mode(app, state, false);
    }
    if state.compositor.is_borderless_fullscreen() {
        state.compositor.set_borderless_fullscreen(false);
        let _ = app.emit("fullscreen-changed", false);
    }
    // Pause active playback & hide video HWND so audio/swapchain never run orphaned while hidden
    if state.mpv.state.lock().playing {
        let _ = state.mpv.set_prop_flag("pause", true);
        state.mpv.state.lock().paused = true;
    }
    state.compositor.set_video_layer_visible(false);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

fn restore_window_from_tray_inner(app: &AppHandle, state: &AppState) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    if state.active_session.lock().is_some() {
        state.compositor.set_video_layer_visible(true);
    }
}

fn flush_playback_blocking_before_quit(state: &AppState) {
    let (last_pos, last_dur) = {
        let st = state.mpv.state.lock();
        (st.time_pos, st.duration)
    };
    state.media_controls.clear_now_playing();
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

#[tauri::command]
fn hide_to_tray(
    app: AppHandle,
    state: State<'_, AppState>,
    remember_choice: bool,
) -> PlayerSettings {
    if remember_choice {
        state.storage.config.write().settings.close_behavior = "minimize_to_tray".to_string();
        state.storage.save();
    }
    hide_window_to_tray_inner(&app, &state);
    sanitize_settings_for_frontend(state.storage.config.read().settings.clone())
}

#[tauri::command]
async fn confirm_quit_app(
    app: AppHandle,
    state: State<'_, AppState>,
    remember_choice: bool,
) -> Result<(), String> {
    if remember_choice {
        state.storage.config.write().settings.close_behavior = "exit".to_string();
        state.storage.save();
    }
    state.allow_process_exit.store(true, Ordering::SeqCst);
    flush_previous_session_on_switch(&state).await;
    state.mpv.stop_playback();
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    let p = Path::new(path.trim());
    if !p.exists() {
        return Err(format!("本地路径不存在：{path}"));
    }
    let canonical = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let display_str = canonical.display().to_string();

    #[cfg(windows)]
    {
        let clean_path = display_str.strip_prefix(r"\\?\").unwrap_or(&display_str);
        if canonical.is_dir() {
            std::process::Command::new("explorer.exe")
                .arg(clean_path)
                .spawn()
                .map_err(|e| format!("打开资源管理器失败: {e}"))?;
        } else {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{clean_path}"))
                .spawn()
                .map_err(|e| format!("打开资源管理器失败: {e}"))?;
        }
    }

    #[cfg(target_os = "macos")]
    {
        if canonical.is_dir() {
            std::process::Command::new("/usr/bin/open")
                .arg(&display_str)
                .spawn()
                .map_err(|e| format!("打开访达失败: {e}"))?;
        } else {
            std::process::Command::new("/usr/bin/open")
                .args(["-R", &display_str])
                .spawn()
                .map_err(|e| format!("在访达中定位文件失败: {e}"))?;
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let target = if canonical.is_dir() {
            display_str
        } else {
            canonical
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or(display_str)
        };
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("打开文件管理器失败: {e}"))?;
    }

    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|e| format!("无效链接: {e}"))?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("仅允许打开 HTTP/HTTPS 网页链接".to_string());
    }
    #[cfg(windows)]
    unsafe {
        let lib = libloading::Library::new("shell32.dll").map_err(|e| e.to_string())?;
        let shell_exec: libloading::Symbol<
            unsafe extern "system" fn(
                isize,
                *const u16,
                *const u16,
                *const u16,
                *const u16,
                i32,
            ) -> isize,
        > = lib.get(b"ShellExecuteW\0").map_err(|e| e.to_string())?;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = format!("{}\0", parsed.as_str()).encode_utf16().collect();
        let rc = shell_exec(
            0,
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
        if rc <= 32 {
            return Err(format!("调用默认浏览器失败 (code {rc})"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("调用默认浏览器失败: {e}"))?;
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("调用默认浏览器失败: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
async fn check_github_update(state: State<'_, AppState>) -> Result<UpdateCheckResult, String> {
    state.updater.check_latest_release().await
}

#[tauri::command]
async fn download_and_apply_github_update(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateApplyRequest,
) -> Result<String, String> {
    let action = state
        .updater
        .download_and_prepare_update(&app, &request)
        .await?;

    if !action.requires_app_exit() {
        action.spawn_detached()?;
        return Ok("mounted_dmg".to_string());
    }

    state.allow_process_exit.store(true, Ordering::SeqCst);
    flush_previous_session_on_switch(&state).await;
    state.mpv.stop_playback();
    action.spawn_detached()?;
    let app_cl = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(180)).await;
        app_cl.exit(0);
    });
    Ok("restarting".to_string())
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
    let _ = bump_playback_gen(&state);
    let (mpv_pos, mpv_dur) = {
        let st = state.mpv.state.lock();
        (st.time_pos, st.duration)
    };
    let last_pos = final_position_sec.unwrap_or(mpv_pos);

    if state.mini_player_active.load(Ordering::SeqCst) {
        let _ = apply_mini_player_mode(&app, &state, false);
    }
    if state.compositor.is_borderless_fullscreen() {
        state.compositor.set_borderless_fullscreen(false);
        let _ = app.emit("fullscreen-changed", false);
    }
    state.media_controls.clear_now_playing();
    state.mpv.stop_playback();

    let storage_for_prune = state.storage.clone();
    tokio::task::spawn_blocking(move || {
        let _ = storage_for_prune.prune_caches_to_budget();
    });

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
                state.sync.trigger_auto_push_debounced();
                let scrobble_cfg = state.storage.config.read().settings.scrobble.clone();
                if scrobble_cfg.has_any_active_target() {
                    if let Ok(item) = state.emby.get_item_detail(&server, &device_id, &item_id).await {
                        let dur_sec = if mpv_dur > 1.0 {
                            mpv_dur
                        } else {
                            (item.run_time_ticks.unwrap_or(0).max(0) as f64) / 10_000_000.0
                        };
                        let ev = ScrobbleMediaEvent {
                            title: item.series_name.clone().unwrap_or_else(|| item.name.clone()),
                            original_title: item.original_title.clone(),
                            year: item.production_year.and_then(|y| u32::try_from(y).ok()),
                            media_type: if item.item_type.eq_ignore_ascii_case("Episode") {
                                "episode".to_string()
                            } else {
                                "movie".to_string()
                            },
                            tmdb_id: None,
                            season_number: item.parent_index_number,
                            episode_number: item.index_number,
                            position_sec: last_pos,
                            duration_sec: dur_sec,
                            completed_override: false,
                        };
                        let _ = state.scrobble.scrobble_if_eligible(&scrobble_cfg, &ev).await;
                    }
                }
            }
        }
        Some(ActiveSessionTracker::LocalFile { file_path }) => {
            state
                .storage
                .upsert_local_history(&file_path, last_pos, mpv_dur);
            state.sync.trigger_auto_push_debounced();
        }
        Some(ActiveSessionTracker::ExternalSource {
            group_id,
            episode_id,
        }) => {
            state
                .sources
                .update_watch_progress(&group_id, &episode_id, last_pos, mpv_dur);
            state.sync.trigger_auto_push_debounced();
            dispatch_external_scrobble(&state, &group_id, &episode_id, last_pos, mpv_dur).await;
        }
        Some(ActiveSessionTracker::LiveTv) | None => {}
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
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
    let auth = DanmakuEndpointAuth::from_settings(&state.storage.config.read().settings);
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
            &auth,
        )
        .await
}

#[tauri::command]
async fn search_danmaku_episodes(
    state: State<'_, AppState>,
    keyword: String,
) -> Result<Vec<DanmakuEpisodeCandidate>, String> {
    let auth = DanmakuEndpointAuth::from_settings(&state.storage.config.read().settings);
    state.danmaku.search_episodes(&keyword, &auth).await
}

#[tauri::command]
async fn load_danmaku_by_episode_id(
    state: State<'_, AppState>,
    episode_id: i64,
    title_label: String,
) -> Result<DanmakuLoadResult, String> {
    let auth = DanmakuEndpointAuth::from_settings(&state.storage.config.read().settings);
    state
        .danmaku
        .load_by_episode_id(episode_id, title_label, &auth)
        .await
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
    let settings = state.storage.config.read().settings.clone();
    state
        .subtitle
        .search_online_subtitles(
            server.as_ref(),
            &item_id,
            &title,
            stream_url.as_deref(),
            file_size,
            &settings,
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
    let settings = state.storage.config.read().settings.clone();
    let local_path = state
        .subtitle
        .download_online_subtitle(
            server.as_ref(),
            &candidate,
            &settings,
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
                let response = protocol::handle_emby_image_protocol(&app, request).await;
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
            let spawner: Arc<dyn traits::CoreSpawner> = Arc::new(TauriSpawner);
            let event_sink: Arc<dyn traits::CoreEventSink> =
                Arc::new(TauriEventSink(app.handle().clone()));
            let proxy = ProxyManager::new(
                initial_settings.proxy_mode.clone(),
                initial_settings.custom_proxy_url.clone(),
                spawner.clone(),
            );
            let emby = Arc::new(EmbyClient::with_storage(proxy.clone(), storage.clone()));
            let danmaku = Arc::new(DanmakuService::new(proxy.clone()));
            let subtitle = Arc::new(SubtitleService::new(proxy.clone()));
            let trickplay = TrickplayService::new(proxy.clone(), &app_cache_dir);
            let downloads = DownloadManager::new(
                event_sink,
                spawner,
                storage.clone(),
                proxy.clone(),
                emby.clone(),
                subtitle.clone(),
            );
            let iptv = IptvManager::new(storage.clone(), proxy.clone(), emby.clone());
            let sources = ExternalSourceManager::new(storage.clone(), proxy.clone());
            let sync = CloudSyncService::with_managers(
                storage.clone(),
                proxy.clone(),
                Some(iptv.clone()),
                Some(sources.clone()),
            );
            let scrobble = ScrobbleService::new(proxy.clone());
            let updater = UpdaterService::new(proxy.clone());

            // Install rich native macOS Application / File / Edit / Playback / Window Menu Bar
            #[cfg(target_os = "macos")]
            {
                use tauri::menu::Submenu;
                let build_macos_menu = || -> tauri::Result<Menu<tauri::Wry>> {
                    let app_sub = Submenu::with_items(
                        app,
                        "Lumina",
                        true,
                        &[
                            &PredefinedMenuItem::about(app, Some("关于 Lumina"), None)?,
                            &PredefinedMenuItem::separator(app)?,
                            &MenuItem::with_id(
                                app,
                                "menu_open_settings",
                                "设置…",
                                true,
                                Some("CmdOrCtrl+,"),
                            )?,
                            &PredefinedMenuItem::separator(app)?,
                            &PredefinedMenuItem::hide(app, Some("隐藏 Lumina"))?,
                            &PredefinedMenuItem::hide_others(app, Some("隐藏其他"))?,
                            &PredefinedMenuItem::show_all(app, Some("全部显示"))?,
                            &PredefinedMenuItem::separator(app)?,
                            &PredefinedMenuItem::quit(app, Some("退出 Lumina"))?,
                        ],
                    )?;
                    let file_sub = Submenu::with_items(
                        app,
                        "文件",
                        true,
                        &[
                            &MenuItem::with_id(
                                app,
                                "menu_open_local_video",
                                "打开本地视频…",
                                true,
                                Some("CmdOrCtrl+O"),
                            )?,
                            &PredefinedMenuItem::separator(app)?,
                            &PredefinedMenuItem::close_window(app, Some("关闭窗口"))?,
                        ],
                    )?;
                    let edit_sub = Submenu::with_items(
                        app,
                        "编辑",
                        true,
                        &[
                            &PredefinedMenuItem::undo(app, None)?,
                            &PredefinedMenuItem::redo(app, None)?,
                            &PredefinedMenuItem::separator(app)?,
                            &PredefinedMenuItem::cut(app, None)?,
                            &PredefinedMenuItem::copy(app, None)?,
                            &PredefinedMenuItem::paste(app, None)?,
                            &PredefinedMenuItem::select_all(app, None)?,
                        ],
                    )?;
                    let play_sub = Submenu::with_items(
                        app,
                        "播放",
                        true,
                        &[
                            &MenuItem::with_id(
                                app,
                                "menu_toggle_play",
                                "播放 / 暂停",
                                true,
                                None::<&str>,
                            )?,
                            &MenuItem::with_id(
                                app,
                                "menu_toggle_mini_player",
                                "迷你置顶画中画",
                                true,
                                Some("CmdOrCtrl+P"),
                            )?,
                            &MenuItem::with_id(
                                app,
                                "menu_take_screenshot",
                                "无损画面截图 (PNG)",
                                true,
                                Some("CmdOrCtrl+S"),
                            )?,
                            &PredefinedMenuItem::separator(app)?,
                            &MenuItem::with_id(
                                app,
                                "menu_toggle_fullscreen",
                                "进入 / 退出全屏",
                                true,
                                Some("Ctrl+Cmd+F"),
                            )?,
                        ],
                    )?;
                    let win_sub = Submenu::with_items(
                        app,
                        "窗口",
                        true,
                        &[
                            &PredefinedMenuItem::minimize(app, Some("最小化"))?,
                            &PredefinedMenuItem::maximize(app, Some("缩放"))?,
                        ],
                    )?;
                    Menu::with_items(app, &[&app_sub, &file_sub, &edit_sub, &play_sub, &win_sub])
                };

                if let Ok(macos_menu) = build_macos_menu().or_else(|_| Menu::default(app.handle())) {
                    let _ = app.set_menu(macos_menu);
                }

                app.on_menu_event(|app_handle, ev| match ev.id.as_ref() {
                    "menu_open_local_video" => {
                        let _ = app_handle.emit("menu-open-local-video", ());
                    }
                    "menu_open_settings" => {
                        let _ = app_handle.emit("menu-open-settings", ());
                    }
                    "menu_toggle_play" => {
                        let _ = app_handle.emit("menu-toggle-play", ());
                    }
                    "menu_toggle_mini_player" => {
                        if let Some(st) = app_handle.try_state::<AppState>() {
                            let next = !st.mini_player_active.load(Ordering::SeqCst);
                            let _ = apply_mini_player_mode(app_handle, &st, next);
                        }
                    }
                    "menu_take_screenshot" => {
                        let _ = app_handle.emit("menu-take-screenshot", ());
                    }
                    "menu_toggle_fullscreen" => {
                        if let Some(st) = app_handle.try_state::<AppState>() {
                            if st.mini_player_active.load(Ordering::SeqCst) {
                                let _ = apply_mini_player_mode(app_handle, &st, false);
                            }
                            let curr = st.compositor.is_borderless_fullscreen();
                            let next = st.compositor.set_borderless_fullscreen(!curr);
                            let _ = app_handle.emit("fullscreen-changed", next);
                        }
                    }
                    _ => {}
                });
            }

            let main_win = app
                .get_webview_window("main")
                .expect("main webview window missing");

            let compositor = WindowCompositor::new(app.handle().clone(), &main_win)
                .expect("Failed to initialize native video host compositor");
            let main_hwnd_isize = compositor.main_window_handle_isize();
            let media_controls = media_controls::OsMediaControlsManager::init_on_main_thread(
                app.handle().clone(),
                main_hwnd_isize,
            );

            let mpv = MpvEngine::new(
                app.handle().clone(),
                compositor.clone(),
                &initial_settings,
                storage.app_data_dir.clone(),
            )
            .unwrap_or_else(|err| {
                eprintln!("MpvEngine warning: {err}");
                MpvEngine::new(
                    app.handle().clone(),
                    compositor.clone(),
                    &PlayerSettings::default(),
                    storage.app_data_dir.clone(),
                )
                .expect("Fallback MpvEngine struct creation")
            });

            // Initialize Windows System Tray Icon & Context Menu
            if let Ok(show_item) =
                MenuItem::with_id(app, "tray_show", "显示主窗口", true, None::<&str>)
            {
                if let (Ok(sep), Ok(quit_item)) = (
                    PredefinedMenuItem::separator(app),
                    MenuItem::with_id(app, "tray_quit", "退出 Lumina", true, None::<&str>),
                ) {
                    if let Ok(tray_menu) = Menu::with_items(app, &[&show_item, &sep, &quit_item]) {
                        let mut builder = TrayIconBuilder::with_id("lumina-tray")
                            .tooltip("Lumina Emby Player")
                            .menu(&tray_menu)
                            .show_menu_on_left_click(cfg!(target_os = "macos"))
                            .on_menu_event(|app_handle, ev| match ev.id.as_ref() {
                                "tray_show" => {
                                    if let Some(st) = app_handle.try_state::<AppState>() {
                                        restore_window_from_tray_inner(app_handle, &st);
                                    }
                                }
                                "tray_quit" => {
                                    if let Some(st) = app_handle.try_state::<AppState>() {
                                        st.allow_process_exit.store(true, Ordering::SeqCst);
                                        flush_playback_blocking_before_quit(&st);
                                    }
                                    app_handle.exit(0);
                                }
                                _ => {}
                            })
                            .on_tray_icon_event(|tray, ev| {
                                if !cfg!(target_os = "macos") {
                                    if let TrayIconEvent::Click {
                                        button: MouseButton::Left,
                                        button_state: MouseButtonState::Up,
                                        ..
                                    } = ev
                                    {
                                        let app_handle = tray.app_handle();
                                        if let Some(st) = app_handle.try_state::<AppState>() {
                                            restore_window_from_tray_inner(app_handle, &st);
                                        }
                                    }
                                }
                            });
                        if let Some(icon) = app.default_window_icon().cloned() {
                            builder = builder.icon(icon);
                        }
                        let _ = builder.build(app);
                    }
                }
            }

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
                sync,
                scrobble,
                compositor,
                media_controls,
                mpv,
                updater,
                main_hwnd: main_hwnd_isize,
                image_semaphore: Arc::new(Semaphore::new(8)),
                playback_gen: Arc::new(AtomicU64::new(0)),
                allow_process_exit: Arc::new(AtomicBool::new(false)),
                active_session: Arc::new(Mutex::new(None)),
                prefetched_session: Arc::new(Mutex::new(None)),
                mini_player_active: Arc::new(AtomicBool::new(false)),
                mini_player_saved_bounds: Arc::new(Mutex::new(None)),
                pending_opened_video: Arc::new(Mutex::new(None)),
                startup_video_consumed: Arc::new(Mutex::new(false)),
            });

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Resized(_)
            | tauri::WindowEvent::Moved(_)
            | tauri::WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(state) = window.try_state::<AppState>() {
                    state.compositor.notify_window_geometry_or_screen_changed();
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if let Some(state) = window.try_state::<AppState>() {
                    if !state.allow_process_exit.load(Ordering::SeqCst) {
                        let behavior = state
                            .storage
                            .config
                            .read()
                            .settings
                            .close_behavior
                            .clone();
                        match behavior.as_str() {
                            "minimize_to_tray" => {
                                api.prevent_close();
                                hide_window_to_tray_inner(window.app_handle(), &state);
                                return;
                            }
                            "exit" => {
                                // fall through to graceful quit flush
                            }
                            _ => {
                                // "ask" (default): prompt user in UI whether to minimize to tray/Dock or quit
                                api.prevent_close();
                                let _ = window.show();
                                let _ = window.unminimize();
                                let _ = window.set_focus();
                                let _ = window.emit("request-close-confirm", ());
                                return;
                            }
                        }
                    }
                    flush_playback_blocking_before_quit(&state);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            set_player_chrome_visible,
            get_proxy_status,
            get_player_fullscreen,
            set_player_fullscreen,
            toggle_player_fullscreen,
            set_mini_player,
            toggle_mini_player,
            update_os_now_playing,
            get_mpv_telemetry,
            update_player_settings,
            get_content_filter_catalog,
            verify_content_filter_pin,
            save_content_filter_settings,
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
            fetch_library_genres,
            federated_search,
            fetch_similar_items,
            fetch_person_credits,
            fetch_collection_items,
            fetch_item_detail,
            fetch_series_seasons_episodes,
            toggle_item_played,
            toggle_item_favorite,
            fetch_trickplay_info,
            generate_timeline_thumbnail,
            start_playback,
            prefetch_next_episode,
            pick_local_video_file,
            pick_local_playlist_file,
            pick_local_media_folder,
            pick_shader_file,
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
            search_external_tmdb_candidates,
            apply_external_tmdb_match,
            cloud_sync_push,
            cloud_sync_pull,
            start_external_source_playback,
            mpv_toggle_pause,
            mpv_set_pause,
            mpv_seek,
            mpv_set_volume,
            mpv_set_speed,
            mpv_select_track,
            mpv_set_sub_delay,
            mpv_set_secondary_sub_delay,
            mpv_set_audio_delay,
            mpv_set_video_eq,
            mpv_take_screenshot,
            mpv_add_local_subtitle,
            mpv_frame_step,
            mpv_set_aspect_and_panscan,
            hide_to_tray,
            confirm_quit_app,
            reveal_in_explorer,
            open_external_url,
            check_github_update,
            download_and_apply_github_update,
            report_playback_heartbeat,
            stop_and_close_playback,
            auto_load_danmaku,
            search_danmaku_episodes,
            load_danmaku_by_episode_id,
            search_online_subtitles,
            download_and_mount_online_subtitle,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Lumina Emby Player")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            match &event {
                tauri::RunEvent::Reopen { .. } => {
                    if let Some(st) = app_handle.try_state::<AppState>() {
                        restore_window_from_tray_inner(app_handle, &st);
                    }
                    return;
                }
                tauri::RunEvent::Opened { urls } => {
                    if let Some(path_str) = urls.iter().find_map(|u| {
                        u.to_file_path().ok().and_then(|p| {
                            let s = p.display().to_string();
                            if is_supported_video_path(&s) && p.exists() {
                                Some(s)
                            } else {
                                None
                            }
                        })
                    }) {
                        let should_emit_live =
                            if let Some(st) = app_handle.try_state::<AppState>() {
                                restore_window_from_tray_inner(app_handle, &st);
                                let consumed = *st.startup_video_consumed.lock();
                                if !consumed {
                                    *st.pending_opened_video.lock() = Some(path_str.clone());
                                }
                                consumed
                            } else {
                                false
                            };
                        if should_emit_live {
                            let _ = app_handle.emit("open-local-video-request", path_str);
                        }
                    }
                    return;
                }
                _ => {}
            }
            if let tauri::RunEvent::Exit = event {
                if let Some(st) = app_handle.try_state::<AppState>() {
                    flush_playback_blocking_before_quit(&st);
                }
            }
        });
}
