mod artwork;

use crate::artwork::{
    build_bif_frame_url, build_cached_subtitle_url, build_emby_item_image_url,
    build_jellyfin_tile_url, rewrite_artwork_url, ArtworkRelayServer,
};
use lumina_core::content_filter::ContentFilterConfig;
use lumina_core::danmaku::{DanmakuComment, DanmakuEndpointAuth, DanmakuService};
use lumina_core::downloads::{DownloadManager, DownloadTask};
use lumina_core::emby::{
    extract_video_stream_display_meta, is_hls_playlist_url, normalize_server_url,
    normalize_stream_container_ext, EmbyClient, EmbyMediaItem, LibraryQueryParams,
};
use lumina_core::iptv::{IptvManager, LiveTvStatePayload};
use lumina_core::proxy::ProxyManager;
use lumina_core::scrobble::{ScrobbleMediaEvent, ScrobbleService};
use lumina_core::sources::{
    ExternalSourceManager, ExternalSourcesPayload, ScrapedMediaGroup, TmdbMatchCandidate,
};
use lumina_core::storage::{
    ClientIdentityConfig, DesktopSecretVault, EmbyServerProfile, PlayerSettings, SeriesSkipRule,
    ServerRoute, StorageManager, VaultHandle,
};
use lumina_core::subtitle::{OnlineSubtitleCandidate, SubtitleService};
use lumina_core::sync::CloudSyncService;
use lumina_core::traits::{CoreEventSink, CoreSpawner, SecretVault, TokioHandleSpawner};
use lumina_core::trickplay::{TrickplayMeta, TrickplayService};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

uniffi::setup_scaffolding!();

fn global_ffi_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("lumina-ffi-worker")
            .enable_all()
            .build()
            .expect("Failed to initialize Lumina FFI Tokio runtime")
    })
}

async fn run_on_tokio<F, T>(fut: F) -> Result<T, LuminaFfiError>
where
    F: std::future::Future<Output = Result<T, LuminaFfiError>> + Send + 'static,
    T: Send + 'static,
{
    global_ffi_runtime()
        .spawn(fut)
        .await
        .map_err(|e| LuminaFfiError::Runtime(format!("Async task join error: {e}")))?
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum LuminaFfiError {
    #[error("{0}")]
    Runtime(String),
    #[error("SecretVault error: {0}")]
    Vault(String),
}

impl From<String> for LuminaFfiError {
    fn from(value: String) -> Self {
        Self::Runtime(value)
    }
}

impl From<serde_json::Error> for LuminaFfiError {
    fn from(err: serde_json::Error) -> Self {
        Self::Runtime(err.to_string())
    }
}

impl From<uniffi::UnexpectedUniFFICallbackError> for LuminaFfiError {
    fn from(err: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Vault(err.reason)
    }
}

/// Implemented in Swift (iOS / tvOS Keychain) or Kotlin (Android / Android TV Keystore)
/// to store encrypted server tokens, WebDAV passwords, and E2E sync passphrases natively.
#[uniffi::export(with_foreign)]
pub trait FfiSecretVault: Send + Sync {
    fn seal_secret(&self, plaintext: String) -> Result<String, LuminaFfiError>;
    fn open_secret(&self, ciphertext: String) -> Result<String, LuminaFfiError>;
}

/// Implemented in Swift / Kotlin to receive asynchronous core state notifications
/// (such as background offline download progress updates).
#[uniffi::export(with_foreign)]
pub trait FfiEventListener: Send + Sync {
    fn on_event(&self, event_name: String, payload_json: String);
}

struct BridgedSecretVault(Arc<dyn FfiSecretVault>);

impl SecretVault for BridgedSecretVault {
    fn seal(&self, plaintext: &str) -> Result<String, String> {
        self.0
            .seal_secret(plaintext.to_string())
            .map_err(|e| e.to_string())
    }

    fn open(&self, ciphertext: &str) -> Result<String, String> {
        self.0
            .open_secret(ciphertext.to_string())
            .map_err(|e| e.to_string())
    }
}

struct BridgedEventSink(Option<Arc<dyn FfiEventListener>>);

impl CoreEventSink for BridgedEventSink {
    fn emit_json(&self, event: &str, payload: serde_json::Value) {
        if let Some(listener) = &self.0 {
            if let Ok(json_str) = serde_json::to_string(&payload) {
                listener.on_event(event.to_string(), json_str);
            }
        }
    }
}

// ============================================================================
// Strongly-Typed UniFFI Records for iOS / tvOS (Swift) & Android / TV (Kotlin)
// ============================================================================

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProxyStatus {
    pub mode: String,
    pub effective_proxy_url: Option<String>,
    pub summary_label: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiServerRoute {
    pub id: String,
    pub label: String,
    pub url: String,
    pub last_ping_ms: Option<u64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRoutePing {
    pub route_id: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub status_text: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiServerSummary {
    pub id: String,
    pub name: String,
    pub server_system_name: Option<String>,
    pub server_type: String,
    pub active_url: String,
    pub active_route_id: String,
    pub username: String,
    pub user_id: String,
    pub routes: Vec<FfiServerRoute>,
}

impl From<&EmbyServerProfile> for FfiServerSummary {
    fn from(p: &EmbyServerProfile) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            server_system_name: p.server_system_name.clone(),
            server_type: p.server_type.clone(),
            active_url: p.active_url(),
            active_route_id: p.active_route_id.clone(),
            username: p.username.clone(),
            user_id: p.user_id.clone(),
            routes: p
                .routes
                .iter()
                .map(|r| FfiServerRoute {
                    id: r.id.clone(),
                    label: r.label.clone(),
                    url: r.url.clone(),
                    last_ping_ms: r.last_ping_ms,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLoginRequest {
    pub name: String,
    pub primary_url: String,
    /// Optional hint: "auto" | "emby" | "jellyfin"
    pub server_type: Option<String>,
    pub username: String,
    pub password: String,
    /// "infuse" | "lumina" | "hills" | "emby_theater"
    pub client_preset: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLibraryView {
    pub id: String,
    pub name: String,
    pub collection_type: Option<String>,
    pub backdrop_url: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaCard {
    pub id: String,
    pub server_id: String,
    pub name: String,
    /// "Movie" | "Series" | "Episode" | "Season" | "BoxSet"
    pub item_type: String,
    pub year: Option<i32>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub duration_sec: f64,
    pub position_sec: f64,
    pub progress_pct: f64,
    pub is_favorite: bool,
    pub is_played: bool,
    pub badges: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiHomeSection {
    pub id: String,
    pub title: String,
    /// "backdrop" | "poster"
    pub card_shape: String,
    pub library_id: Option<String>,
    pub items: Vec<FfiMediaCard>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiHomeDashboard {
    pub hero_items: Vec<FfiMediaCard>,
    pub sections: Vec<FfiHomeSection>,
    pub libraries: Vec<FfiLibraryView>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPagedMediaCards {
    pub items: Vec<FfiMediaCard>,
    pub total_count: u32,
    pub next_start_index: u32,
    pub has_more: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaStreamTrack {
    pub index: i64,
    /// "Video" | "Audio" | "Subtitle"
    pub stream_type: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub display_title: String,
    pub is_default: bool,
    pub is_external: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaVersion {
    pub id: String,
    pub label: String,
    pub container: Option<String>,
    pub size_bytes: Option<u64>,
    pub bitrate_bps: Option<i64>,
    pub tracks: Vec<FfiMediaStreamTrack>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPersonCard {
    pub id: Option<String>,
    pub name: String,
    pub role: Option<String>,
    pub photo_url: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaDetail {
    pub card: FfiMediaCard,
    pub tagline: Option<String>,
    pub genres: Vec<String>,
    pub official_rating: Option<String>,
    pub versions: Vec<FfiMediaVersion>,
    pub cast: Vec<FfiPersonCard>,
    pub similar: Vec<FfiMediaCard>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSeasonsAndEpisodes {
    pub seasons: Vec<FfiMediaCard>,
    pub selected_season_id: Option<String>,
    pub episodes: Vec<FfiMediaCard>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLibraryQuery {
    pub server_id: String,
    pub parent_id: Option<String>,
    pub include_item_types: Option<String>,
    pub search_term: Option<String>,
    pub genre: Option<String>,
    pub years: Option<String>,
    pub name_starts_with: Option<String>,
    pub resolution: Option<String>,
    pub video_range: Option<String>,
    pub is_favorite: Option<bool>,
    pub is_played: Option<bool>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub start_index: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPlaybackStream {
    pub server_id: String,
    pub item_id: String,
    pub series_id: Option<String>,
    pub season_id: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub title: String,
    pub subtitle: Option<String>,
    pub poster_url: Option<String>,
    pub play_session_id: String,
    pub media_source_id: String,
    pub container_ext: String,
    pub video_fps: Option<f64>,
    /// "sdr" | "hdr10" | "hlg" | "dovi"
    pub video_dynamic_range: String,
    pub has_styled_or_graphical_subs: bool,
    pub direct_stream_url: String,
    /// Local 127.0.0.1 HTTP Range & 302 auth-stripping relay URL directly playable by
    /// Apple AVPlayer / MPVKit and Android Media3 (ExoPlayer).
    pub local_relay_url: String,
    /// Populated when an offline downloaded file is completed on local storage.
    pub offline_local_path: Option<String>,
    pub user_agent: String,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    pub start_position_sec: f64,
    pub duration_sec: f64,
    pub intro_start_sec: Option<f64>,
    pub intro_end_sec: Option<f64>,
    pub credits_start_sec: Option<f64>,
    pub raw_session_json: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProgressReport {
    pub server_id: String,
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub position_sec: f64,
    pub is_paused: bool,
    pub stopped: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDanmakuMatchQuery {
    pub title: String,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDanmakuItem {
    pub time_sec: f64,
    /// 1 = scrolling, 4 = bottom fixed, 5 = top fixed
    pub mode: u32,
    /// 24-bit RGB integer (e.g. 0xFFFFFF) ready for SwiftUI / Compose Canvas
    pub color_rgb: u32,
    pub text: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDanmakuMatchResult {
    pub matched: bool,
    pub matched_title: String,
    pub comments: Vec<FfiDanmakuItem>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLiveSubscriptionItem {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source_url: String,
    pub epg_url: Option<String>,
    pub channel_count: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLiveChannelItem {
    pub id: String,
    pub name: String,
    pub group: String,
    pub logo_url: Option<String>,
    pub is_favorite: bool,
    pub now_title: Option<String>,
    pub now_time_range: Option<String>,
    pub next_title: Option<String>,
    pub primary_stream_url: String,
    pub backup_stream_urls: Vec<String>,
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLiveTvState {
    pub subscriptions: Vec<FfiLiveSubscriptionItem>,
    pub groups: Vec<String>,
    pub channels: Vec<FfiLiveChannelItem>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiWebDavSourceInput {
    pub name: String,
    pub endpoint: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalSourceInput {
    pub name: String,
    /// "webdav" | "openlist" | "smb"
    pub kind: String,
    pub endpoint: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalSourceItem {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub endpoint: String,
    pub username: Option<String>,
    pub item_count: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalEpisode {
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub season_number: u32,
    pub episode_number: u32,
    pub file_size: u64,
    pub position_sec: f64,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalMediaGroup {
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    /// "movie" | "tv"
    pub media_type: String,
    pub title: String,
    pub year: Option<u32>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub badges: Vec<String>,
    pub episodes: Vec<FfiExternalEpisode>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalSourcesState {
    pub sources: Vec<FfiExternalSourceItem>,
    pub groups: Vec<FfiExternalMediaGroup>,
    pub scan_notice: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExternalPlaybackStream {
    pub group_id: String,
    pub episode_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub poster_url: Option<String>,
    pub container_ext: String,
    pub file_name: String,
    pub file_size: u64,
    pub local_relay_or_file_url: String,
    pub start_position_sec: f64,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiGlobalSearchResults {
    pub server_items: Vec<FfiMediaCard>,
    pub external_groups: Vec<FfiExternalMediaGroup>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDownloadItem {
    pub id: String,
    pub server_id: String,
    pub item_id: String,
    pub title: String,
    pub subtitle_label: Option<String>,
    pub status: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub local_file_path: String,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyncConfigInput {
    /// "webdav" | "gist" | "s3_url"
    pub provider: String,
    pub endpoint: String,
    pub username: Option<String>,
    pub gist_id: Option<String>,
    pub secret_token: Option<String>,
    pub passphrase: Option<String>,
    pub auto_sync_on_startup: bool,
    pub auto_push_on_change: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyncResult {
    pub action: String,
    pub updated_at_ms: u64,
    pub servers_merged: u32,
    pub history_merged: u32,
    pub iptv_merged: u32,
    pub sources_merged: u32,
    pub gist_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiContentFilterState {
    pub enabled: bool,
    pub default_enabled_on_sync: bool,
    pub hide_adult_content: bool,
    pub hidden_library_ids: Vec<String>,
    pub hidden_iptv_groups: Vec<String>,
    pub hidden_source_ids: Vec<String>,
    pub blocked_categories: Vec<String>,
    pub has_pin: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiContentFilterUpdate {
    pub enabled: bool,
    pub default_enabled_on_sync: bool,
    pub hide_adult_content: bool,
    pub hidden_library_ids: Vec<String>,
    pub hidden_iptv_groups: Vec<String>,
    pub hidden_source_ids: Vec<String>,
    pub blocked_categories: Vec<String>,
    pub current_pin: Option<String>,
    pub new_pin: Option<String>,
    pub clear_pin: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiFilterCatalog {
    pub libraries: Vec<FfiLibraryView>,
    pub iptv_groups: Vec<String>,
    pub external_sources: Vec<FfiExternalSourceItem>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSubtitleCandidate {
    pub id: String,
    pub source: String,
    pub name: String,
    pub language: String,
    pub format: String,
    pub download_url: Option<String>,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDownloadedSubtitle {
    pub local_path: String,
    pub local_http_url: String,
    pub format: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTrickplayManifest {
    /// "bif" | "tile_grid" | "none"
    pub kind: String,
    pub cache_key: Option<String>,
    pub timestamps_sec: Vec<f64>,
    pub server_id: Option<String>,
    pub item_id: Option<String>,
    pub media_source_id: Option<String>,
    pub width: u32,
    pub height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub thumbnail_count: u32,
    pub interval_ms: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTrickplayFrameLocation {
    pub image_url: String,
    pub is_sprite_sheet: bool,
    pub crop_x: u32,
    pub crop_y: u32,
    pub crop_width: u32,
    pub crop_height: u32,
    pub sheet_columns: u32,
    pub sheet_rows: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSeriesSkipRule {
    pub intro_skip_sec: u32,
    pub outro_skip_sec: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTmdbCandidate {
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPlayerPreferences {
    /// "zh-CN" | "zh-TW" | "en-US"
    pub ui_language: String,
    /// "auto" | "avplayer" | "mpv"
    pub apple_player_engine: String,
    pub auto_frame_rate_match: bool,
    pub skip_intro_mode: String,
    pub hold_speed_multiplier: f64,
    pub trakt_enabled: bool,
    pub trakt_client_id: Option<String>,
    pub has_trakt_token: bool,
    pub bangumi_enabled: bool,
    pub has_bangumi_token: bool,
    pub has_opensubtitles_key: bool,
    pub has_assrt_token: bool,
    pub auto_sync_on_startup: bool,
    pub auto_push_on_change: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPlayerPreferencesUpdate {
    pub ui_language: String,
    pub apple_player_engine: String,
    pub auto_frame_rate_match: bool,
    pub skip_intro_mode: String,
    pub hold_speed_multiplier: f64,
    pub trakt_enabled: bool,
    pub trakt_client_id: Option<String>,
    pub trakt_access_token: Option<String>,
    pub bangumi_enabled: bool,
    pub bangumi_access_token: Option<String>,
    pub opensubtitles_api_key: Option<String>,
    pub assrt_api_token: Option<String>,
}

#[derive(Clone)]
struct ArtworkEndpoint {
    port: u16,
    token: String,
}

impl From<&ArtworkRelayServer> for ArtworkEndpoint {
    fn from(srv: &ArtworkRelayServer) -> Self {
        Self {
            port: srv.port(),
            token: srv.token().to_string(),
        }
    }
}

fn map_content_filter_state(cfg: &ContentFilterConfig) -> FfiContentFilterState {
    FfiContentFilterState {
        enabled: cfg.enabled,
        default_enabled_on_sync: cfg.default_enabled_on_sync,
        hide_adult_content: cfg.hide_adult_content,
        hidden_library_ids: cfg.hidden_library_ids.clone(),
        hidden_iptv_groups: cfg.hidden_iptv_groups.clone(),
        hidden_source_ids: cfg.hidden_source_ids.clone(),
        blocked_categories: cfg.blocked_categories.clone(),
        has_pin: cfg.has_pin(),
    }
}

// ============================================================================
// Pure-Rust Media Normalization Helpers
// ============================================================================

fn extract_item_badges(item: &EmbyMediaItem) -> Vec<String> {
    let mut badges = Vec::new();
    let Some(src) = item.media_sources.first() else {
        return badges;
    };
    for st in &src.media_streams {
        if st.stream_type == "Video" {
            let w = st.width.unwrap_or(0);
            let h = st.height.unwrap_or(0);
            if w >= 3600 || h >= 2000 {
                push_unique(&mut badges, "4K");
            } else if w >= 1800 || h >= 1000 {
                push_unique(&mut badges, "1080P");
            }
            let vr = st.video_range.as_deref().unwrap_or("").to_ascii_uppercase();
            if st.video_do_vi_title.is_some() || vr.contains("DOVI") || vr.contains("DOLBY") {
                push_unique(&mut badges, "DoVi");
            } else if vr.contains("HDR")
                || st
                    .color_transfer
                    .as_deref()
                    .is_some_and(|ct| ct.eq_ignore_ascii_case("smpte2084"))
            {
                push_unique(&mut badges, "HDR");
            }
            if let Some(codec) = st.codec.as_deref() {
                if codec.eq_ignore_ascii_case("hevc") || codec.eq_ignore_ascii_case("h265") {
                    push_unique(&mut badges, "HEVC");
                } else if codec.eq_ignore_ascii_case("av1") {
                    push_unique(&mut badges, "AV1");
                }
            }
        } else if st.stream_type == "Audio" {
            let disp = st
                .display_title
                .as_deref()
                .unwrap_or("")
                .to_ascii_uppercase();
            if disp.contains("ATMOS") {
                push_unique(&mut badges, "Atmos");
            } else if disp.contains("TRUEHD") {
                push_unique(&mut badges, "TrueHD");
            } else if disp.contains("DTS") {
                push_unique(&mut badges, "DTS");
            }
        }
    }
    badges
}

fn push_unique(vec: &mut Vec<String>, label: &str) {
    if !vec.iter().any(|b| b == label) {
        vec.push(label.to_string());
    }
}

fn emby_item_to_card(item: &EmbyMediaItem, server_id: &str, art: &ArtworkEndpoint) -> FfiMediaCard {
    let poster_url = if let Some(tag) = item.image_tags.get("Primary") {
        Some(build_emby_item_image_url(
            art.port,
            &art.token,
            server_id,
            &item.id,
            "Primary",
            Some(tag.as_str()),
            Some(480),
        ))
    } else if item.item_type == "Episode" {
        item.series_id.as_ref().map(|sid| {
            build_emby_item_image_url(
                art.port,
                &art.token,
                server_id,
                sid,
                "Primary",
                item.series_primary_image_tag.as_deref(),
                Some(480),
            )
        })
    } else {
        None
    };

    let backdrop_url = if let Some(btag) = item.backdrop_image_tags.first() {
        Some(build_emby_item_image_url(
            art.port,
            &art.token,
            server_id,
            &item.id,
            "Backdrop",
            Some(btag.as_str()),
            Some(1280),
        ))
    } else if let Some(ttag) = item.image_tags.get("Thumb") {
        Some(build_emby_item_image_url(
            art.port,
            &art.token,
            server_id,
            &item.id,
            "Thumb",
            Some(ttag.as_str()),
            Some(960),
        ))
    } else if let Some(pid) = item.parent_backdrop_item_id.as_deref() {
        Some(build_emby_item_image_url(
            art.port,
            &art.token,
            server_id,
            pid,
            "Backdrop",
            item.parent_backdrop_image_tags.first().map(String::as_str),
            Some(1280),
        ))
    } else {
        poster_url.clone()
    };

    let total_ticks = item.run_time_ticks.unwrap_or(0).max(0);
    let pos_ticks = item.user_data.playback_position_ticks.max(0);
    let duration_sec = (total_ticks as f64) / 10_000_000.0;
    let position_sec = (pos_ticks as f64) / 10_000_000.0;
    let progress_pct = if let Some(pct) = item.user_data.played_percentage {
        pct.clamp(0.0, 100.0)
    } else if total_ticks > 0 && pos_ticks > 0 {
        ((pos_ticks as f64 / total_ticks as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    FfiMediaCard {
        id: item.id.clone(),
        server_id: server_id.to_string(),
        name: item.name.clone(),
        item_type: item.item_type.clone(),
        year: item.production_year,
        rating: item.community_rating,
        overview: item.overview.clone(),
        series_id: item.series_id.clone(),
        series_name: item.series_name.clone(),
        season_number: item.parent_index_number,
        episode_number: item.index_number,
        poster_url,
        backdrop_url,
        duration_sec,
        position_sec,
        progress_pct,
        is_favorite: item.user_data.is_favorite,
        is_played: item.user_data.played,
        badges: extract_item_badges(item),
    }
}

fn map_iptv_payload(payload: LiveTvStatePayload, art: &ArtworkEndpoint) -> FfiLiveTvState {
    let subscriptions = payload
        .subscriptions
        .into_iter()
        .map(|s| FfiLiveSubscriptionItem {
            id: s.id,
            name: s.name,
            kind: s.kind,
            source_url: s.source_url_or_path,
            epg_url: s.epg_url,
            channel_count: s.channel_count as u32,
        })
        .collect();

    let channels = payload
        .channels
        .into_iter()
        .filter_map(|c| {
            let mut sources_iter = c.sources.into_iter();
            let primary_src = sources_iter.next()?;
            let primary_stream_url = primary_src.url;
            let user_agent = primary_src.user_agent.filter(|s| !s.trim().is_empty());
            let referrer = primary_src.referrer.filter(|s| !s.trim().is_empty());
            let backup_stream_urls: Vec<String> = sources_iter.map(|s| s.url).collect();
            let logo_url = c
                .logo_url
                .as_deref()
                .and_then(|u| rewrite_artwork_url(art.port, &art.token, u));
            let (now_title, now_time_range, next_title) = match c.epg {
                Some(e) => (
                    Some(e.now_title),
                    Some(format!("{} - {}", e.now_start_label, e.now_end_label)),
                    e.next_title,
                ),
                None => (None, None, None),
            };
            Some(FfiLiveChannelItem {
                id: c.id,
                name: c.name,
                group: c.group,
                logo_url,
                is_favorite: c.is_favorite,
                now_title,
                now_time_range,
                next_title,
                primary_stream_url,
                backup_stream_urls,
                user_agent,
                referrer,
            })
        })
        .collect();

    FfiLiveTvState {
        subscriptions,
        groups: payload.groups,
        channels,
    }
}

fn map_scraped_group(g: ScrapedMediaGroup, art: &ArtworkEndpoint) -> FfiExternalMediaGroup {
    let poster_url = g
        .poster_url
        .as_deref()
        .and_then(|u| rewrite_artwork_url(art.port, &art.token, u));
    let backdrop_url = g
        .backdrop_url
        .as_deref()
        .and_then(|u| rewrite_artwork_url(art.port, &art.token, u))
        .or_else(|| poster_url.clone());

    let episodes = g
        .episodes
        .into_iter()
        .map(|e| FfiExternalEpisode {
            id: e.id,
            title: e.title,
            file_name: e.file_name,
            season_number: e.season_number,
            episode_number: e.episode_number,
            file_size: e.file_size,
            position_sec: e.position_sec,
            duration_sec: e.duration_sec,
        })
        .collect();

    FfiExternalMediaGroup {
        id: g.id,
        source_id: g.source_id,
        source_name: g.source_name,
        media_type: g.media_type,
        title: g.title,
        year: g.year,
        rating: g.rating,
        overview: g.overview,
        poster_url,
        backdrop_url,
        badges: g.badges,
        episodes,
    }
}

fn map_external_sources_payload(
    payload: ExternalSourcesPayload,
    art: &ArtworkEndpoint,
) -> FfiExternalSourcesState {
    let sources = payload
        .sources
        .into_iter()
        .map(|s| FfiExternalSourceItem {
            id: s.id,
            name: s.name,
            kind: s.kind,
            endpoint: s.endpoint,
            username: s.username,
            item_count: s.item_count as u32,
        })
        .collect();
    let groups = payload
        .groups
        .into_iter()
        .map(|g| map_scraped_group(g, art))
        .collect();
    FfiExternalSourcesState {
        sources,
        groups,
        scan_notice: payload.scan_notice,
    }
}

fn map_download_task(t: DownloadTask) -> FfiDownloadItem {
    FfiDownloadItem {
        id: t.id,
        server_id: t.server_id,
        item_id: t.item_id,
        title: t.title,
        subtitle_label: t.subtitle_label,
        status: t.status,
        downloaded_bytes: t.downloaded_bytes,
        total_bytes: t.total_bytes,
        speed_bps: t.speed_bps,
        local_file_path: t.local_file_path,
        error_msg: t.error_msg,
    }
}

fn parse_danmaku_comment(c: DanmakuComment) -> FfiDanmakuItem {
    let clean = c.color_hex.trim().trim_start_matches('#');
    let color_rgb = u32::from_str_radix(clean, 16).unwrap_or(0xFF_FF_FF) & 0x00FF_FFFF;
    FfiDanmakuItem {
        time_sec: c.time_sec,
        mode: u32::from(c.mode),
        color_rgb,
        text: c.text,
    }
}

// ============================================================================
// Primary Exported Cross-Platform Runtime Object
// ============================================================================

/// Primary thread-safe cross-platform runtime object exported to Swift (iOS/iPadOS/tvOS)
/// and Kotlin (Android/Android TV) via Mozilla UniFFI.
#[derive(uniffi::Object)]
pub struct LuminaCoreRuntime {
    storage: Arc<StorageManager>,
    proxy: Arc<ProxyManager>,
    emby: Arc<EmbyClient>,
    danmaku: Arc<DanmakuService>,
    subtitle: Arc<SubtitleService>,
    trickplay: Arc<TrickplayService>,
    scrobble: Arc<ScrobbleService>,
    downloads: Arc<DownloadManager>,
    iptv: Arc<IptvManager>,
    sources: Arc<ExternalSourceManager>,
    sync: Arc<CloudSyncService>,
    artwork: ArtworkRelayServer,
}

#[uniffi::export]
impl LuminaCoreRuntime {
    #[uniffi::constructor]
    pub fn new(
        app_data_dir: String,
        app_cache_dir: String,
        secret_vault: Option<Arc<dyn FfiSecretVault>>,
        event_listener: Option<Arc<dyn FfiEventListener>>,
    ) -> Result<Arc<Self>, LuminaFfiError> {
        let rt = global_ffi_runtime();
        let vault: Arc<dyn SecretVault> = match secret_vault {
            Some(foreign) => Arc::new(BridgedSecretVault(foreign)),
            None => Arc::new(DesktopSecretVault),
        };
        let storage = Arc::new(StorageManager::with_vault(
            PathBuf::from(app_data_dir),
            PathBuf::from(&app_cache_dir),
            vault,
        ));
        let initial_settings = storage.config.read().settings.clone();
        let spawner: Arc<dyn CoreSpawner> = Arc::new(TokioHandleSpawner(rt.handle().clone()));
        let event_sink: Arc<dyn CoreEventSink> = Arc::new(BridgedEventSink(event_listener));

        let proxy = ProxyManager::new(
            initial_settings.proxy_mode,
            initial_settings.custom_proxy_url,
            spawner.clone(),
        );
        let emby = Arc::new(EmbyClient::with_storage(proxy.clone(), storage.clone()));
        let danmaku = Arc::new(DanmakuService::new(proxy.clone()));
        let subtitle = Arc::new(SubtitleService::new(proxy.clone()));
        let trickplay = TrickplayService::new(proxy.clone(), Path::new(&app_cache_dir));
        let scrobble = ScrobbleService::new(proxy.clone());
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
        let artwork = ArtworkRelayServer::spawn(
            rt.handle(),
            storage.clone(),
            proxy.clone(),
            emby.clone(),
            trickplay.clone(),
        );

        Ok(Arc::new(Self {
            storage,
            proxy,
            emby,
            danmaku,
            subtitle,
            trickplay,
            scrobble,
            downloads,
            iptv,
            sources,
            sync,
            artwork,
        }))
    }

    pub fn core_version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    pub fn device_id(&self) -> String {
        self.storage.device_id()
    }

    pub fn proxy_relay_port(&self) -> u16 {
        self.proxy.relay_port()
    }

    pub fn artwork_relay_port(&self) -> u16 {
        self.artwork.port()
    }

    pub fn item_image_url(
        &self,
        server_id: String,
        item_id: String,
        image_type: String,
        max_width: u32,
    ) -> String {
        build_emby_item_image_url(
            self.artwork.port(),
            self.artwork.token(),
            &server_id,
            &item_id,
            &image_type,
            None,
            Some(max_width),
        )
    }

    pub fn resolve_artwork_url(&self, raw_url: String) -> Option<String> {
        rewrite_artwork_url(self.artwork.port(), self.artwork.token(), &raw_url)
    }

    pub fn get_proxy_status(&self) -> FfiProxyStatus {
        let st = self.proxy.current_status();
        FfiProxyStatus {
            mode: st.mode,
            effective_proxy_url: st.effective_proxy_url,
            summary_label: st.summary_label,
        }
    }

    pub fn set_proxy_config(&self, mode: String, custom_url: String) -> FfiProxyStatus {
        {
            let mut cfg = self.storage.config.write();
            cfg.settings.proxy_mode = mode.clone();
            cfg.settings.custom_proxy_url = custom_url.clone();
        }
        self.storage.save();
        self.proxy.update_config(mode, custom_url);
        self.get_proxy_status()
    }

    pub fn cache_size_bytes(&self) -> u64 {
        self.storage.cache_size_bytes()
    }

    pub fn clear_media_caches(&self) -> Result<u64, LuminaFfiError> {
        self.storage.clear_image_cache()?;
        self.trickplay.clear_cache();
        Ok(self.storage.cache_size_bytes() + self.trickplay.cache_size_bytes())
    }

    pub fn get_player_preferences(&self) -> FfiPlayerPreferences {
        let cfg = self.storage.config.read();
        let s = &cfg.settings;
        FfiPlayerPreferences {
            ui_language: s.ui_language.clone(),
            apple_player_engine: s.apple_player_engine.clone(),
            auto_frame_rate_match: s.auto_frame_rate_match,
            skip_intro_mode: s.skip_intro_mode.clone(),
            hold_speed_multiplier: s.hold_speed_multiplier,
            trakt_enabled: s.scrobble.trakt_enabled,
            trakt_client_id: s.scrobble.trakt_client_id.clone(),
            has_trakt_token: s
                .scrobble
                .trakt_access_token
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty()),
            bangumi_enabled: s.scrobble.bangumi_enabled,
            has_bangumi_token: s
                .scrobble
                .bangumi_access_token
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty()),
            has_opensubtitles_key: s
                .opensubtitles_api_key
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty()),
            has_assrt_token: s
                .assrt_api_token
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty()),
            auto_sync_on_startup: s.cloud_sync.auto_sync_on_startup,
            auto_push_on_change: s.cloud_sync.auto_push_on_change,
        }
    }

    pub fn update_player_preferences(&self, update: FfiPlayerPreferencesUpdate) -> FfiPlayerPreferences {
        {
            let mut cfg = self.storage.config.write();
            let s = &mut cfg.settings;
            s.ui_language = update.ui_language;
            s.apple_player_engine = update.apple_player_engine;
            s.auto_frame_rate_match = update.auto_frame_rate_match;
            s.skip_intro_mode = update.skip_intro_mode;
            if update.hold_speed_multiplier >= 1.25 && update.hold_speed_multiplier <= 4.0 {
                s.hold_speed_multiplier = update.hold_speed_multiplier;
            }
            s.scrobble.trakt_enabled = update.trakt_enabled;
            if let Some(cid) = update.trakt_client_id {
                let clean = cid.trim().to_string();
                s.scrobble.trakt_client_id = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(tok) = update.trakt_access_token {
                let clean = tok.trim().to_string();
                if !clean.is_empty() {
                    s.scrobble.trakt_access_token = Some(clean);
                }
            }
            s.scrobble.bangumi_enabled = update.bangumi_enabled;
            if let Some(tok) = update.bangumi_access_token {
                let clean = tok.trim().to_string();
                if !clean.is_empty() {
                    s.scrobble.bangumi_access_token = Some(clean);
                }
            }
            if let Some(os_key) = update.opensubtitles_api_key {
                let clean = os_key.trim().to_string();
                if !clean.is_empty() {
                    s.opensubtitles_api_key = Some(clean);
                }
            }
            if let Some(assrt_tok) = update.assrt_api_token {
                let clean = assrt_tok.trim().to_string();
                if !clean.is_empty() {
                    s.assrt_api_token = Some(clean);
                }
            }
        }
        self.storage.save();
        self.get_player_preferences()
    }

    pub fn get_series_skip_rule(&self, series_key: String) -> Option<FfiSeriesSkipRule> {
        self.storage
            .config
            .read()
            .series_skip_rules
            .get(series_key.trim())
            .map(|r| FfiSeriesSkipRule {
                intro_skip_sec: r.intro_skip_sec,
                outro_skip_sec: r.outro_skip_sec,
            })
    }

    pub fn set_series_skip_rule(
        &self,
        series_key: String,
        intro_skip_sec: u32,
        outro_skip_sec: u32,
    ) {
        let key = series_key.trim().to_string();
        if key.is_empty() {
            return;
        }
        {
            let mut cfg = self.storage.config.write();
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
        }
        self.storage.save();
    }

    pub fn trickplay_frame_location(
        &self,
        manifest: FfiTrickplayManifest,
        time_sec: f64,
    ) -> Option<FfiTrickplayFrameLocation> {
        if !time_sec.is_finite() || time_sec < 0.0 {
            return None;
        }
        match manifest.kind.as_str() {
            "bif" => {
                let cache_key = manifest.cache_key.as_deref()?;
                if manifest.timestamps_sec.is_empty() {
                    return None;
                }
                let idx = match manifest
                    .timestamps_sec
                    .binary_search_by(|ts| ts.total_cmp(&time_sec))
                {
                    Ok(exact) => exact,
                    Err(ins) => ins.saturating_sub(1),
                }
                .min(manifest.timestamps_sec.len() - 1);
                Some(FfiTrickplayFrameLocation {
                    image_url: build_bif_frame_url(
                        self.artwork.port(),
                        self.artwork.token(),
                        cache_key,
                        idx,
                    ),
                    is_sprite_sheet: false,
                    crop_x: 0,
                    crop_y: 0,
                    crop_width: 0,
                    crop_height: 0,
                    sheet_columns: 1,
                    sheet_rows: 1,
                })
            }
            "tile_grid" => {
                if manifest.interval_ms == 0
                    || manifest.tile_width == 0
                    || manifest.tile_height == 0
                    || manifest.thumbnail_count == 0
                    || manifest.width == 0
                    || manifest.height == 0
                {
                    return None;
                }
                let server_id = manifest.server_id.as_deref()?;
                let item_id = manifest.item_id.as_deref()?;
                let media_source_id = manifest.media_source_id.as_deref()?;
                let global_thumb_idx = ((time_sec * 1000.0) / f64::from(manifest.interval_ms))
                    .floor()
                    .max(0.0) as u32;
                let clamped_idx = global_thumb_idx.min(manifest.thumbnail_count - 1);
                let thumbs_per_tile = manifest.tile_width.saturating_mul(manifest.tile_height);
                if thumbs_per_tile == 0 {
                    return None;
                }
                let tile_idx = clamped_idx / thumbs_per_tile;
                let in_tile = clamped_idx % thumbs_per_tile;
                let col = in_tile % manifest.tile_width;
                let row = in_tile / manifest.tile_width;
                Some(FfiTrickplayFrameLocation {
                    image_url: build_jellyfin_tile_url(
                        self.artwork.port(),
                        self.artwork.token(),
                        server_id,
                        item_id,
                        media_source_id,
                        manifest.width,
                        tile_idx,
                    ),
                    is_sprite_sheet: true,
                    crop_x: col * manifest.width,
                    crop_y: row * manifest.height,
                    crop_width: manifest.width,
                    crop_height: manifest.height,
                    sheet_columns: manifest.tile_width,
                    sheet_rows: manifest.tile_height,
                })
            }
            _ => None,
        }
    }

    pub fn apply_manual_tmdb_match(
        &self,
        group_id: String,
        candidate: FfiTmdbCandidate,
    ) -> Result<FfiExternalSourcesState, LuminaFfiError> {
        let art = ArtworkEndpoint::from(&self.artwork);
        let payload = self.sources.apply_manual_tmdb_match(
            &group_id,
            TmdbMatchCandidate {
                tmdb_id: candidate.tmdb_id,
                media_type: candidate.media_type,
                title: candidate.title,
                original_title: candidate.original_title,
                year: candidate.year,
                overview: candidate.overview,
                rating: candidate.rating,
                poster_url: candidate.poster_url,
                backdrop_url: candidate.backdrop_url,
            },
        )?;
        Ok(map_external_sources_payload(payload, &art))
    }

    pub fn list_servers(&self) -> Vec<FfiServerSummary> {
        self.storage
            .config
            .read()
            .servers
            .iter()
            .map(FfiServerSummary::from)
            .collect()
    }

    pub fn active_server_id(&self) -> Option<String> {
        self.storage.config.read().active_server_id.clone()
    }

    pub fn switch_active_server(
        &self,
        server_id: String,
    ) -> Result<FfiServerSummary, LuminaFfiError> {
        let mut cfg = self.storage.config.write();
        let found = cfg
            .servers
            .iter()
            .find(|s| s.id == server_id)
            .cloned()
            .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
        cfg.active_server_id = Some(server_id);
        drop(cfg);
        self.storage.save();
        Ok(FfiServerSummary::from(&found))
    }

    pub fn add_server_route(
        &self,
        server_id: String,
        label: String,
        url: String,
    ) -> Result<FfiServerSummary, LuminaFfiError> {
        let clean_url = normalize_server_url(&url);
        if clean_url.is_empty() {
            return Err(LuminaFfiError::Runtime("线路地址不能为空".to_string()));
        }
        let summary = {
            let mut cfg = self.storage.config.write();
            let srv = cfg
                .servers
                .iter_mut()
                .find(|s| s.id == server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let route_id = Uuid::new_v4().to_string();
            srv.routes.push(ServerRoute {
                id: route_id,
                label: if label.trim().is_empty() {
                    format!("备用线路 {}", srv.routes.len() + 1)
                } else {
                    label.trim().to_string()
                },
                url: clean_url,
                last_ping_ms: None,
            });
            FfiServerSummary::from(&*srv)
        };
        self.storage.save();
        Ok(summary)
    }

    pub fn switch_server_route(
        &self,
        server_id: String,
        route_id: String,
    ) -> Result<FfiServerSummary, LuminaFfiError> {
        let summary = {
            let mut cfg = self.storage.config.write();
            let srv = cfg
                .servers
                .iter_mut()
                .find(|s| s.id == server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            if !srv.routes.iter().any(|r| r.id == route_id) {
                return Err(LuminaFfiError::Runtime("未找到指定线路".to_string()));
            }
            srv.active_route_id = route_id;
            FfiServerSummary::from(&*srv)
        };
        self.storage.save();
        Ok(summary)
    }

    pub fn remove_server(&self, server_id: String) -> Option<String> {
        let next = {
            let mut cfg = self.storage.config.write();
            cfg.servers.retain(|s| s.id != server_id);
            if cfg.active_server_id.as_deref() == Some(server_id.as_str()) {
                cfg.active_server_id = cfg.servers.first().map(|s| s.id.clone());
            }
            cfg.active_server_id.clone()
        };
        self.storage.save();
        next
    }

    pub fn get_settings_json(&self) -> Result<String, LuminaFfiError> {
        let mut settings = self.storage.config.read().settings.clone();
        settings.content_filter.pin_code = None;
        serde_json::to_string(&settings).map_err(LuminaFfiError::from)
    }

    pub fn update_settings_json(&self, settings_json: String) -> Result<String, LuminaFfiError> {
        let mut parsed: PlayerSettings = serde_json::from_str(&settings_json)?;
        let (proxy_changed, sanitized_out) = {
            let mut cfg = self.storage.config.write();
            if cfg.settings.content_filter.has_pin() {
                // When PIN lock is active, generic JSON updates must NEVER weaken or modify
                // `content_filter`; mutations require `update_content_filter` with verified `current_pin`.
                parsed.content_filter = cfg.settings.content_filter.clone();
            } else {
                // PIN codes may only be set/validated through `update_content_filter`.
                parsed.content_filter.pin_code = cfg.settings.content_filter.pin_code.clone();
            }
            let changed = cfg.settings.proxy_mode != parsed.proxy_mode
                || cfg.settings.custom_proxy_url != parsed.custom_proxy_url;
            cfg.settings = parsed.clone();
            let mut out = parsed.clone();
            out.content_filter.pin_code = None;
            (changed, out)
        };
        self.storage.save();
        if proxy_changed {
            self.proxy
                .update_config(parsed.proxy_mode.clone(), parsed.custom_proxy_url.clone());
        }
        serde_json::to_string(&sanitized_out).map_err(LuminaFfiError::from)
    }

    pub fn get_content_filter_state(&self) -> FfiContentFilterState {
        let cfg = self.storage.config.read();
        map_content_filter_state(&cfg.settings.content_filter)
    }

    pub fn verify_content_filter_pin(&self, pin: String) -> bool {
        let cfg = self.storage.config.read();
        cfg.settings.content_filter.verify_pin(&pin)
    }

    pub fn update_content_filter(
        &self,
        input: FfiContentFilterUpdate,
    ) -> Result<FfiContentFilterState, LuminaFfiError> {
        let clean_new_pin = input
            .new_pin
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref np) = clean_new_pin {
            if np.len() < 4 || np.len() > 8 || !np.chars().all(|c| c.is_ascii_digit()) {
                return Err(LuminaFfiError::Runtime(
                    "分类过滤管理密码需为 4 至 8 位数字".to_string(),
                ));
            }
        }

        let next_state = {
            let mut cfg = self.storage.config.write();
            let cf = &mut cfg.settings.content_filter;
            if cf.has_pin() && !cf.verify_pin(input.current_pin.as_deref().unwrap_or("")) {
                return Err(LuminaFfiError::Runtime(
                    "分类过滤管理密码错误，无法修改过滤设置".to_string(),
                ));
            }
            cf.enabled = input.enabled;
            cf.default_enabled_on_sync = input.default_enabled_on_sync;
            cf.hide_adult_content = input.hide_adult_content;
            cf.hidden_library_ids = dedup_non_empty(input.hidden_library_ids);
            cf.hidden_iptv_groups = dedup_non_empty(input.hidden_iptv_groups);
            cf.hidden_source_ids = dedup_non_empty(input.hidden_source_ids);
            cf.blocked_categories = dedup_non_empty(input.blocked_categories);
            if input.clear_pin {
                cf.pin_code = None;
            } else if let Some(np) = clean_new_pin {
                cf.pin_code = Some(np);
            }
            map_content_filter_state(cf)
        };
        self.storage.save();
        Ok(next_state)
    }

    pub fn set_tmdb_api_key(&self, api_key: Option<String>) {
        let clean = api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.storage.config.write().settings.tmdb_api_key = clean;
        self.storage.save();
    }

    pub fn configure_cloud_sync(&self, input: FfiSyncConfigInput) {
        {
            let mut cfg = self.storage.config.write();
            cfg.settings.cloud_sync.enabled = true;
            cfg.settings.cloud_sync.provider = input.provider;
            cfg.settings.cloud_sync.endpoint = input.endpoint;
            cfg.settings.cloud_sync.username = input.username;
            cfg.settings.cloud_sync.gist_id = input.gist_id;
            cfg.settings.cloud_sync.secret_token = input.secret_token;
            cfg.settings.cloud_sync.passphrase = input.passphrase;
            cfg.settings.cloud_sync.auto_sync_on_startup = input.auto_sync_on_startup;
            cfg.settings.cloud_sync.auto_push_on_change = input.auto_push_on_change;
        }
        self.storage.save();
    }

    pub fn get_iptv_state(&self) -> FfiLiveTvState {
        let art = ArtworkEndpoint::from(&self.artwork);
        map_iptv_payload(self.iptv.get_state_payload(), &art)
    }

    pub fn get_iptv_state_json(&self) -> Result<String, LuminaFfiError> {
        serde_json::to_string(&self.iptv.get_state_payload()).map_err(LuminaFfiError::from)
    }

    pub fn remove_iptv_subscription(&self, subscription_id: String) -> FfiLiveTvState {
        let art = ArtworkEndpoint::from(&self.artwork);
        map_iptv_payload(
            self.iptv.remove_subscription(&subscription_id),
            &art,
        )
    }

    pub fn toggle_iptv_favorite(&self, channel_id: String) -> FfiLiveTvState {
        let art = ArtworkEndpoint::from(&self.artwork);
        map_iptv_payload(
            self.iptv.toggle_favorite_channel(&channel_id),
            &art,
        )
    }

    pub fn get_external_sources(&self) -> FfiExternalSourcesState {
        let art = ArtworkEndpoint::from(&self.artwork);
        map_external_sources_payload(self.sources.get_payload(), &art)
    }

    pub fn get_external_sources_json(&self) -> Result<String, LuminaFfiError> {
        serde_json::to_string(&self.sources.get_payload()).map_err(LuminaFfiError::from)
    }

    pub fn remove_external_source(&self, source_id: String) -> FfiExternalSourcesState {
        let art = ArtworkEndpoint::from(&self.artwork);
        map_external_sources_payload(self.sources.remove_source(&source_id), &art)
    }

    pub fn resolve_external_playback_stream(
        &self,
        group_id: String,
        episode_id: Option<String>,
        resume_position: bool,
    ) -> Result<FfiExternalPlaybackStream, LuminaFfiError> {
        let (kind, group, episode) = self
            .sources
            .find_episode_for_playback(&group_id, episode_id.as_deref())
            .ok_or_else(|| LuminaFfiError::Runtime("未找到目标外部媒体条目".to_string()))?;

        let start_position_sec = if !resume_position
            || (episode.duration_sec > 30.0 && episode.position_sec >= episode.duration_sec * 0.94)
        {
            0.0
        } else {
            episode.position_sec.max(0.0)
        };

        let ext_str = Path::new(&episode.file_name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mkv")
            .to_ascii_lowercase();

        let local_relay_or_file_url = if kind == "webdav" {
            let auth_hdr = self.sources.get_source_basic_auth_header(&group.source_id);
            self.proxy.register_authenticated_stream(
                episode.stream_target.clone(),
                "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)".to_string(),
                auth_hdr,
                Some(&ext_str),
            )
        } else {
            episode.stream_target.clone()
        };

        let subtitle = if group.media_type == "tv" {
            Some(format!(
                "S{:02}E{:02} · {}",
                episode.season_number, episode.episode_number, episode.title
            ))
        } else {
            Some(group.source_name.clone())
        };
        let poster_url = group
            .poster_url
            .as_deref()
            .and_then(|u| rewrite_artwork_url(self.artwork.port(), self.artwork.token(), u));

        Ok(FfiExternalPlaybackStream {
            group_id: group.id,
            episode_id: episode.id,
            title: group.title,
            subtitle,
            poster_url,
            container_ext: ext_str,
            file_name: episode.file_name,
            file_size: episode.file_size,
            local_relay_or_file_url,
            start_position_sec,
            duration_sec: episode.duration_sec,
        })
    }

    pub fn report_external_watch_progress(
        &self,
        group_id: String,
        episode_id: String,
        position_sec: f64,
        duration_sec: f64,
    ) {
        self.sources
            .update_watch_progress(&group_id, &episode_id, position_sec, duration_sec);
    }

    pub fn list_downloads(&self) -> Vec<FfiDownloadItem> {
        self.downloads
            .list_tasks()
            .into_iter()
            .map(map_download_task)
            .collect()
    }

    pub fn pause_download(&self, task_id: String) -> Vec<FfiDownloadItem> {
        self.downloads
            .pause_task(&task_id)
            .into_iter()
            .map(map_download_task)
            .collect()
    }

    pub fn resume_download(&self, task_id: String) -> Vec<FfiDownloadItem> {
        self.downloads
            .resume_task(&task_id)
            .into_iter()
            .map(map_download_task)
            .collect()
    }

    pub fn delete_download(&self, task_id: String) -> Vec<FfiDownloadItem> {
        self.downloads
            .delete_task(&task_id)
            .into_iter()
            .map(map_download_task)
            .collect()
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl LuminaCoreRuntime {
    pub async fn login_server(
        &self,
        req: FfiLoginRequest,
    ) -> Result<FfiServerSummary, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let device_id = storage.device_id();
            let clean_primary = normalize_server_url(&req.primary_url);
            let identity = ClientIdentityConfig {
                preset: req.client_preset.unwrap_or_else(|| "infuse".to_string()),
                ..Default::default()
            };
            let auth = emby
                .authenticate_by_name(
                    &clean_primary,
                    &req.username,
                    &req.password,
                    &device_id,
                    &identity,
                    req.server_type.as_deref(),
                )
                .await?;
            let encrypted_token = storage.seal_secret(&auth.access_token)?;
            let route_id = Uuid::new_v4().to_string();
            let display_name = if req.name.trim().is_empty() {
                auth.server_name
                    .clone()
                    .unwrap_or_else(|| "Lumina Media Server".to_string())
            } else {
                req.name.trim().to_string()
            };
            let profile = EmbyServerProfile {
                id: Uuid::new_v4().to_string(),
                name: display_name,
                server_system_name: auth.server_name,
                server_type: auth.detected_server_type,
                routes: vec![ServerRoute {
                    id: route_id.clone(),
                    label: "主线路".to_string(),
                    url: clean_primary,
                    last_ping_ms: None,
                }],
                active_route_id: route_id,
                username: auth.username,
                user_id: auth.user_id,
                encrypted_token,
                identity,
                vault_override: Some(VaultHandle(storage.vault.clone())),
            };
            let saved = storage.upsert_server_profile(profile);
            Ok(FfiServerSummary::from(&saved))
        })
        .await
    }

    pub async fn fetch_content_filter_catalog(
        &self,
        server_id: Option<String>,
    ) -> Result<FfiFilterCatalog, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let iptv = self.iptv.clone();
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);

        run_on_tokio(async move {
            let resolved_sid = server_id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| storage.config.read().active_server_id.clone());

            let mut libraries = Vec::new();
            if let Some(sid) = resolved_sid {
                if let Some(srv) = storage.get_server(&sid) {
                    let dev = storage.device_id();
                    if let Ok(views) = emby.get_views_raw(&srv, &dev).await {
                        libraries = views
                            .into_iter()
                            .map(|lib| {
                                let backdrop_url = lib.image_tags.get("Primary").map(|tag| {
                                    build_emby_item_image_url(
                                        art.port,
                                        &art.token,
                                        &sid,
                                        &lib.id,
                                        "Primary",
                                        Some(tag.as_str()),
                                        Some(640),
                                    )
                                });
                                FfiLibraryView {
                                    id: lib.id,
                                    name: lib.name,
                                    collection_type: lib.collection_type,
                                    backdrop_url,
                                }
                            })
                            .collect();
                    }
                }
            }

            let iptv_groups = iptv.list_all_raw_groups();
            let external_sources = sources
                .list_all_raw_sources()
                .into_iter()
                .map(|s| FfiExternalSourceItem {
                    id: s.id,
                    name: s.name,
                    kind: s.kind,
                    endpoint: s.endpoint,
                    username: s.username,
                    item_count: s.item_count as u32,
                })
                .collect();

            Ok(FfiFilterCatalog {
                libraries,
                iptv_groups,
                external_sources,
            })
        })
        .await
    }

    pub async fn ping_server_routes(
        &self,
        server_id: String,
    ) -> Result<Vec<FfiRoutePing>, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let results = emby
                .ping_routes(&srv.routes, &srv.server_type, &dev, &srv.identity)
                .await;
            {
                let mut cfg = storage.config.write();
                if let Some(target_srv) = cfg.servers.iter_mut().find(|s| s.id == server_id) {
                    for r in &mut target_srv.routes {
                        if let Some(p) = results.iter().find(|p| p.route_id == r.id) {
                            r.last_ping_ms = p.latency_ms;
                        }
                    }
                }
            }
            storage.save();
            Ok(results
                .into_iter()
                .map(|r| FfiRoutePing {
                    route_id: r.route_id,
                    reachable: r.reachable,
                    latency_ms: r.latency_ms,
                    status_text: r.status_text,
                })
                .collect())
        })
        .await
    }

    pub async fn fetch_home_dashboard(
        &self,
        server_id: String,
    ) -> Result<FfiHomeDashboard, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let data = emby.get_home_dashboard(&srv, &dev).await?;

            let hero_items = data
                .hero_items
                .iter()
                .map(|i| emby_item_to_card(i, &server_id, &art))
                .collect();
            let sections = data
                .sections
                .into_iter()
                .map(|s| FfiHomeSection {
                    id: s.id,
                    title: s.title,
                    card_shape: s.card_shape,
                    library_id: s.library_id,
                    items: s
                        .items
                        .iter()
                        .map(|i| emby_item_to_card(i, &server_id, &art))
                        .collect(),
                })
                .collect();
            let libraries = data
                .libraries
                .iter()
                .map(|lib| {
                    let backdrop_url = lib.image_tags.get("Primary").map(|tag| {
                        build_emby_item_image_url(
                            art.port,
                            &art.token,
                            &server_id,
                            &lib.id,
                            "Primary",
                            Some(tag.as_str()),
                            Some(640),
                        )
                    });
                    FfiLibraryView {
                        id: lib.id.clone(),
                        name: lib.name.clone(),
                        collection_type: lib.collection_type.clone(),
                        backdrop_url,
                    }
                })
                .collect();

            Ok(FfiHomeDashboard {
                hero_items,
                sections,
                libraries,
            })
        })
        .await
    }

    pub async fn fetch_home_dashboard_json(
        &self,
        server_id: String,
    ) -> Result<String, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let data = emby.get_home_dashboard(&srv, &dev).await?;
            serde_json::to_string(&data).map_err(LuminaFfiError::from)
        })
        .await
    }

    pub async fn query_library_items(
        &self,
        query: FfiLibraryQuery,
    ) -> Result<FfiPagedMediaCards, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&query.server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let params = LibraryQueryParams {
                parent_id: query.parent_id,
                include_item_types: query.include_item_types,
                sort_by: query.sort_by.or_else(|| Some("DateCreated,SortName".to_string())),
                sort_order: query.sort_order.or_else(|| Some("Descending".to_string())),
                search_term: query.search_term,
                is_favorite: query.is_favorite,
                is_played: query.is_played,
                genre: query.genre,
                years: query.years,
                name_starts_with: query.name_starts_with,
                resolution: query.resolution,
                video_range: query.video_range,
                start_index: query.start_index as usize,
                limit: query.limit.clamp(1, 200) as usize,
            };
            let env = emby.query_items(&srv, &dev, &params).await?;
            let items: Vec<FfiMediaCard> = env
                .items
                .iter()
                .map(|i| emby_item_to_card(i, &query.server_id, &art))
                .collect();
            let has_more = env.next_start_index.is_some();
            let next_start_index = env
                .next_start_index
                .map(|idx| idx as u32)
                .unwrap_or_else(|| query.start_index.saturating_add(items.len() as u32));
            Ok(FfiPagedMediaCards {
                items,
                total_count: env.total_record_count as u32,
                next_start_index,
                has_more,
            })
        })
        .await
    }

    pub async fn query_library_items_json(
        &self,
        query: FfiLibraryQuery,
    ) -> Result<String, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&query.server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let params = LibraryQueryParams {
                parent_id: query.parent_id,
                include_item_types: query.include_item_types,
                sort_by: query.sort_by.or_else(|| Some("SortName".to_string())),
                sort_order: query.sort_order.or_else(|| Some("Ascending".to_string())),
                search_term: query.search_term,
                is_favorite: query.is_favorite,
                is_played: query.is_played,
                genre: query.genre,
                years: query.years,
                name_starts_with: query.name_starts_with,
                resolution: query.resolution,
                video_range: query.video_range,
                start_index: query.start_index as usize,
                limit: query.limit.clamp(1, 200) as usize,
            };
            let env = emby.query_items(&srv, &dev, &params).await?;
            serde_json::to_string(&env).map_err(LuminaFfiError::from)
        })
        .await
    }

    pub async fn global_search(
        &self,
        keyword: String,
        limit_per_source: u32,
    ) -> Result<FfiGlobalSearchResults, LuminaFfiError> {
        let kw = keyword.trim().to_string();
        if kw.is_empty() {
            return Ok(FfiGlobalSearchResults {
                server_items: Vec::new(),
                external_groups: Vec::new(),
            });
        }
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        let cap = limit_per_source.clamp(4, 50) as usize;

        run_on_tokio(async move {
            let dev = storage.device_id();
            let server_ids: Vec<String> = storage
                .config
                .read()
                .servers
                .iter()
                .map(|s| s.id.clone())
                .collect();

            let mut tasks = Vec::new();
            for sid in server_ids {
                if let Some(srv) = storage.get_server(&sid) {
                    let emby_cl = emby.clone();
                    let dev_cl = dev.clone();
                    let kw_cl = kw.clone();
                    tasks.push(tokio::spawn(async move {
                        let params = LibraryQueryParams {
                            include_item_types: Some("Movie,Series,Episode".to_string()),
                            sort_by: Some("SortName".to_string()),
                            sort_order: Some("Ascending".to_string()),
                            search_term: Some(kw_cl),
                            limit: cap,
                            ..Default::default()
                        };
                        emby_cl
                            .query_items(&srv, &dev_cl, &params)
                            .await
                            .ok()
                            .map(|env| (sid, env.items))
                    }));
                }
            }

            let mut server_items = Vec::new();
            for t in tasks {
                if let Ok(Some((sid, items))) = t.await {
                    for item in &items {
                        server_items.push(emby_item_to_card(item, &sid, &art));
                    }
                }
            }

            let external_groups = sources
                .search_groups(&kw, cap)
                .into_iter()
                .map(|g| map_scraped_group(g, &art))
                .collect();

            Ok(FfiGlobalSearchResults {
                server_items,
                external_groups,
            })
        })
        .await
    }

    pub async fn fetch_media_detail(
        &self,
        server_id: String,
        item_id: String,
    ) -> Result<FfiMediaDetail, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let (item_res, sim_res) = tokio::join!(
                emby.get_item_detail(&srv, &dev, &item_id),
                emby.get_similar_items(&srv, &dev, &item_id, 12),
            );
            let item = item_res?;
            let similar_raw = sim_res.unwrap_or_default();

            let card = emby_item_to_card(&item, &server_id, &art);
            let tagline = item
                .taglines
                .as_ref()
                .and_then(|t| t.first())
                .cloned()
                .filter(|s| !s.trim().is_empty());
            let genres = item.genres.clone().unwrap_or_default();
            let versions = item
                .media_sources
                .iter()
                .map(|ms| {
                    let tracks = ms
                        .media_streams
                        .iter()
                        .map(|st| FfiMediaStreamTrack {
                            index: st.index,
                            stream_type: st.stream_type.clone(),
                            codec: st.codec.clone(),
                            language: st.language.clone(),
                            display_title: st
                                .display_title
                                .clone()
                                .or_else(|| st.title.clone())
                                .or_else(|| st.language.clone())
                                .unwrap_or_else(|| format!("Track #{}", st.index)),
                            is_default: st.is_default,
                            is_external: st.is_external,
                        })
                        .collect();
                    FfiMediaVersion {
                        id: ms.id.clone(),
                        label: ms
                            .name
                            .clone()
                            .or_else(|| ms.container.clone())
                            .unwrap_or_else(|| "默认片源".to_string()),
                        container: ms.container.clone(),
                        size_bytes: ms.size,
                        bitrate_bps: ms.bitrate,
                        tracks,
                    }
                })
                .collect();

            let cast = item
                .people
                .iter()
                .take(18)
                .map(|p| {
                    let photo_url = p.id.as_deref().and_then(|pid| {
                        p.primary_image_tag.as_deref().map(|tag| {
                            build_emby_item_image_url(
                                art.port,
                                &art.token,
                                &server_id,
                                pid,
                                "Primary",
                                Some(tag),
                                Some(240),
                            )
                        })
                    });
                    FfiPersonCard {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        role: p.role.clone(),
                        photo_url,
                    }
                })
                .collect();

            let similar = similar_raw
                .iter()
                .map(|s| emby_item_to_card(s, &server_id, &art))
                .collect();

            Ok(FfiMediaDetail {
                card,
                tagline,
                genres,
                official_rating: item.official_rating,
                versions,
                cast,
                similar,
            })
        })
        .await
    }

    pub async fn fetch_item_detail_json(
        &self,
        server_id: String,
        item_id: String,
    ) -> Result<String, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let item = emby.get_item_detail(&srv, &dev, &item_id).await?;
            serde_json::to_string(&item).map_err(LuminaFfiError::from)
        })
        .await
    }

    pub async fn fetch_seasons_and_episodes(
        &self,
        server_id: String,
        series_id: String,
        season_id: Option<String>,
    ) -> Result<FfiSeasonsAndEpisodes, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let seasons_raw = emby.get_seasons(&srv, &dev, &series_id).await?;
            let selected_season_id = season_id
                .filter(|s| !s.is_empty())
                .or_else(|| seasons_raw.first().map(|s| s.id.clone()));
            let episodes_raw = emby
                .get_episodes(&srv, &dev, &series_id, selected_season_id.as_deref())
                .await?;
            Ok(FfiSeasonsAndEpisodes {
                seasons: seasons_raw
                    .iter()
                    .map(|s| emby_item_to_card(s, &server_id, &art))
                    .collect(),
                selected_season_id,
                episodes: episodes_raw
                    .iter()
                    .map(|e| emby_item_to_card(e, &server_id, &art))
                    .collect(),
            })
        })
        .await
    }

    pub async fn fetch_seasons_and_episodes_json(
        &self,
        server_id: String,
        series_id: String,
        season_id: Option<String>,
    ) -> Result<String, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let seasons = emby.get_seasons(&srv, &dev, &series_id).await?;
            let target_season = season_id
                .filter(|s| !s.is_empty())
                .or_else(|| seasons.first().map(|s| s.id.clone()));
            let episodes = emby
                .get_episodes(&srv, &dev, &series_id, target_season.as_deref())
                .await?;
            serde_json::to_string(&serde_json::json!({
                "seasons": seasons,
                "episodes": episodes,
            }))
            .map_err(LuminaFfiError::from)
        })
        .await
    }

    pub async fn set_item_favorite(
        &self,
        server_id: String,
        item_id: String,
        favorite: bool,
    ) -> Result<(), LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            emby.set_favorite_status(&srv, &dev, &item_id, favorite)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn set_item_played(
        &self,
        server_id: String,
        item_id: String,
        played: bool,
    ) -> Result<(), LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            emby.set_played_status(&srv, &dev, &item_id, played).await?;
            Ok(())
        })
        .await
    }

    pub async fn resolve_playback_stream(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
        resume_position: bool,
    ) -> Result<FfiPlaybackStream, LuminaFfiError> {
        self.resolve_playback_stream_inner(
            server_id,
            item_id,
            media_source_id,
            resume_position,
            false,
        )
        .await
    }

    /// Apple `AVPlayer` container-aware playback resolver: DirectPlays native `.mp4`/`.m4v`/`.mov`/`.m3u8`
    /// via the 127.0.0.1 Range/302 relay, and negotiates lossless `AllowVideoStreamCopy: true` fMP4 HLS
    /// remuxing from Emby / Jellyfin when the container is `.mkv`/`.avi`/`.webm`.
    pub async fn resolve_avplayer_playback_stream(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
        resume_position: bool,
    ) -> Result<FfiPlaybackStream, LuminaFfiError> {
        self.resolve_playback_stream_inner(
            server_id,
            item_id,
            media_source_id,
            resume_position,
            true,
        )
        .await
    }

    pub async fn report_playback_progress(
        &self,
        report: FfiProgressReport,
    ) -> Result<(), LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let downloads = self.downloads.clone();
        let sync = self.sync.clone();
        let scrobble = self.scrobble.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&report.server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            if report.stopped {
                let res = emby
                    .report_stopped(
                        &srv,
                        &dev,
                        &report.item_id,
                        &report.media_source_id,
                        &report.play_session_id,
                        report.position_sec,
                    )
                    .await;
                downloads.record_local_and_queue_sync(
                    &report.server_id,
                    &report.item_id,
                    &report.media_source_id,
                    report.position_sec,
                    res.is_err(),
                );
                sync.trigger_auto_push_debounced();
                let scrobble_cfg = storage.config.read().settings.scrobble.clone();
                if scrobble_cfg.has_any_active_target() {
                    if let Ok(item) = emby.get_item_detail(&srv, &dev, &report.item_id).await {
                        let dur_sec = (item.run_time_ticks.unwrap_or(0).max(0) as f64) / 10_000_000.0;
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
                            position_sec: report.position_sec,
                            duration_sec: dur_sec,
                            completed_override: false,
                        };
                        let _ = scrobble.scrobble_if_eligible(&scrobble_cfg, &ev).await;
                    }
                }
            } else {
                emby.report_progress(
                    &srv,
                    &dev,
                    &report.item_id,
                    &report.media_source_id,
                    &report.play_session_id,
                    report.position_sec,
                    report.is_paused,
                    "TimeUpdate",
                )
                .await?;
            }
            Ok(())
        })
        .await
    }

    pub async fn auto_match_danmaku(
        &self,
        query: FfiDanmakuMatchQuery,
    ) -> Result<FfiDanmakuMatchResult, LuminaFfiError> {
        let storage = self.storage.clone();
        let danmaku = self.danmaku.clone();
        run_on_tokio(async move {
            let auth = DanmakuEndpointAuth::from_settings(&storage.config.read().settings);
            let res = danmaku
                .auto_match_and_load(
                    &query.title,
                    query.season_number,
                    query.episode_number,
                    query.file_name.as_deref(),
                    query.file_size,
                    None,
                    None,
                    &auth,
                )
                .await?;
            let mut comments: Vec<FfiDanmakuItem> = res
                .comments
                .into_iter()
                .map(parse_danmaku_comment)
                .collect();
            comments.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
            Ok(FfiDanmakuMatchResult {
                matched: res.matched,
                matched_title: res.matched_title,
                comments,
            })
        })
        .await
    }

    pub async fn auto_match_danmaku_json(
        &self,
        query: FfiDanmakuMatchQuery,
    ) -> Result<String, LuminaFfiError> {
        let storage = self.storage.clone();
        let danmaku = self.danmaku.clone();
        run_on_tokio(async move {
            let auth = DanmakuEndpointAuth::from_settings(&storage.config.read().settings);
            let res = danmaku
                .auto_match_and_load(
                    &query.title,
                    query.season_number,
                    query.episode_number,
                    query.file_name.as_deref(),
                    query.file_size,
                    None,
                    None,
                    &auth,
                )
                .await?;
            serde_json::to_string(&res).map_err(LuminaFfiError::from)
        })
        .await
    }

    pub async fn add_iptv_subscription(
        &self,
        name: String,
        url: String,
        epg_url: Option<String>,
    ) -> Result<FfiLiveTvState, LuminaFfiError> {
        let iptv = self.iptv.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let payload = iptv
                .add_or_refresh_subscription(None, name, "url".to_string(), url, epg_url)
                .await?;
            Ok(map_iptv_payload(payload, &art))
        })
        .await
    }

    pub async fn refresh_iptv_epg(&self) -> Result<FfiLiveTvState, LuminaFfiError> {
        let iptv = self.iptv.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let payload = iptv.refresh_all_epg().await;
            Ok(map_iptv_payload(payload, &art))
        })
        .await
    }

    pub async fn add_webdav_source(
        &self,
        input: FfiWebDavSourceInput,
    ) -> Result<FfiExternalSourcesState, LuminaFfiError> {
        self.add_external_source(FfiExternalSourceInput {
            name: input.name,
            kind: "webdav".to_string(),
            endpoint: input.endpoint,
            username: input.username,
            password: input.password,
        })
        .await
    }

    pub async fn add_external_source(
        &self,
        input: FfiExternalSourceInput,
    ) -> Result<FfiExternalSourcesState, LuminaFfiError> {
        let sources = self.sources.clone();
        let sync = self.sync.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let clean_kind = match input.kind.trim().to_ascii_lowercase().as_str() {
                "openlist" | "alist" => "openlist".to_string(),
                "smb" | "cifs" => "smb".to_string(),
                "local_or_smb" => "local_or_smb".to_string(),
                _ => "webdav".to_string(),
            };
            let payload = sources
                .add_and_scan_source(
                    input.name,
                    clean_kind,
                    input.endpoint,
                    input.username,
                    input.password,
                )
                .await?;
            sync.trigger_auto_push_debounced();
            Ok(map_external_sources_payload(payload, &art))
        })
        .await
    }

    pub async fn resolve_external_playback_async(
        &self,
        group_id: String,
        episode_id: Option<String>,
        resume_position: bool,
    ) -> Result<FfiExternalPlaybackStream, LuminaFfiError> {
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let resolved = sources
                .resolve_external_playback(&group_id, episode_id.as_deref())
                .await?;
            let start_position_sec = if resume_position {
                resolved.start_position_sec
            } else {
                0.0
            };
            let ext_str = Path::new(&resolved.episode.file_name)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("mkv")
                .to_ascii_lowercase();
            let subtitle = if resolved.group.media_type == "tv" {
                Some(format!(
                    "S{:02}E{:02} · {}",
                    resolved.episode.season_number,
                    resolved.episode.episode_number,
                    resolved.episode.title
                ))
            } else {
                Some(resolved.group.source_name.clone())
            };
            let poster_url = resolved
                .group
                .poster_url
                .as_deref()
                .and_then(|u| rewrite_artwork_url(art.port, &art.token, u));

            Ok(FfiExternalPlaybackStream {
                group_id: resolved.group.id,
                episode_id: resolved.episode.id,
                title: resolved.group.title,
                subtitle,
                poster_url,
                container_ext: ext_str,
                file_name: resolved.episode.file_name,
                file_size: resolved.episode.file_size,
                local_relay_or_file_url: resolved.playback_url_or_path,
                start_position_sec,
                duration_sec: resolved.episode.duration_sec,
            })
        })
        .await
    }

    pub async fn report_external_playback_stopped(
        &self,
        group_id: String,
        episode_id: String,
        position_sec: f64,
        duration_sec: f64,
    ) {
        let sources = self.sources.clone();
        let storage = self.storage.clone();
        let sync = self.sync.clone();
        let scrobble = self.scrobble.clone();
        let _ = run_on_tokio(async move {
            sources.update_watch_progress(&group_id, &episode_id, position_sec, duration_sec);
            sync.trigger_auto_push_debounced();
            let scrobble_cfg = storage.config.read().settings.scrobble.clone();
            if scrobble_cfg.has_any_active_target() {
                if let Some((_, grp, ep)) =
                    sources.find_episode_for_playback(&group_id, Some(&episode_id))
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
                        position_sec,
                        duration_sec,
                        completed_override: false,
                    };
                    let _ = scrobble.scrobble_if_eligible(&scrobble_cfg, &ev).await;
                }
            }
            Ok(())
        })
        .await;
    }

    pub async fn search_tmdb_candidates(
        &self,
        media_type: String,
        query: String,
        year: Option<u32>,
    ) -> Result<Vec<FfiTmdbCandidate>, LuminaFfiError> {
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let list = sources
                .search_tmdb_candidates(&media_type, &query, year)
                .await?;
            Ok(list
                .into_iter()
                .map(|c| FfiTmdbCandidate {
                    tmdb_id: c.tmdb_id,
                    media_type: c.media_type,
                    title: c.title,
                    original_title: c.original_title,
                    year: c.year,
                    overview: c.overview,
                    rating: c.rating,
                    poster_url: c
                        .poster_url
                        .as_deref()
                        .and_then(|u| rewrite_artwork_url(art.port, &art.token, u)),
                    backdrop_url: c
                        .backdrop_url
                        .as_deref()
                        .and_then(|u| rewrite_artwork_url(art.port, &art.token, u)),
                })
                .collect())
        })
        .await
    }

    pub async fn fetch_library_genres(
        &self,
        server_id: String,
        parent_id: Option<String>,
    ) -> Result<Vec<String>, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let genres = emby
                .get_library_genres(&srv, &dev, parent_id.as_deref())
                .await?;
            Ok(genres)
        })
        .await
    }

    pub async fn fetch_person_credits(
        &self,
        server_id: String,
        person_id: String,
    ) -> Result<Vec<FfiMediaCard>, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let items = emby.get_person_credits(&srv, &dev, &person_id).await?;
            Ok(items
                .iter()
                .map(|i| emby_item_to_card(i, &server_id, &art))
                .collect())
        })
        .await
    }

    pub async fn fetch_collection_items(
        &self,
        server_id: String,
        collection_id: String,
    ) -> Result<Vec<FfiMediaCard>, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let items = emby
                .get_collection_items(&srv, &dev, &collection_id)
                .await?;
            Ok(items
                .iter()
                .map(|i| emby_item_to_card(i, &server_id, &art))
                .collect())
        })
        .await
    }

    pub async fn resolve_trickplay_manifest(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: String,
    ) -> FfiTrickplayManifest {
        let storage = self.storage.clone();
        let trickplay = self.trickplay.clone();
        let res = run_on_tokio(async move {
            let Some(srv) = storage.get_server(&server_id) else {
                return Ok(TrickplayMeta::None);
            };
            let dev = storage.device_id();
            Ok(trickplay
                .resolve_trickplay(&srv, &dev, &item_id, &media_source_id)
                .await)
        })
        .await
        .unwrap_or(TrickplayMeta::None);

        match res {
            TrickplayMeta::Bif {
                cache_key,
                timestamps_sec,
                ..
            } => FfiTrickplayManifest {
                kind: "bif".to_string(),
                cache_key: Some(cache_key),
                timestamps_sec,
                server_id: None,
                item_id: None,
                media_source_id: None,
                width: 320,
                height: 180,
                tile_width: 1,
                tile_height: 1,
                thumbnail_count: 0,
                interval_ms: 0,
            },
            TrickplayMeta::TileGrid {
                server_id,
                item_id,
                media_source_id,
                width,
                height,
                tile_width,
                tile_height,
                thumbnail_count,
                interval_ms,
            } => FfiTrickplayManifest {
                kind: "tile_grid".to_string(),
                cache_key: None,
                timestamps_sec: Vec::new(),
                server_id: Some(server_id),
                item_id: Some(item_id),
                media_source_id: Some(media_source_id),
                width,
                height,
                tile_width,
                tile_height,
                thumbnail_count,
                interval_ms,
            },
            TrickplayMeta::None => FfiTrickplayManifest {
                kind: "none".to_string(),
                cache_key: None,
                timestamps_sec: Vec::new(),
                server_id: None,
                item_id: None,
                media_source_id: None,
                width: 0,
                height: 0,
                tile_width: 0,
                tile_height: 0,
                thumbnail_count: 0,
                interval_ms: 0,
            },
        }
    }

    pub async fn search_online_subtitles(
        &self,
        server_id: Option<String>,
        item_id: String,
        title: String,
        stream_url: Option<String>,
        file_size: Option<u64>,
    ) -> Result<Vec<FfiSubtitleCandidate>, LuminaFfiError> {
        let storage = self.storage.clone();
        let subtitle = self.subtitle.clone();
        run_on_tokio(async move {
            let srv = server_id.as_deref().and_then(|sid| storage.get_server(sid));
            let settings = storage.config.read().settings.clone();
            let list = subtitle
                .search_online_subtitles(
                    srv.as_ref(),
                    &item_id,
                    &title,
                    stream_url.as_deref(),
                    file_size,
                    &settings,
                )
                .await?;
            Ok(list
                .into_iter()
                .map(|c| FfiSubtitleCandidate {
                    id: c.id,
                    source: c.source,
                    name: c.name,
                    language: c.language,
                    format: c.format,
                    download_url: c.download_url,
                    score: c.score,
                })
                .collect())
        })
        .await
    }

    pub async fn download_online_subtitle(
        &self,
        server_id: Option<String>,
        candidate: FfiSubtitleCandidate,
    ) -> Result<FfiDownloadedSubtitle, LuminaFfiError> {
        let storage = self.storage.clone();
        let subtitle = self.subtitle.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = server_id.as_deref().and_then(|sid| storage.get_server(sid));
            let settings = storage.config.read().settings.clone();
            let core_cand = OnlineSubtitleCandidate {
                id: candidate.id,
                source: candidate.source,
                name: candidate.name,
                language: candidate.language,
                format: candidate.format.clone(),
                download_url: candidate.download_url,
                score: candidate.score,
            };
            let saved_path = subtitle
                .download_online_subtitle(
                    srv.as_ref(),
                    &core_cand,
                    &settings,
                    &storage.sub_cache_dir,
                )
                .await?;
            let fname = saved_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("sub.srt");
            let ext = saved_path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or(&candidate.format)
                .to_ascii_lowercase();
            Ok(FfiDownloadedSubtitle {
                local_path: saved_path.display().to_string(),
                local_http_url: build_cached_subtitle_url(art.port, &art.token, fname),
                format: ext,
            })
        })
        .await
    }

    pub async fn fetch_emby_external_subtitle(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: String,
        stream_index: i64,
        codec: String,
    ) -> Result<FfiDownloadedSubtitle, LuminaFfiError> {
        let storage = self.storage.clone();
        let subtitle = self.subtitle.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let saved_path = subtitle
                .fetch_emby_external_subtitle(
                    &srv,
                    &item_id,
                    &media_source_id,
                    stream_index,
                    &codec,
                    &storage.sub_cache_dir,
                )
                .await?;
            let fname = saved_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("sub.srt");
            let ext = saved_path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or(&codec)
                .to_ascii_lowercase();
            Ok(FfiDownloadedSubtitle {
                local_path: saved_path.display().to_string(),
                local_http_url: build_cached_subtitle_url(art.port, &art.token, fname),
                format: ext,
            })
        })
        .await
    }

    pub async fn maybe_auto_sync_on_startup(&self) -> Option<FfiSyncResult> {
        let sync = self.sync.clone();
        let storage = self.storage.clone();
        let proxy = self.proxy.clone();
        run_on_tokio(async move {
            let Some(out) = sync.maybe_auto_pull_on_startup().await else {
                return Ok(None);
            };
            let merged = storage.config.read().settings.clone();
            proxy.update_config(merged.proxy_mode, merged.custom_proxy_url);
            Ok(Some(FfiSyncResult {
                action: out.action,
                updated_at_ms: out.updated_at_ms,
                servers_merged: out.servers_merged as u32,
                history_merged: out.history_merged as u32,
                iptv_merged: out.iptv_merged as u32,
                sources_merged: out.sources_merged as u32,
                gist_id: out.gist_id,
                message: out.message,
            }))
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn rescan_external_source(
        &self,
        source_id: String,
    ) -> Result<FfiExternalSourcesState, LuminaFfiError> {
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let payload = sources.rescan_source(&source_id).await?;
            Ok(map_external_sources_payload(payload, &art))
        })
        .await
    }

    pub async fn rescrape_external_tmdb(&self) -> Result<FfiExternalSourcesState, LuminaFfiError> {
        let sources = self.sources.clone();
        let art = ArtworkEndpoint::from(&self.artwork);
        run_on_tokio(async move {
            let payload = sources.rescrape_all_with_tmdb().await?;
            Ok(map_external_sources_payload(payload, &art))
        })
        .await
    }

    pub async fn enqueue_download(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
    ) -> Result<FfiDownloadItem, LuminaFfiError> {
        let downloads = self.downloads.clone();
        run_on_tokio(async move {
            let task = downloads
                .enqueue_download(&server_id, &item_id, media_source_id.as_deref())
                .await?;
            Ok(map_download_task(task))
        })
        .await
    }

    pub async fn flush_offline_progress(&self) -> Result<u32, LuminaFfiError> {
        let downloads = self.downloads.clone();
        run_on_tokio(async move {
            let flushed = downloads.flush_pending_syncs().await;
            Ok(flushed as u32)
        })
        .await
    }

    pub async fn cloud_sync_push(&self) -> Result<FfiSyncResult, LuminaFfiError> {
        let sync = self.sync.clone();
        run_on_tokio(async move {
            let out = sync.push_snapshot().await?;
            Ok(FfiSyncResult {
                action: out.action,
                updated_at_ms: out.updated_at_ms,
                servers_merged: out.servers_merged as u32,
                history_merged: out.history_merged as u32,
                iptv_merged: out.iptv_merged as u32,
                sources_merged: out.sources_merged as u32,
                gist_id: out.gist_id,
                message: out.message,
            })
        })
        .await
    }

    pub async fn cloud_sync_pull(&self) -> Result<FfiSyncResult, LuminaFfiError> {
        let sync = self.sync.clone();
        let storage = self.storage.clone();
        let proxy = self.proxy.clone();
        run_on_tokio(async move {
            let out = sync.pull_and_merge().await?;
            let merged = storage.config.read().settings.clone();
            proxy.update_config(merged.proxy_mode, merged.custom_proxy_url);
            Ok(FfiSyncResult {
                action: out.action,
                updated_at_ms: out.updated_at_ms,
                servers_merged: out.servers_merged as u32,
                history_merged: out.history_merged as u32,
                iptv_merged: out.iptv_merged as u32,
                sources_merged: out.sources_merged as u32,
                gist_id: out.gist_id,
                message: out.message,
            })
        })
        .await
    }
}

fn dedup_non_empty(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    }
    out
}

impl LuminaCoreRuntime {
    async fn resolve_playback_stream_inner(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
        resume_position: bool,
        prefer_avplayer_compatible: bool,
    ) -> Result<FfiPlaybackStream, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let proxy = self.proxy.clone();
        let downloads = self.downloads.clone();
        let art = ArtworkEndpoint::from(&self.artwork);

        run_on_tokio(async move {
            let offline_task = downloads.find_completed_download(
                &server_id,
                &item_id,
                media_source_id.as_deref(),
            );

            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();

            let item_opt = emby.get_item_detail(&srv, &dev, &item_id).await.ok();
            let card_opt = item_opt
                .as_ref()
                .map(|it| emby_item_to_card(it, &server_id, &art));

            let title = card_opt
                .as_ref()
                .map(|c| c.name.clone())
                .or_else(|| offline_task.as_ref().map(|t| t.title.clone()))
                .unwrap_or_else(|| "Lumina Playback".to_string());
            let subtitle = card_opt.as_ref().and_then(|c| {
                c.series_name.as_ref().map(|sn| {
                    match (c.season_number, c.episode_number) {
                        (Some(s), Some(e)) => format!("{sn} · S{s:02}E{e:02}"),
                        _ => sn.clone(),
                    }
                })
            });
            let poster_url = card_opt.and_then(|c| c.poster_url);

            match emby
                .resolve_playback_for_client(
                    &srv,
                    &dev,
                    &item_id,
                    media_source_id.as_deref(),
                    resume_position,
                    prefer_avplayer_compatible,
                )
                .await
            {
                Ok(resolved) => {
                    let selected_src = resolved
                        .media_sources
                        .iter()
                        .find(|m| m.id == resolved.media_source_id)
                        .or_else(|| resolved.media_sources.first());
                    let ext = normalize_stream_container_ext(
                        selected_src.and_then(|m| m.container.as_deref()),
                        selected_src.and_then(|m| m.path.as_deref()),
                    );
                    let (video_fps, video_dynamic_range) =
                        extract_video_stream_display_meta(&resolved.media_sources);
                    let has_styled_or_graphical_subs = selected_src.is_some_and(|src| {
                        src.media_streams.iter().any(|st| {
                            st.stream_type.eq_ignore_ascii_case("Subtitle")
                                && st.codec.as_deref().is_some_and(|c| {
                                    let cl = c.to_ascii_lowercase();
                                    cl.contains("ass")
                                        || cl.contains("ssa")
                                        || cl.contains("pgs")
                                        || cl.contains("hdmv")
                                        || cl.contains("dvd_sub")
                                        || cl.contains("subrip") && st.is_external
                                })
                        })
                    });

                    let series_id = item_opt.as_ref().and_then(|it| it.series_id.clone());
                    let season_id = item_opt.as_ref().and_then(|it| it.season_id.clone());
                    let season_number = item_opt.as_ref().and_then(|it| it.parent_index_number);
                    let episode_number = item_opt.as_ref().and_then(|it| it.index_number);

                    let mut intro_start_sec = resolved.segments.intro_start_sec;
                    let mut intro_end_sec = resolved.segments.intro_end_sec;
                    let mut credits_start_sec = resolved.segments.credits_start_sec;
                    if let Some(ref sid_key) = series_id {
                        if let Some(rule) =
                            storage.config.read().series_skip_rules.get(sid_key).cloned()
                        {
                            if intro_end_sec.is_none() && rule.intro_skip_sec > 0 {
                                intro_start_sec = Some(0.0);
                                intro_end_sec = Some(f64::from(rule.intro_skip_sec));
                            }
                            if credits_start_sec.is_none()
                                && rule.outro_skip_sec > 0
                                && resolved.duration_sec > f64::from(rule.outro_skip_sec) + 30.0
                            {
                                credits_start_sec =
                                    Some(resolved.duration_sec - f64::from(rule.outro_skip_sec));
                            }
                        }
                    }

                    let local_relay_url = if prefer_avplayer_compatible
                        && is_hls_playlist_url(&resolved.direct_stream_url)
                    {
                        resolved.direct_stream_url.clone()
                    } else {
                        proxy.register_authenticated_stream(
                            resolved.direct_stream_url.clone(),
                            resolved.user_agent.clone(),
                            resolved.stream_auth_header.clone(),
                            Some(&ext),
                        )
                    };
                    let offline_local_path = offline_task.and_then(|t| {
                        let p = t.local_file_path;
                        if !prefer_avplayer_compatible
                            || matches!(
                                Path::new(&p)
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .map(|s| s.to_ascii_lowercase())
                                    .as_deref(),
                                Some("mp4" | "m4v" | "mov")
                            )
                        {
                            Some(p)
                        } else {
                            None
                        }
                    });
                    let raw_session_json = serde_json::to_string(&resolved)?;
                    Ok(FfiPlaybackStream {
                        server_id,
                        item_id,
                        series_id,
                        season_id,
                        season_number,
                        episode_number,
                        title,
                        subtitle,
                        poster_url,
                        play_session_id: resolved.play_session_id,
                        media_source_id: resolved.media_source_id,
                        container_ext: ext,
                        video_fps,
                        video_dynamic_range,
                        has_styled_or_graphical_subs,
                        direct_stream_url: resolved.direct_stream_url,
                        local_relay_url,
                        offline_local_path,
                        user_agent: resolved.user_agent,
                        file_name: resolved.file_name,
                        file_size: resolved.file_size,
                        start_position_sec: resolved.start_position_sec,
                        duration_sec: resolved.duration_sec,
                        intro_start_sec,
                        intro_end_sec,
                        credits_start_sec,
                        raw_session_json,
                    })
                }
                Err(err) => {
                    if let Some(task) = offline_task {
                        let saved_ticks = task.item_snapshot.user_data.playback_position_ticks;
                        let total_ticks = task.item_snapshot.run_time_ticks.unwrap_or(0);
                        let duration_sec = (total_ticks.max(0) as f64) / 10_000_000.0;
                        let start_position_sec = if resume_position && saved_ticks > 0 {
                            (saved_ticks as f64) / 10_000_000.0
                        } else {
                            0.0
                        };
                        let ext = Path::new(&task.local_file_path)
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("mkv")
                            .to_ascii_lowercase();
                        Ok(FfiPlaybackStream {
                            server_id,
                            item_id,
                            series_id: task.item_snapshot.series_id.clone(),
                            season_id: task.item_snapshot.season_id.clone(),
                            season_number: task.item_snapshot.parent_index_number,
                            episode_number: task.item_snapshot.index_number,
                            title: task.title,
                            subtitle: task.subtitle_label,
                            poster_url,
                            play_session_id: format!("offline_{}", Uuid::new_v4().simple()),
                            media_source_id: task.media_source_id,
                            container_ext: ext,
                            video_fps: None,
                            video_dynamic_range: "sdr".to_string(),
                            has_styled_or_graphical_subs: false,
                            direct_stream_url: String::new(),
                            local_relay_url: String::new(),
                            offline_local_path: Some(task.local_file_path),
                            user_agent: "Lumina-Offline/0.5.0".to_string(),
                            file_name: None,
                            file_size: Some(task.total_bytes),
                            start_position_sec,
                            duration_sec,
                            intro_start_sec: None,
                            intro_end_sec: None,
                            credits_start_sec: None,
                            raw_session_json: "{}".to_string(),
                        })
                    } else {
                        Err(LuminaFfiError::Runtime(err))
                    }
                }
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumina_core::media_ext::{is_allowed_external_image_url, sniff_valid_image_mime};
    use url::Url;

    struct MockSwiftKeychainVault;

    impl FfiSecretVault for MockSwiftKeychainVault {
        fn seal_secret(&self, plaintext: String) -> Result<String, LuminaFfiError> {
            Ok(format!("swift_kc::{plaintext}"))
        }

        fn open_secret(&self, ciphertext: String) -> Result<String, LuminaFfiError> {
            ciphertext
                .strip_prefix("swift_kc::")
                .map(str::to_string)
                .ok_or_else(|| LuminaFfiError::Vault("Invalid mock keychain prefix".to_string()))
        }
    }

    #[test]
    fn test_uniffi_runtime_initialization_relay_artwork_and_foreign_vault() {
        let tmp = std::env::temp_dir().join(format!("lumina_ffi_test_{}", Uuid::new_v4()));
        let data_dir = tmp.join("data").display().to_string();
        let cache_dir = tmp.join("cache").display().to_string();

        let vault: Arc<dyn FfiSecretVault> = Arc::new(MockSwiftKeychainVault);
        let runtime =
            LuminaCoreRuntime::new(data_dir.clone(), cache_dir.clone(), Some(vault.clone()), None)
                .expect("FFI runtime should initialize cleanly");

        assert!(!runtime.core_version().is_empty());
        assert!(!runtime.device_id().is_empty());
        assert!(
            runtime.proxy_relay_port() > 0,
            "Local 302 Range stream relay must bind an active loopback port"
        );
        assert!(
            runtime.artwork_relay_port() > 0,
            "Local mobile/TV artwork caching relay must bind an active loopback port"
        );

        let art_url = runtime.item_image_url(
            "srv1".to_string(),
            "item42".to_string(),
            "Primary".to_string(),
            480,
        );
        assert!(art_url.starts_with(&format!(
            "http://127.0.0.1:{}/__art_",
            runtime.artwork_relay_port()
        )));
        assert!(art_url.contains("/srv1/item42/Primary"));

        let rewritten = runtime
            .resolve_artwork_url("https://image.tmdb.org/t/p/w500/dune.jpg".to_string())
            .expect("TMDB URL rewritten to loopback artwork cache");
        assert!(rewritten.contains("/__art_"));
        assert!(rewritten.contains("/__extimg/"));

        let updated_filter = runtime
            .update_content_filter(FfiContentFilterUpdate {
                enabled: true,
                default_enabled_on_sync: true,
                hide_adult_content: true,
                hidden_library_ids: vec!["lib-nsfw".to_string()],
                hidden_iptv_groups: vec!["购物频道".to_string()],
                hidden_source_ids: vec![],
                blocked_categories: vec!["恐怖".to_string(), "惊悚".to_string()],
                current_pin: None,
                new_pin: Some("2580".to_string()),
                clear_pin: false,
            })
            .expect("Filter update with valid PIN succeeds");
        assert!(updated_filter.enabled);
        assert!(updated_filter.has_pin);
        assert!(runtime.verify_content_filter_pin("2580".to_string()));
        assert!(!runtime.verify_content_filter_pin("0000".to_string()));
        assert!(runtime
            .update_content_filter(FfiContentFilterUpdate {
                enabled: false,
                default_enabled_on_sync: false,
                hide_adult_content: false,
                hidden_library_ids: vec![],
                hidden_iptv_groups: vec![],
                hidden_source_ids: vec![],
                blocked_categories: vec![],
                current_pin: Some("9999".to_string()),
                new_pin: None,
                clear_pin: false,
            })
            .is_err());

        let parsed_dm = parse_danmaku_comment(DanmakuComment {
            time_sec: 12.5,
            mode: 1,
            color_hex: "#00A1D6".to_string(),
            text: "高能预警".to_string(),
        });
        assert_eq!(parsed_dm.color_rgb, 0x00A1D6);
        assert_eq!(parsed_dm.mode, 1);

        runtime.configure_cloud_sync(FfiSyncConfigInput {
            provider: "webdav".to_string(),
            endpoint: "https://dav.example.com/lumina/".to_string(),
            username: Some("ios_user".to_string()),
            gist_id: None,
            secret_token: Some("dav_pw_123".to_string()),
            passphrase: Some("e2e_pass_456".to_string()),
            auto_sync_on_startup: true,
            auto_push_on_change: true,
        });

        runtime.set_series_skip_rule("series_1".to_string(), 85, 95);
        let rule = runtime
            .get_series_skip_rule("series_1".to_string())
            .expect("skip rule saved");
        assert_eq!(rule.intro_skip_sec, 85);
        assert_eq!(rule.outro_skip_sec, 95);

        let tp_loc = runtime
            .trickplay_frame_location(
                FfiTrickplayManifest {
                    kind: "tile_grid".to_string(),
                    cache_key: None,
                    timestamps_sec: vec![],
                    server_id: Some("srv1".to_string()),
                    item_id: Some("it1".to_string()),
                    media_source_id: Some("ms1".to_string()),
                    width: 320,
                    height: 180,
                    tile_width: 5,
                    tile_height: 5,
                    thumbnail_count: 100,
                    interval_ms: 10_000,
                },
                260.0,
            )
            .expect("tile grid location");
        assert!(tp_loc.is_sprite_sheet);
        assert!(tp_loc.image_url.contains("/__jftile/srv1/it1/ms1/320/1.jpg"));
        assert_eq!(tp_loc.crop_x, 320);
        assert_eq!(tp_loc.crop_y, 0);

        let reloaded = LuminaCoreRuntime::new(data_dir, cache_dir, Some(vault), None)
            .expect("FFI runtime reload ok");
        assert!(reloaded.get_content_filter_state().has_pin);
        assert!(reloaded.verify_content_filter_pin("2580".to_string()));
        let settings_json = reloaded.get_settings_json().unwrap();
        assert!(
            !settings_json.contains("2580"),
            "get_settings_json must NEVER leak plaintext content_filter PIN"
        );
        let mut val: serde_json::Value = serde_json::from_str(&settings_json).unwrap();
        assert_eq!(
            val["cloudSync"]["endpoint"].as_str(),
            Some("https://dav.example.com/lumina/")
        );
        assert_eq!(
            val["cloudSync"]["passphrase"].as_str(),
            Some("e2e_pass_456")
        );

        // Attempting to disable contentFilter or overwrite rules via generic `update_settings_json`
        // while PIN-locked MUST leave `content_filter` strictly intact!
        val["bufferSizeMb"] = serde_json::json!(384);
        val["contentFilter"]["enabled"] = serde_json::json!(false);
        val["contentFilter"]["hiddenLibraryIds"] = serde_json::json!([]);
        let updated_json = reloaded
            .update_settings_json(serde_json::to_string(&val).unwrap())
            .expect("normal settings update succeeds");
        assert!(
            !updated_json.contains("2580"),
            "update_settings_json response must strip content_filter PIN"
        );
        let cf_after = reloaded.get_content_filter_state();
        assert!(
            cf_after.enabled,
            "PIN-locked contentFilter.enabled must NOT be bypassed by update_settings_json"
        );
        assert_eq!(
            cf_after.hidden_library_ids,
            vec!["lib-nsfw".to_string()],
            "PIN-locked hiddenLibraryIds must NOT be wiped by update_settings_json"
        );
        assert!(reloaded.verify_content_filter_pin("2580".to_string()));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_ffi_artwork_ssrf_and_mime_guards() {
        assert!(is_allowed_external_image_url(
            &Url::parse("https://image.tmdb.org/t/p/w500/a.jpg").unwrap()
        ));
        assert!(!is_allowed_external_image_url(
            &Url::parse("http://127.0.0.1:8096/emby/System/Info").unwrap()
        ));
        assert!(!is_allowed_external_image_url(
            &Url::parse("http://192.168.1.1/router.png").unwrap()
        ));
        assert_eq!(
            sniff_valid_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(sniff_valid_image_mime(b"<!doctype html>"), None);
    }
}
