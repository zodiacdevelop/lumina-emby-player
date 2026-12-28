use crate::fs_utils::{enforce_dirs_lru_budget, AtomicJsonStore};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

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
                    .unwrap_or_else(|| "Windows 11 PC".to_string()),
                self.custom_version
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "0.2.0".to_string()),
                self.custom_user_agent
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "LuminaPlayer/0.2.0 (Windows NT 10.0; Win64; x64)".to_string()),
            ),
            _ => (
                "Lumina".to_string(),
                "Windows 11 PC".to_string(),
                "0.2.0".to_string(),
                "LuminaPlayer/0.2.0 (Windows NT 10.0; Win64; x64)".to_string(),
            ),
        }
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
    /// Encrypted via Windows DPAPI (base64)
    pub encrypted_token: String,
    pub identity: ClientIdentityConfig,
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
        dpapi_decrypt(&self.encrypted_token)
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
    /// "d3d11va" | "nvdec" | "auto-safe"
    pub hwdec_mode: String,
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

fn default_close_behavior() -> String {
    "ask".to_string()
}

fn default_danmaku_api_base() -> String {
    "https://api.dandanplay.net".to_string()
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            custom_proxy_url: default_custom_proxy_url(),
            hdr_mode: "auto".to_string(),
            audio_exclusive_passthrough: false,
            audio_night_mode: false,
            hwdec_mode: "d3d11va".to_string(),
            buffer_size_mb: 256,
            skip_intro_mode: "button".to_string(),
            hold_speed_multiplier: 2.5,
            hdr_subtitle_peak_nits: default_hdr_sub_peak_nits(),
            pgs_hdr_gray_dimming: true,
            subtitle_scale: 1.0,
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
    pub app_data_dir: PathBuf,
    pub app_cache_dir: PathBuf,
    pub image_cache_dir: PathBuf,
    pub sub_cache_dir: PathBuf,
    pub config: RwLock<PersistedConfig>,
}

impl StorageManager {
    pub fn new(app_data_dir: PathBuf, app_cache_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&app_data_dir);
        let image_cache_dir = app_cache_dir.join("images");
        let sub_cache_dir = app_cache_dir.join("subtitles");
        let _ = fs::create_dir_all(&image_cache_dir);
        let _ = fs::create_dir_all(&sub_cache_dir);

        let config_path = app_data_dir.join("config.json");
        let existed = config_path.exists();
        let store = AtomicJsonStore::new(config_path);
        let (mut config, had_corruption): (PersistedConfig, bool) = store.load_or_backup_default();

        // Hydrate decrypted API keys into runtime memory & auto-migrate any legacy plaintext fields
        let migrated = hydrate_runtime_secrets(&mut config);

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

    pub fn save(&self) {
        let mut disk_copy = self.config.read().clone();
        seal_secrets_for_disk(&mut disk_copy);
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
            .cloned()
    }

    pub fn active_server(&self) -> Option<EmbyServerProfile> {
        let cfg = self.config.read();
        if let Some(active_id) = &cfg.active_server_id {
            if let Some(found) = cfg.servers.iter().find(|s| &s.id == active_id) {
                return Some(found.clone());
            }
        }
        cfg.servers.first().cloned()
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

        let out = {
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
            cfg.local_history.clone()
        };
        self.save();
        out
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
        let out = {
            let mut cfg = self.config.write();
            cfg.local_history
                .retain(|r| !r.file_path.eq_ignore_ascii_case(file_path));
            cfg.local_history.clone()
        };
        self.save();
        out
    }
}

fn hydrate_runtime_secrets(cfg: &mut PersistedConfig) -> bool {
    let mut had_legacy_plaintext = false;

    let merge_one = |plain_slot: &mut Option<String>,
                     enc_slot: &Option<String>,
                     migrated: &mut bool| {
        if plain_slot.as_ref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
            *migrated = true;
        } else if let Some(enc) = enc_slot {
            if let Ok(dec) = dpapi_decrypt(enc) {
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

    had_legacy_plaintext
}

fn seal_secrets_for_disk(cfg: &mut PersistedConfig) {
    let enc_opt = |plain: &mut Option<String>| -> Option<String> {
        let val = plain.take()?.trim().to_string();
        if val.is_empty() {
            None
        } else {
            dpapi_encrypt(&val).ok()
        }
    };

    cfg.encrypted_secrets.assrt_api_token_enc = enc_opt(&mut cfg.settings.assrt_api_token);
    cfg.encrypted_secrets.opensubtitles_api_key_enc =
        enc_opt(&mut cfg.settings.opensubtitles_api_key);
    cfg.encrypted_secrets.tmdb_api_key_enc = enc_opt(&mut cfg.settings.tmdb_api_key);
    cfg.encrypted_secrets.danmaku_app_secret_enc = enc_opt(&mut cfg.settings.danmaku_app_secret);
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
