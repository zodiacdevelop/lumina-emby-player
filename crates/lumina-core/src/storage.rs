use crate::content_filter::ContentFilterConfig;
use crate::fs_utils::{enforce_dirs_lru_budget, AtomicJsonStore};
use crate::scrobble::ScrobbleConfig;
use crate::traits::SecretVault;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

#[derive(Clone)]
pub struct VaultHandle(pub Arc<dyn SecretVault>);

impl std::fmt::Debug for VaultHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultHandle(..)")
    }
}

/// Default desktop secret vault (Windows DPAPI on Windows; macOS Keychain + ChaCha20-Poly1305 AEAD on macOS/Unix).
pub struct DesktopSecretVault;

impl SecretVault for DesktopSecretVault {
    fn seal(&self, plaintext: &str) -> Result<String, String> {
        dpapi_encrypt(plaintext)
    }

    fn open(&self, ciphertext: &str) -> Result<String, String> {
        dpapi_decrypt(ciphertext)
    }
}

fn global_secret_vault_cell() -> &'static RwLock<Arc<dyn SecretVault>> {
    static CELL: OnceLock<RwLock<Arc<dyn SecretVault>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(Arc::new(DesktopSecretVault)))
}

/// Installs a platform-native `SecretVault` (e.g. iOS/tvOS Keychain or Android Keystore via UniFFI).
pub fn install_global_secret_vault(vault: Arc<dyn SecretVault>) {
    *global_secret_vault_cell().write() = vault;
}

pub fn active_secret_vault() -> Arc<dyn SecretVault> {
    global_secret_vault_cell().read().clone()
}

pub const DEFAULT_CACHE_BUDGET_BYTES: u64 = 512 * 1024 * 1024; // 512 MB

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRoute {
    pub id: String,
    pub label: String,
    pub url: String,
    pub last_ping_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientIdentityConfig {
    /// "infuse" | "lumina" | "emby_theater" | "hills" | "custom"
    pub preset: String,
    pub custom_client: Option<String>,
    pub custom_device: Option<String>,
    pub custom_version: Option<String>,
    pub custom_user_agent: Option<String>,
}

impl Default for ClientIdentityConfig {
    fn default() -> Self {
        Self {
            preset: "infuse".to_string(),
            custom_client: None,
            custom_device: None,
            custom_version: None,
            custom_user_agent: None,
        }
    }
}

impl ClientIdentityConfig {
    pub fn resolve(&self) -> (String, String, String, String) {
        match self.preset.as_str() {
            "infuse" => (
                "Infuse".to_string(),
                "Mac".to_string(),
                "8.0.6".to_string(),
                "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)".to_string(),
            ),
            "emby_theater" => (
                "Emby Theater".to_string(),
                "Windows Desktop".to_string(),
                "3.0.20".to_string(),
                "EmbyTheater/3.0.20 (Windows NT 10.0; Win64; x64)".to_string(),
            ),
            "hills" => (
                "Hills".to_string(),
                "Windows".to_string(),
                "1.4.2".to_string(),
                "Hills/1.4.2 (Windows NT 10.0; Win64; x64)".to_string(),
            ),
            "custom" => (
                self.custom_client
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Lumina".to_string()),
                self.custom_device
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| default_platform_device_name().to_string()),
                self.custom_version
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "0.5.0".to_string()),
                self.custom_user_agent
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(default_platform_lumina_ua),
            ),
            _ => (
                "Lumina".to_string(),
                default_platform_device_name().to_string(),
                "0.5.0".to_string(),
                default_platform_lumina_ua(),
            ),
        }
    }
}

fn default_platform_device_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Mac"
    } else if cfg!(windows) {
        "Windows 11 PC"
    } else if cfg!(target_os = "tvos") {
        "Apple TV"
    } else if cfg!(target_os = "ios") {
        "iPhone / iPad"
    } else if cfg!(target_os = "android") {
        "Android / Android TV"
    } else {
        "Linux Desktop"
    }
}

fn default_platform_lumina_ua() -> String {
    if cfg!(target_os = "macos") {
        "LuminaPlayer/0.5.0 (Macintosh; Mac OS X 15_2)".to_string()
    } else if cfg!(windows) {
        "LuminaPlayer/0.5.0 (Windows NT 10.0; Win64; x64)".to_string()
    } else if cfg!(target_os = "tvos") {
        "LuminaPlayer/0.5.0 (Apple TV; tvOS 18_0)".to_string()
    } else if cfg!(target_os = "ios") {
        "LuminaPlayer/0.5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)".to_string()
    } else if cfg!(target_os = "android") {
        "LuminaPlayer/0.5.0 (Linux; Android 15; Lumina Mobile & TV)".to_string()
    } else {
        "LuminaPlayer/0.5.0 (X11; Linux x86_64)".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbyServerProfile {
    pub id: String,
    pub name: String,
    pub server_system_name: Option<String>,
    /// "emby" | "jellyfin"
    #[serde(default = "default_server_type")]
    pub server_type: String,
    pub routes: Vec<ServerRoute>,
    pub active_route_id: String,
    pub username: String,
    pub user_id: String,
    /// Encrypted via platform `SecretVault` (Windows DPAPI, macOS Keychain AEAD, or mobile Keychain/Keystore)
    pub encrypted_token: String,
    pub identity: ClientIdentityConfig,
    #[serde(skip)]
    pub vault_override: Option<VaultHandle>,
}

fn default_server_type() -> String {
    "emby".to_string()
}

impl EmbyServerProfile {
    pub fn api_prefix(&self) -> &'static str {
        if self.server_type.eq_ignore_ascii_case("jellyfin") {
            ""
        } else {
            "/emby"
        }
    }

    pub fn active_url(&self) -> String {
        self.routes
            .iter()
            .find(|r| r.id == self.active_route_id)
            .or_else(|| self.routes.first())
            .map(|r| r.url.trim_end_matches('/').to_string())
            .unwrap_or_default()
    }

    pub fn access_token(&self) -> Result<String, String> {
        if let Some(vh) = &self.vault_override {
            vh.0.open(&self.encrypted_token)
        } else {
            active_secret_vault().open(&self.encrypted_token)
        }
    }
}

/// Safe public projection sent to Frontend without raw encrypted token bytes
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicServerProfile {
    pub id: String,
    pub name: String,
    pub server_system_name: Option<String>,
    pub server_type: String,
    pub routes: Vec<ServerRoute>,
    pub active_route_id: String,
    pub username: String,
    pub user_id: String,
    pub identity: ClientIdentityConfig,
}

impl From<&EmbyServerProfile> for PublicServerProfile {
    fn from(p: &EmbyServerProfile) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            server_system_name: p.server_system_name.clone(),
            server_type: p.server_type.clone(),
            routes: p.routes.clone(),
            active_route_id: p.active_route_id.clone(),
            username: p.username.clone(),
            user_id: p.user_id.clone(),
            identity: p.identity.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesSkipRule {
    pub intro_skip_sec: u32,
    pub outro_skip_sec: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncConfig {
    #[serde(default)]
    pub enabled: bool,
    /// "webdav" | "gist" | "s3_url"
    #[serde(default = "default_sync_provider")]
    pub provider: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub gist_id: Option<String>,
    #[serde(default)]
    pub auto_sync_on_startup: bool,
    /// Automatically debounce-push encrypted snapshots in the background after playback stops or configs change
    #[serde(default)]
    pub auto_push_on_change: bool,
    #[serde(default)]
    pub last_sync_ms: Option<u64>,
    #[serde(default)]
    pub last_sync_status: Option<String>,
    /// Runtime-only secret (WebDAV password / GitHub PAT / S3 Bearer); sealed into encrypted_secrets on disk
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_token: Option<String>,
    /// Runtime-only E2E encryption passphrase; sealed into encrypted_secrets on disk
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

fn default_sync_provider() -> String {
    "webdav".to_string()
}

impl Default for CloudSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: default_sync_provider(),
            endpoint: String::new(),
            username: None,
            gist_id: None,
            auto_sync_on_startup: false,
            auto_push_on_change: false,
            last_sync_ms: None,
            last_sync_status: None,
            secret_token: None,
            passphrase: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlaybackRecord {
    pub file_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub last_played_ms: u64,
}

/// Runtime settings structure (also sent over Tauri IPC).
/// Note: when persisted to `config.json`, sensitive API keys/secrets are encrypted via Windows DPAPI
/// inside `PersistedConfig::encrypted_secrets` and stripped from plaintext JSON via `clean_for_disk()`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSettings {
    /// "system" | "custom" | "direct"
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default = "default_custom_proxy_url")]
    pub custom_proxy_url: String,
    /// "auto" | "passthrough" | "tonemap_sdr"
    pub hdr_mode: String,
    pub audio_exclusive_passthrough: bool,
    pub audio_night_mode: bool,
    /// "d3d11va" | "nvdec" | "videotoolbox" | "auto-safe" | "no"
    pub hwdec_mode: String,
    /// macOS renderer backend: "auto" | "metal_gpu_next" | "opengl_edr"
    #[serde(default = "default_macos_render_backend")]
    pub macos_render_backend: String,
    pub buffer_size_mb: u32,
    /// "auto" | "button" | "off"
    pub skip_intro_mode: String,
    pub hold_speed_multiplier: f64,
    #[serde(default = "default_hdr_sub_peak_nits")]
    pub hdr_subtitle_peak_nits: u32,
    #[serde(default = "default_true_flag")]
    pub pgs_hdr_gray_dimming: bool,
    #[serde(default = "default_subtitle_scale")]
    pub subtitle_scale: f64,
    /// Secondary subtitle vertical position (0 = top, 100 = bottom; default 8 = top)
    #[serde(default = "default_secondary_sub_pos")]
    pub secondary_sub_pos: u32,
    /// Override ASS/SSA styling for secondary subtitles so top/bottom placement applies cleanly
    #[serde(default = "default_true_flag")]
    pub secondary_sub_ass_override: bool,
    /// "off" | "anime4k_fast" | "anime4k_hq" | "fsrcnnx_like" | "deband_cinema" | "custom"
    #[serde(default = "default_shader_preset")]
    pub shader_preset: String,
    #[serde(default)]
    pub custom_shader_paths: Vec<String>,
    /// Expert mode raw mpv.conf lines (filtered through safety/compositor blocklist)
    #[serde(default)]
    pub custom_mpv_conf: String,
    pub danmaku_enabled: bool,
    pub danmaku_opacity: f64,
    pub danmaku_area: f64,
    pub danmaku_font_size: u32,
    pub danmaku_speed: f64,
    pub danmaku_offset_sec: f64,
    /// "ask" | "minimize_to_tray" | "exit"
    #[serde(default = "default_close_behavior")]
    pub close_behavior: String,
    #[serde(default = "default_true_flag")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub keybindings: HashMap<String, String>,
    #[serde(default = "default_danmaku_api_base")]
    pub danmaku_api_base_url: String,
    #[serde(default)]
    pub danmaku_app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danmaku_app_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assrt_api_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opensubtitles_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_api_key: Option<String>,
    #[serde(default)]
    pub cloud_sync: CloudSyncConfig,
    #[serde(default)]
    pub content_filter: ContentFilterConfig,
    /// UI display language: "zh-CN" | "zh-TW" | "en-US"
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    /// iOS / iPadOS / tvOS dual-engine strategy: "auto" | "avplayer" | "mpv"
    #[serde(default = "default_apple_player_engine")]
    pub apple_player_engine: String,
    /// tvOS / Android TV automatic display refresh rate & HDR dynamic range matching
    #[serde(default = "default_true_flag")]
    pub auto_frame_rate_match: bool,
    #[serde(default)]
    pub scrobble: ScrobbleConfig,
}

fn default_proxy_mode() -> String {
    "system".to_string()
}

fn default_custom_proxy_url() -> String {
    "http://127.0.0.1:7897".to_string()
}

fn default_hdr_sub_peak_nits() -> u32 {
    150
}

fn default_true_flag() -> bool {
    true
}

fn default_subtitle_scale() -> f64 {
    1.0
}

fn default_secondary_sub_pos() -> u32 {
    8
}

fn default_shader_preset() -> String {
    "off".to_string()
}

fn default_macos_render_backend() -> String {
    "auto".to_string()
}

fn default_close_behavior() -> String {
    "ask".to_string()
}

fn default_danmaku_api_base() -> String {
    "https://api.dandanplay.net".to_string()
}

fn default_ui_language() -> String {
    "zh-CN".to_string()
}

fn default_apple_player_engine() -> String {
    "auto".to_string()
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            custom_proxy_url: default_custom_proxy_url(),
            hdr_mode: "auto".to_string(),
            audio_exclusive_passthrough: false,
            audio_night_mode: false,
            hwdec_mode: if cfg!(target_os = "macos") {
                "videotoolbox".to_string()
            } else {
                "d3d11va".to_string()
            },
            macos_render_backend: default_macos_render_backend(),
            buffer_size_mb: 256,
            skip_intro_mode: "button".to_string(),
            hold_speed_multiplier: 2.5,
            hdr_subtitle_peak_nits: default_hdr_sub_peak_nits(),
            pgs_hdr_gray_dimming: true,
            subtitle_scale: 1.0,
            secondary_sub_pos: default_secondary_sub_pos(),
            secondary_sub_ass_override: true,
            shader_preset: default_shader_preset(),
            custom_shader_paths: Vec::new(),
            custom_mpv_conf: String::new(),
            danmaku_enabled: true,
            danmaku_opacity: 0.82,
            danmaku_area: 0.5,
            danmaku_font_size: 23,
            danmaku_speed: 1.0,
            danmaku_offset_sec: 0.0,
            close_behavior: default_close_behavior(),
            auto_check_updates: true,
            keybindings: HashMap::new(),
            danmaku_api_base_url: default_danmaku_api_base(),
            danmaku_app_id: None,
            danmaku_app_secret: None,
            assrt_api_token: None,
            opensubtitles_api_key: None,
            tmdb_api_key: None,
            cloud_sync: CloudSyncConfig::default(),
            content_filter: ContentFilterConfig::default(),
            ui_language: default_ui_language(),
            apple_player_engine: default_apple_player_engine(),
            auto_frame_rate_match: true,
            scrobble: ScrobbleConfig::default(),
        }
    }
}

/// DPAPI-encrypted secret vault persisted on disk in `config.json` (never plaintext!)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedSettingsSecrets {
    pub assrt_api_token_enc: Option<String>,
    pub opensubtitles_api_key_enc: Option<String>,
    pub tmdb_api_key_enc: Option<String>,
    pub danmaku_app_secret_enc: Option<String>,
    #[serde(default)]
    pub sync_secret_token_enc: Option<String>,
    #[serde(default)]
    pub sync_passphrase_enc: Option<String>,
    #[serde(default)]
    pub content_filter_pin_enc: Option<String>,
    #[serde(default)]
    pub trakt_access_token_enc: Option<String>,
    #[serde(default)]
    pub bangumi_access_token_enc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedConfig {
    pub device_id: String,
    pub active_server_id: Option<String>,
    pub servers: Vec<EmbyServerProfile>,
    pub settings: PlayerSettings,
    #[serde(default)]
    pub encrypted_secrets: EncryptedSettingsSecrets,
    pub series_skip_rules: HashMap<String, SeriesSkipRule>,
    #[serde(default)]
    pub local_history: Vec<LocalPlaybackRecord>,
}

impl Default for PersistedConfig {
    fn default() -> Self {
        Self {
            device_id: Uuid::new_v4().to_string(),
            active_server_id: None,
            servers: Vec::new(),
            settings: PlayerSettings::default(),
            encrypted_secrets: EncryptedSettingsSecrets::default(),
            series_skip_rules: HashMap::new(),
            local_history: Vec::new(),
        }
    }
}

pub struct StorageManager {
    store: AtomicJsonStore,
    pub vault: Arc<dyn SecretVault>,
    pub app_data_dir: PathBuf,
    pub app_cache_dir: PathBuf,
    pub image_cache_dir: PathBuf,
    pub sub_cache_dir: PathBuf,
    pub config: RwLock<PersistedConfig>,
}

impl StorageManager {
    pub fn new(app_data_dir: PathBuf, app_cache_dir: PathBuf) -> Self {
        Self::with_vault(app_data_dir, app_cache_dir, active_secret_vault())
    }

    pub fn with_vault(
        app_data_dir: PathBuf,
        app_cache_dir: PathBuf,
        vault: Arc<dyn SecretVault>,
    ) -> Self {
        let _ = fs::create_dir_all(&app_data_dir);
        let image_cache_dir = app_cache_dir.join("images");
        let sub_cache_dir = app_cache_dir.join("subtitles");
        let _ = fs::create_dir_all(&image_cache_dir);
        let _ = fs::create_dir_all(&sub_cache_dir);

        let config_path = app_data_dir.join("config.json");
        let existed = config_path.exists();
        let store = AtomicJsonStore::new(config_path);
        let (mut config, had_corruption): (PersistedConfig, bool) = store.load_or_backup_default();

        // Bind vault override onto all loaded server profiles & hydrate runtime secrets
        for srv in &mut config.servers {
            srv.vault_override = Some(VaultHandle(vault.clone()));
        }
        let migrated = hydrate_runtime_secrets(&mut config, vault.as_ref());

        // Enforce 512 MB mtime LRU cache cap on startup
        let trickplay_dir = app_cache_dir.join("trickplay");
        let _ = enforce_dirs_lru_budget(
            &[
                image_cache_dir.as_path(),
                sub_cache_dir.as_path(),
                trickplay_dir.as_path(),
            ],
            DEFAULT_CACHE_BUDGET_BYTES,
        );

        let mgr = Self {
            store,
            vault,
            app_data_dir,
            app_cache_dir,
            image_cache_dir,
            sub_cache_dir,
            config: RwLock::new(config),
        };

        // Only write on boot if creating fresh config, migrating plaintext secrets, or after safely backing up a corrupt file
        if !existed || migrated || had_corruption {
            mgr.save();
        }
        mgr
    }

    pub fn seal_secret(&self, plaintext: &str) -> Result<String, String> {
        self.vault.seal(plaintext)
    }

    pub fn open_secret(&self, ciphertext: &str) -> Result<String, String> {
        self.vault.open(ciphertext)
    }

    pub fn save(&self) {
        let mut disk_copy = self.config.read().clone();
        seal_secrets_for_disk(&mut disk_copy, self.vault.as_ref());
        if let Err(err) = self.store.save_atomic(&disk_copy) {
            eprintln!("[Lumina] Failed saving config.json: {err}");
        }
    }

    pub fn prune_caches_to_budget(&self) -> u64 {
        let trickplay_dir = self.app_cache_dir.join("trickplay");
        enforce_dirs_lru_budget(
            &[
                self.image_cache_dir.as_path(),
                self.sub_cache_dir.as_path(),
                trickplay_dir.as_path(),
            ],
            DEFAULT_CACHE_BUDGET_BYTES,
        )
    }

    pub fn get_server(&self, server_id: &str) -> Option<EmbyServerProfile> {
        self.config
            .read()
            .servers
            .iter()
            .find(|s| s.id == server_id)
            .map(|s| {
                let mut cloned = s.clone();
                cloned.vault_override = Some(VaultHandle(self.vault.clone()));
                cloned
            })
    }

    pub fn active_server(&self) -> Option<EmbyServerProfile> {
        let cfg = self.config.read();
        let found = cfg
            .active_server_id
            .as_ref()
            .and_then(|active_id| cfg.servers.iter().find(|s| &s.id == active_id))
            .or_else(|| cfg.servers.first());
        found.map(|s| {
            let mut cloned = s.clone();
            cloned.vault_override = Some(VaultHandle(self.vault.clone()));
            cloned
        })
    }

    pub fn device_id(&self) -> String {
        self.config.read().device_id.clone()
    }

    pub fn cache_size_bytes(&self) -> u64 {
        dir_size(&self.image_cache_dir) + dir_size(&self.sub_cache_dir)
    }

    pub fn clear_image_cache(&self) -> Result<(), String> {
        if self.image_cache_dir.exists() {
            let _ = fs::remove_dir_all(&self.image_cache_dir);
        }
        if self.sub_cache_dir.exists() {
            let _ = fs::remove_dir_all(&self.sub_cache_dir);
        }
        let _ = fs::create_dir_all(&self.sub_cache_dir);
        fs::create_dir_all(&self.image_cache_dir).map_err(|e| e.to_string())
    }

    pub fn visible_local_history(&self) -> Vec<LocalPlaybackRecord> {
        let cfg = self.config.read();
        if !cfg.settings.content_filter.enabled {
            return cfg.local_history.clone();
        }
        cfg.local_history
            .iter()
            .filter(|r| {
                !cfg.settings.content_filter.is_text_blocked(&r.file_name)
                    && !cfg.settings.content_filter.is_text_blocked(&r.file_path)
            })
            .cloned()
            .collect()
    }

    pub fn upsert_local_history(
        &self,
        file_path: &str,
        position_sec: f64,
        duration_sec: f64,
    ) -> Vec<LocalPlaybackRecord> {
        let file_name = Path::new(file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(file_path)
            .to_string();
        let file_size = fs::metadata(file_path).map(|m| m.len()).unwrap_or(0);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        {
            let mut cfg = self.config.write();
            let prev_dur = cfg
                .local_history
                .iter()
                .find(|r| r.file_path.eq_ignore_ascii_case(file_path))
                .map(|r| r.duration_sec)
                .unwrap_or(0.0);
            cfg.local_history
                .retain(|r| !r.file_path.eq_ignore_ascii_case(file_path));
            cfg.local_history.insert(
                0,
                LocalPlaybackRecord {
                    file_path: file_path.to_string(),
                    file_name,
                    file_size,
                    position_sec: position_sec.max(0.0),
                    duration_sec: if duration_sec > 0.5 {
                        duration_sec
                    } else {
                        prev_dur
                    },
                    last_played_ms: now_ms,
                },
            );
            if cfg.local_history.len() > 60 {
                cfg.local_history.truncate(60);
            }
        }
        self.save();
        self.visible_local_history()
    }

    pub fn get_local_resume_sec(&self, file_path: &str) -> f64 {
        let cfg = self.config.read();
        cfg.local_history
            .iter()
            .find(|r| r.file_path.eq_ignore_ascii_case(file_path))
            .map(|r| {
                if r.duration_sec > 30.0 && r.position_sec >= r.duration_sec * 0.95 {
                    0.0
                } else {
                    r.position_sec
                }
            })
            .unwrap_or(0.0)
    }

    pub fn remove_local_history(&self, file_path: &str) -> Vec<LocalPlaybackRecord> {
        {
            let mut cfg = self.config.write();
            cfg.local_history
                .retain(|r| !r.file_path.eq_ignore_ascii_case(file_path));
        }
        self.save();
        self.visible_local_history()
    }

    /// Inserts or merges a server profile by logical identity `(server_type, user_id, normalized_route_url)`
    /// so re-authenticating against an already-added Emby/Jellyfin server updates its token & routes in place
    /// instead of creating duplicate server entries.
    pub fn upsert_server_profile(&self, mut profile: EmbyServerProfile) -> EmbyServerProfile {
        profile.vault_override = Some(VaultHandle(self.vault.clone()));
        let saved = {
            let mut cfg = self.config.write();
            if let Some(existing) = cfg
                .servers
                .iter_mut()
                .find(|s| crate::sync::is_same_logical_server(s, &profile))
            {
                let preserved_id = existing.id.clone();
                let merged_routes =
                    crate::sync::merge_server_routes(&existing.routes, &profile.routes);
                let active_route_id = profile
                    .routes
                    .first()
                    .and_then(|nr| {
                        let nk = nr.url.trim().trim_end_matches('/').to_ascii_lowercase();
                        merged_routes
                            .iter()
                            .find(|r| r.url.trim().trim_end_matches('/').to_ascii_lowercase() == nk)
                            .map(|r| r.id.clone())
                    })
                    .unwrap_or_else(|| existing.active_route_id.clone());
                *existing = profile;
                existing.id = preserved_id.clone();
                existing.routes = merged_routes;
                existing.active_route_id = active_route_id;
                let out = existing.clone();
                cfg.active_server_id = Some(preserved_id);
                out
            } else {
                cfg.active_server_id = Some(profile.id.clone());
                cfg.servers.push(profile.clone());
                profile
            }
        };
        self.save();
        saved
    }
}

fn hydrate_runtime_secrets(cfg: &mut PersistedConfig, vault: &dyn SecretVault) -> bool {
    let mut had_legacy_plaintext = false;

    let merge_one = |plain_slot: &mut Option<String>,
                     enc_slot: &Option<String>,
                     migrated: &mut bool| {
        if plain_slot.as_ref().is_some_and(|s| !s.trim().is_empty()) {
            *migrated = true;
        } else if let Some(enc) = enc_slot {
            if let Ok(dec) = vault.open(enc) {
                if !dec.trim().is_empty() {
                    *plain_slot = Some(dec);
                }
            }
        }
    };

    merge_one(
        &mut cfg.settings.assrt_api_token,
        &cfg.encrypted_secrets.assrt_api_token_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.opensubtitles_api_key,
        &cfg.encrypted_secrets.opensubtitles_api_key_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.tmdb_api_key,
        &cfg.encrypted_secrets.tmdb_api_key_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.danmaku_app_secret,
        &cfg.encrypted_secrets.danmaku_app_secret_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.cloud_sync.secret_token,
        &cfg.encrypted_secrets.sync_secret_token_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.cloud_sync.passphrase,
        &cfg.encrypted_secrets.sync_passphrase_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.content_filter.pin_code,
        &cfg.encrypted_secrets.content_filter_pin_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.scrobble.trakt_access_token,
        &cfg.encrypted_secrets.trakt_access_token_enc,
        &mut had_legacy_plaintext,
    );
    merge_one(
        &mut cfg.settings.scrobble.bangumi_access_token,
        &cfg.encrypted_secrets.bangumi_access_token_enc,
        &mut had_legacy_plaintext,
    );

    had_legacy_plaintext
}

fn seal_secrets_for_disk(cfg: &mut PersistedConfig, vault: &dyn SecretVault) {
    let enc_opt = |plain: &mut Option<String>| -> Option<String> {
        let val = plain.take()?.trim().to_string();
        if val.is_empty() {
            None
        } else {
            vault.seal(&val).ok()
        }
    };

    cfg.encrypted_secrets.assrt_api_token_enc = enc_opt(&mut cfg.settings.assrt_api_token);
    cfg.encrypted_secrets.opensubtitles_api_key_enc =
        enc_opt(&mut cfg.settings.opensubtitles_api_key);
    cfg.encrypted_secrets.tmdb_api_key_enc = enc_opt(&mut cfg.settings.tmdb_api_key);
    cfg.encrypted_secrets.danmaku_app_secret_enc = enc_opt(&mut cfg.settings.danmaku_app_secret);
    cfg.encrypted_secrets.sync_secret_token_enc =
        enc_opt(&mut cfg.settings.cloud_sync.secret_token);
    cfg.encrypted_secrets.sync_passphrase_enc =
        enc_opt(&mut cfg.settings.cloud_sync.passphrase);
    cfg.encrypted_secrets.content_filter_pin_enc =
        enc_opt(&mut cfg.settings.content_filter.pin_code);
    cfg.encrypted_secrets.trakt_access_token_enc =
        enc_opt(&mut cfg.settings.scrobble.trakt_access_token);
    cfg.encrypted_secrets.bangumi_access_token_enc =
        enc_opt(&mut cfg.settings.scrobble.bangumi_access_token);
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                sum += meta.len();
            }
        }
    }
    sum
}

#[cfg(windows)]
pub fn dpapi_encrypt(plain: &str) -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let bytes = plain.as_bytes();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI encrypt error: {e}"))?;

        let encrypted =
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        #[link(name = "kernel32")]
        extern "system" {
            fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
        }
        let _ = LocalFree(out_blob.pbData as *mut core::ffi::c_void);
        Ok(BASE64.encode(encrypted))
    }
}

#[cfg(windows)]
pub fn dpapi_decrypt(cipher_b64: &str) -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let raw = BASE64
        .decode(cipher_b64)
        .map_err(|e| format!("Base64 decode error: {e}"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: raw.len() as u32,
        pbData: raw.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI decrypt error: {e}"))?;

        let decrypted =
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        #[link(name = "kernel32")]
        extern "system" {
            fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
        }
        let _ = LocalFree(out_blob.pbData as *mut core::ffi::c_void);
        String::from_utf8(decrypted).map_err(|e| format!("UTF-8 token error: {e}"))
    }
}

#[cfg(not(windows))]
pub fn dpapi_encrypt(plain: &str) -> Result<String, String> {
    use chacha20poly1305::{
        aead::{AeadCore, OsRng},
        ChaCha20Poly1305,
    };
    let key = unix_vault_master_key()?;
    let nonce_ga = ChaCha20Poly1305::generate_nonce(&mut OsRng);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_ga);
    seal_aead_v2_with_master_key(&key, &nonce, plain.as_bytes())
}

#[cfg(not(windows))]
pub fn dpapi_decrypt(cipher_b64: &str) -> Result<String, String> {
    let key = unix_vault_master_key()?;
    let bytes = open_with_master_key(&key, cipher_b64)?;
    String::from_utf8(bytes).map_err(|e| format!("UTF-8 token error: {e}"))
}

#[cfg(not(windows))]
fn generate_vault_key_32() -> [u8; 32] {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut buf = [0u8; 32];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            return buf;
        }
    }
    let mut h = Sha256::new();
    h.update(Uuid::new_v4().as_bytes());
    h.update(Uuid::new_v4().as_bytes());
    let digest = h.finalize();
    buf.copy_from_slice(&digest);
    buf
}

#[cfg(not(windows))]
fn unix_vault_master_key() -> Result<[u8; 32], String> {
    use parking_lot::Mutex;
    static MASTER_KEY: Mutex<Option<[u8; 32]>> = Mutex::new(None);
    let mut guard = MASTER_KEY.lock();
    if let Some(k) = *guard {
        return Ok(k);
    }

    let resolved = load_or_create_unix_master_key()?;
    *guard = Some(resolved);
    Ok(resolved)
}

#[cfg(target_os = "macos")]
mod macos_keychain {
    use std::ffi::{c_char, c_void};

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
    const ERR_SEC_USER_CANCELED: i32 = -128;

    #[repr(C)]
    struct CfCallbackTable([u8; 0]);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: CfCallbackTable;
        static kCFTypeDictionaryValueCallBacks: CfCallbackTable;

        fn CFDictionaryCreateMutable(
            allocator: *const c_void,
            capacity: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *mut c_void;
        fn CFDictionarySetValue(dict: *mut c_void, key: *const c_void, value: *const c_void);
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
        fn CFDataGetLength(the_data: *const c_void) -> isize;
        fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecClass: *const c_void;
        static kSecClassGenericPassword: *const c_void;
        static kSecAttrService: *const c_void;
        static kSecAttrAccount: *const c_void;
        static kSecAttrLabel: *const c_void;
        static kSecValueData: *const c_void;
        static kSecReturnData: *const c_void;
        static kSecMatchLimit: *const c_void;
        static kSecMatchLimitOne: *const c_void;

        fn SecItemCopyMatching(query: *const c_void, result: *mut *const c_void) -> i32;
        fn SecItemAdd(attributes: *const c_void, result: *mut *const c_void) -> i32;
    }

    pub enum KeychainLookup {
        Found([u8; 32]),
        NotFound,
        UserCanceled,
        HeadlessOrLocked,
    }

    pub unsafe fn query_master_key() -> KeychainLookup {
        let dict = CFDictionaryCreateMutable(
            std::ptr::null(),
            6,
            std::ptr::addr_of!(kCFTypeDictionaryKeyCallBacks).cast::<c_void>(),
            std::ptr::addr_of!(kCFTypeDictionaryValueCallBacks).cast::<c_void>(),
        );
        if dict.is_null() {
            return KeychainLookup::HeadlessOrLocked;
        }

        let service = CFStringCreateWithCString(
            std::ptr::null(),
            c"com.lumina.embyplayer".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let account = CFStringCreateWithCString(
            std::ptr::null(),
            c"master-vault-key".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        if service.is_null() || account.is_null() {
            if !account.is_null() {
                CFRelease(account);
            }
            if !service.is_null() {
                CFRelease(service);
            }
            CFRelease(dict);
            return KeychainLookup::HeadlessOrLocked;
        }

        CFDictionarySetValue(dict, kSecClass, kSecClassGenericPassword);
        CFDictionarySetValue(dict, kSecAttrService, service);
        CFDictionarySetValue(dict, kSecAttrAccount, account);
        CFDictionarySetValue(dict, kSecReturnData, kCFBooleanTrue);
        CFDictionarySetValue(dict, kSecMatchLimit, kSecMatchLimitOne);

        let mut data_ref: *const c_void = std::ptr::null();
        let status = SecItemCopyMatching(dict, &mut data_ref);

        CFRelease(account);
        CFRelease(service);
        CFRelease(dict);

        match status {
            ERR_SEC_SUCCESS if !data_ref.is_null() => {
                let len = CFDataGetLength(data_ref);
                let ptr = CFDataGetBytePtr(data_ref);
                let parsed = if !ptr.is_null() && len >= 0 {
                    let slice = std::slice::from_raw_parts(ptr, len as usize);
                    if slice.len() == 32 {
                        let mut k = [0u8; 32];
                        k.copy_from_slice(slice);
                        Some(k)
                    } else if let Ok(txt) = std::str::from_utf8(slice) {
                        hex::decode(txt.trim()).ok().and_then(|v| {
                            if v.len() == 32 {
                                let mut k = [0u8; 32];
                                k.copy_from_slice(&v);
                                Some(k)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };
                CFRelease(data_ref);
                match parsed {
                    Some(k) => KeychainLookup::Found(k),
                    None => KeychainLookup::HeadlessOrLocked,
                }
            }
            ERR_SEC_ITEM_NOT_FOUND => KeychainLookup::NotFound,
            ERR_SEC_USER_CANCELED => KeychainLookup::UserCanceled,
            _ => KeychainLookup::HeadlessOrLocked,
        }
    }

    /// Non-destructive Keychain insert (`SecItemAdd` NEVER overwrites an existing Keychain entry).
    pub unsafe fn insert_master_key_if_absent(fresh: &[u8; 32]) -> Result<[u8; 32], i32> {
        let dict = CFDictionaryCreateMutable(
            std::ptr::null(),
            6,
            std::ptr::addr_of!(kCFTypeDictionaryKeyCallBacks).cast::<c_void>(),
            std::ptr::addr_of!(kCFTypeDictionaryValueCallBacks).cast::<c_void>(),
        );
        if dict.is_null() {
            return Err(-1);
        }

        let service = CFStringCreateWithCString(
            std::ptr::null(),
            c"com.lumina.embyplayer".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let account = CFStringCreateWithCString(
            std::ptr::null(),
            c"master-vault-key".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let label = CFStringCreateWithCString(
            std::ptr::null(),
            c"Lumina Emby Player Secret Vault".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let hex_bytes = hex::encode(fresh);
        let value_data = CFDataCreate(
            std::ptr::null(),
            hex_bytes.as_ptr(),
            hex_bytes.len() as isize,
        );
        if service.is_null() || account.is_null() || label.is_null() || value_data.is_null() {
            if !value_data.is_null() {
                CFRelease(value_data);
            }
            if !label.is_null() {
                CFRelease(label);
            }
            if !account.is_null() {
                CFRelease(account);
            }
            if !service.is_null() {
                CFRelease(service);
            }
            CFRelease(dict);
            return Err(-1);
        }

        CFDictionarySetValue(dict, kSecClass, kSecClassGenericPassword);
        CFDictionarySetValue(dict, kSecAttrService, service);
        CFDictionarySetValue(dict, kSecAttrAccount, account);
        CFDictionarySetValue(dict, kSecAttrLabel, label);
        CFDictionarySetValue(dict, kSecValueData, value_data);

        let status = SecItemAdd(dict, std::ptr::null_mut());

        CFRelease(value_data);
        CFRelease(label);
        CFRelease(account);
        CFRelease(service);
        CFRelease(dict);

        if status == ERR_SEC_SUCCESS {
            Ok(*fresh)
        } else if status == ERR_SEC_DUPLICATE_ITEM {
            if let KeychainLookup::Found(existing) = query_master_key() {
                Ok(existing)
            } else {
                Err(status)
            }
        } else {
            Err(status)
        }
    }
}

#[cfg(not(windows))]
fn load_or_create_unix_master_key() -> Result<[u8; 32], String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let vault_dir = if cfg!(target_os = "macos") {
        home.join("Library")
            .join("Application Support")
            .join("com.lumina.embyplayer")
    } else {
        home.join(".config").join("com.lumina.embyplayer")
    };
    let _ = fs::create_dir_all(&vault_dir);
    let key_file = vault_dir.join(".vault_key");

    let existing_file_key: Option<[u8; 32]> = fs::read_to_string(&key_file)
        .ok()
        .and_then(|raw| hex::decode(raw.trim()).ok())
        .and_then(|bytes| {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                Some(key)
            } else {
                None
            }
        });

    #[cfg(target_os = "macos")]
    unsafe {
        use macos_keychain::{insert_master_key_if_absent, query_master_key, KeychainLookup};
        match query_master_key() {
            KeychainLookup::Found(k) => return Ok(k),
            KeychainLookup::NotFound => {
                // Migrate any pre-existing `.vault_key` into Keychain without clobbering saved credentials
                let candidate = existing_file_key.unwrap_or_else(generate_vault_key_32);
                if let Ok(saved) = insert_master_key_if_absent(&candidate) {
                    if existing_file_key.is_some() {
                        let _ = fs::remove_file(&key_file);
                    }
                    return Ok(saved);
                }
            }
            KeychainLookup::UserCanceled => {
                return Err("已拒绝 macOS 钥匙串访问授权，无法解密已保存的服务器凭证".to_string());
            }
            KeychainLookup::HeadlessOrLocked => {
                // Fall through to 0600 file vault ONLY for headless CI runners without a GUI Keychain session
            }
        }
    }

    if let Some(existing) = existing_file_key {
        return Ok(existing);
    }

    let fresh = generate_vault_key_32();
    let hex_data = hex::encode(fresh);

    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true).mode(0o600);
        let mut f = opts
            .open(&key_file)
            .map_err(|e| format!("Failed to create 0600 local vault key: {e}"))?;
        let _ = fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600));
        f.write_all(hex_data.as_bytes())
            .map_err(|e| format!("Failed to write local vault key: {e}"))?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&key_file, hex_data)
            .map_err(|e| format!("Failed to persist local vault key: {e}"))?;
    }

    Ok(fresh)
}

#[cfg(any(not(windows), test))]
fn seal_aead_v2_with_master_key(
    master_key: &[u8; 32],
    nonce_12: &[u8; 12],
    plain: &[u8],
) -> Result<String, String> {
    use chacha20poly1305::{
        aead::{Aead, KeyInit, Payload},
        ChaCha20Poly1305, Nonce,
    };
    use sha2::{Digest, Sha256};

    let subkey: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(master_key);
        h.update(b"lumina-vault-aead-v2");
        h.finalize().into()
    };
    let cipher = ChaCha20Poly1305::new((&subkey).into());
    let ct = cipher
        .encrypt(
            Nonce::from_slice(nonce_12),
            Payload {
                msg: plain,
                aad: b"lumina-vault-aead-v2",
            },
        )
        .map_err(|_| "Vault ChaCha20-Poly1305 seal failed".to_string())?;

    let mut payload = Vec::with_capacity(12 + ct.len());
    payload.extend_from_slice(nonce_12);
    payload.extend_from_slice(&ct);
    Ok(format!("v2:{}", BASE64.encode(payload)))
}

#[cfg(test)]
fn seal_legacy_v1_with_master_key(master_key: &[u8; 32], nonce: &[u8; 16], plain: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    let enc_key: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(master_key);
        h.update(b"lumina-vault-enc-v1");
        h.update(nonce);
        h.finalize().into()
    };
    let mac_key: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(master_key);
        h.update(b"lumina-vault-mac-v1");
        h.finalize().into()
    };

    let mut ciphertext = Vec::with_capacity(plain.len());
    for (block_idx, chunk) in plain.chunks(32).enumerate() {
        let mut h = Sha256::new();
        h.update(enc_key);
        h.update(nonce);
        h.update((block_idx as u64).to_le_bytes());
        let stream_block: [u8; 32] = h.finalize().into();
        for (i, &b) in chunk.iter().enumerate() {
            ciphertext.push(b ^ stream_block[i]);
        }
    }

    let tag = hmac_sha256_tag(&mac_key, &[b"v1", nonce.as_slice(), &ciphertext]);
    let mut payload = Vec::with_capacity(16 + 32 + ciphertext.len());
    payload.extend_from_slice(nonce);
    payload.extend_from_slice(&tag);
    payload.extend_from_slice(&ciphertext);

    format!("v1:{}", BASE64.encode(payload))
}

#[cfg(any(not(windows), test))]
fn open_with_master_key(
    master_key: &[u8; 32],
    sealed: &str,
) -> Result<Vec<u8>, String> {
    let trimmed = sealed.trim();
    if let Some(b64_v2) = trimmed.strip_prefix("v2:") {
        use chacha20poly1305::{
            aead::{Aead, KeyInit, Payload},
            ChaCha20Poly1305, Nonce,
        };
        use sha2::{Digest, Sha256};

        let raw = BASE64
            .decode(b64_v2)
            .map_err(|e| format!("Vault v2 base64 error: {e}"))?;
        if raw.len() < 12 + 16 {
            return Err("Vault v2 ciphertext truncated".to_string());
        }
        let subkey: [u8; 32] = {
            let mut h = Sha256::new();
            h.update(master_key);
            h.update(b"lumina-vault-aead-v2");
            h.finalize().into()
        };
        let cipher = ChaCha20Poly1305::new((&subkey).into());
        return cipher
            .decrypt(
                Nonce::from_slice(&raw[..12]),
                Payload {
                    msg: &raw[12..],
                    aad: b"lumina-vault-aead-v2",
                },
            )
            .map_err(|_| "Vault v2 AEAD authentication failed".to_string());
    }

    use sha2::{Digest, Sha256};

    let b64_part = trimmed
        .strip_prefix("v1:")
        .ok_or_else(|| "Unsupported vault token version".to_string())?;
    let raw = BASE64
        .decode(b64_part)
        .map_err(|e| format!("Vault base64 error: {e}"))?;
    if raw.len() < 48 {
        return Err("Vault ciphertext truncated".to_string());
    }

    let nonce: [u8; 16] = raw[..16].try_into().unwrap();
    let expected_tag = &raw[16..48];
    let ciphertext = &raw[48..];

    let mac_key: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(master_key);
        h.update(b"lumina-vault-mac-v1");
        h.finalize().into()
    };
    let actual_tag = hmac_sha256_tag(&mac_key, &[b"v1", nonce.as_slice(), ciphertext]);

    let mut diff = 0u8;
    for (a, b) in actual_tag.iter().zip(expected_tag.iter()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err("Vault authentication tag mismatch".to_string());
    }

    let enc_key: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(master_key);
        h.update(b"lumina-vault-enc-v1");
        h.update(nonce);
        h.finalize().into()
    };

    let mut plain = Vec::with_capacity(ciphertext.len());
    for (block_idx, chunk) in ciphertext.chunks(32).enumerate() {
        let mut h = Sha256::new();
        h.update(enc_key);
        h.update(nonce);
        h.update((block_idx as u64).to_le_bytes());
        let stream_block: [u8; 32] = h.finalize().into();
        for (i, &b) in chunk.iter().enumerate() {
            plain.push(b ^ stream_block[i]);
        }
    }
    Ok(plain)
}

#[cfg(any(not(windows), test))]
fn hmac_sha256_tag(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for (i, &k) in key.iter().enumerate() {
        ipad[i] ^= k;
        opad[i] ^= k;
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    for p in parts {
        inner.update(p);
    }
    let inner_hash: [u8; 32] = inner.finalize().into();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vault_authenticated_cipher_roundtrip_and_tamper_rejection() {
        let key = [0x42u8; 32];
        let nonce_v1 = [0x19u8; 16];
        let nonce_v2 = [0x27u8; 12];
        let secret = "emby_secret_access_token_9876543210_中文密钥";

        // 1. New v2 ChaCha20-Poly1305 AEAD format
        let sealed_v2 = seal_aead_v2_with_master_key(&key, &nonce_v2, secret.as_bytes())
            .expect("v2 seal ok");
        assert!(sealed_v2.starts_with("v2:"));
        let opened_v2 = open_with_master_key(&key, &sealed_v2).expect("valid v2 vault token");
        assert_eq!(String::from_utf8(opened_v2).unwrap(), secret);

        // 2. Legacy v1 backward-compatible decryption
        let sealed_v1 = seal_legacy_v1_with_master_key(&key, &nonce_v1, secret.as_bytes());
        assert!(sealed_v1.starts_with("v1:"));
        let opened_v1 = open_with_master_key(&key, &sealed_v1).expect("valid v1 vault token");
        assert_eq!(String::from_utf8(opened_v1).unwrap(), secret);

        // 3. Wrong key must fail both v2 Poly1305 and v1 HMAC checks
        let wrong_key = [0x43u8; 32];
        assert!(open_with_master_key(&wrong_key, &sealed_v2).is_err());
        assert!(open_with_master_key(&wrong_key, &sealed_v1).is_err());
    }

    #[test]
    fn test_injected_mobile_secret_vault_isolates_storage_and_server_tokens() {
        struct MockMobileVault;
        impl SecretVault for MockMobileVault {
            fn seal(&self, plaintext: &str) -> Result<String, String> {
                Ok(format!("ios_kc:{}", BASE64.encode(plaintext.as_bytes())))
            }
            fn open(&self, ciphertext: &str) -> Result<String, String> {
                let b64 = ciphertext
                    .strip_prefix("ios_kc:")
                    .ok_or_else(|| "not ios_kc".to_string())?;
                let bytes = BASE64.decode(b64).map_err(|e| e.to_string())?;
                String::from_utf8(bytes).map_err(|e| e.to_string())
            }
        }

        let tmp = std::env::temp_dir().join(format!("lumina_vault_inj_{}", Uuid::new_v4()));
        let vault: Arc<dyn SecretVault> = Arc::new(MockMobileVault);
        let mgr = StorageManager::with_vault(tmp.join("data"), tmp.join("cache"), vault.clone());
        let enc_tok = mgr.seal_secret("tok-abc").unwrap();
        assert!(enc_tok.starts_with("ios_kc:"));

        mgr.config.write().settings.tmdb_api_key = Some("tmdb-xyz".to_string());
        mgr.config.write().servers.push(EmbyServerProfile {
            id: "s1".to_string(),
            name: "NAS".to_string(),
            server_system_name: None,
            server_type: "emby".to_string(),
            routes: vec![],
            active_route_id: String::new(),
            username: "u".to_string(),
            user_id: "uid".to_string(),
            encrypted_token: enc_tok,
            identity: ClientIdentityConfig::default(),
            vault_override: Some(VaultHandle(vault.clone())),
        });
        mgr.save();

        // Reload with injected vault and verify seamless decryption
        let mgr2 = StorageManager::with_vault(tmp.join("data"), tmp.join("cache"), vault);
        assert_eq!(
            mgr2.config.read().settings.tmdb_api_key.as_deref(),
            Some("tmdb-xyz")
        );
        let srv = mgr2.get_server("s1").unwrap();
        assert_eq!(srv.access_token().unwrap(), "tok-abc");
        let _ = fs::remove_dir_all(&tmp);
    }
}
