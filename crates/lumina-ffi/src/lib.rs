use lumina_core::danmaku::{DanmakuEndpointAuth, DanmakuService};
use lumina_core::downloads::DownloadManager;
use lumina_core::emby::{
    normalize_server_url, normalize_stream_container_ext, EmbyClient, LibraryQueryParams,
};
use lumina_core::iptv::IptvManager;
use lumina_core::proxy::ProxyManager;
use lumina_core::sources::ExternalSourceManager;
use lumina_core::storage::{
    ClientIdentityConfig, DesktopSecretVault, EmbyServerProfile, PlayerSettings, ServerRoute,
    StorageManager, VaultHandle,
};
use lumina_core::subtitle::SubtitleService;
use lumina_core::sync::CloudSyncService;
use lumina_core::traits::{CoreEventSink, CoreSpawner, SecretVault, TokioHandleSpawner};
use std::path::PathBuf;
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
    fn seal(&self, plaintext: String) -> Result<String, LuminaFfiError>;
    fn open(&self, ciphertext: String) -> Result<String, LuminaFfiError>;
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
            .seal(plaintext.to_string())
            .map_err(|e| e.to_string())
    }

    fn open(&self, ciphertext: &str) -> Result<String, String> {
        self.0
            .open(ciphertext.to_string())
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiServerRoute {
    pub id: String,
    pub label: String,
    pub url: String,
    pub last_ping_ms: Option<u64>,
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
pub struct FfiPlaybackStream {
    pub play_session_id: String,
    pub media_source_id: String,
    pub direct_stream_url: String,
    /// Local 127.0.0.1 HTTP Range & 302 auth-stripping relay URL directly playable by
    /// Apple AVPlayer / KSPlayer and Android Media3 (ExoPlayer) / libmpv.
    pub local_relay_url: String,
    pub user_agent: String,
    pub start_position_sec: f64,
    pub duration_sec: f64,
    pub intro_start_sec: Option<f64>,
    pub intro_end_sec: Option<f64>,
    pub credits_start_sec: Option<f64>,
    pub raw_session_json: String,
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

/// Primary thread-safe cross-platform runtime object exported to Swift (iOS/tvOS)
/// and Kotlin (Android/Android TV) via Mozilla UniFFI.
#[derive(uniffi::Object)]
pub struct LuminaCoreRuntime {
    storage: Arc<StorageManager>,
    proxy: Arc<ProxyManager>,
    emby: Arc<EmbyClient>,
    danmaku: Arc<DanmakuService>,
    #[allow(dead_code)]
    subtitle: Arc<SubtitleService>,
    #[allow(dead_code)]
    downloads: Arc<DownloadManager>,
    iptv: Arc<IptvManager>,
    sources: Arc<ExternalSourceManager>,
    sync: Arc<CloudSyncService>,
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLibraryQuery {
    pub server_id: String,
    pub parent_id: Option<String>,
    pub include_item_types: Option<String>,
    pub search_term: Option<String>,
    pub genre: Option<String>,
    pub is_favorite: Option<bool>,
    pub is_played: Option<bool>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub start_index: u32,
    pub limit: u32,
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
        let emby = Arc::new(EmbyClient::new(proxy.clone()));
        let danmaku = Arc::new(DanmakuService::new(proxy.clone()));
        let subtitle = Arc::new(SubtitleService::new(proxy.clone()));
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

        Ok(Arc::new(Self {
            storage,
            proxy,
            emby,
            danmaku,
            subtitle,
            downloads,
            iptv,
            sources,
            sync,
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

    pub fn switch_active_server(&self, server_id: String) -> Result<FfiServerSummary, LuminaFfiError> {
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
        let settings = self.storage.config.read().settings.clone();
        serde_json::to_string(&settings).map_err(LuminaFfiError::from)
    }

    pub fn update_settings_json(&self, settings_json: String) -> Result<String, LuminaFfiError> {
        let parsed: PlayerSettings = serde_json::from_str(&settings_json)?;
        let proxy_changed = {
            let mut cfg = self.storage.config.write();
            let changed = cfg.settings.proxy_mode != parsed.proxy_mode
                || cfg.settings.custom_proxy_url != parsed.custom_proxy_url;
            cfg.settings = parsed.clone();
            changed
        };
        self.storage.save();
        if proxy_changed {
            self.proxy
                .update_config(parsed.proxy_mode.clone(), parsed.custom_proxy_url.clone());
        }
        serde_json::to_string(&parsed).map_err(LuminaFfiError::from)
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
        }
        self.storage.save();
    }

    pub fn get_iptv_state_json(&self) -> Result<String, LuminaFfiError> {
        serde_json::to_string(&self.iptv.get_state_payload()).map_err(LuminaFfiError::from)
    }

    pub fn get_external_sources_json(&self) -> Result<String, LuminaFfiError> {
        serde_json::to_string(&self.sources.get_payload()).map_err(LuminaFfiError::from)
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
            let summary = FfiServerSummary::from(&profile);
            {
                let mut cfg = storage.config.write();
                cfg.active_server_id = Some(profile.id.clone());
                cfg.servers.push(profile);
            }
            storage.save();
            Ok(summary)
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
                start_index: query.start_index as usize,
                limit: query.limit.clamp(1, 200) as usize,
            };
            let env = emby.query_items(&srv, &dev, &params).await?;
            serde_json::to_string(&env).map_err(LuminaFfiError::from)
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

    pub async fn resolve_playback_stream(
        &self,
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
        resume_position: bool,
    ) -> Result<FfiPlaybackStream, LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        let proxy = self.proxy.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            let resolved = emby
                .resolve_direct_playback(
                    &srv,
                    &dev,
                    &item_id,
                    media_source_id.as_deref(),
                    resume_position,
                )
                .await?;
            let selected_src = resolved
                .media_sources
                .iter()
                .find(|m| m.id == resolved.media_source_id)
                .or_else(|| resolved.media_sources.first());
            let ext = normalize_stream_container_ext(
                selected_src.and_then(|m| m.container.as_deref()),
                selected_src.and_then(|m| m.path.as_deref()),
            );
            let local_relay_url = proxy.register_authenticated_stream(
                resolved.direct_stream_url.clone(),
                resolved.user_agent.clone(),
                resolved.stream_auth_header.clone(),
                Some(&ext),
            );
            let raw_session_json = serde_json::to_string(&resolved)?;
            Ok(FfiPlaybackStream {
                play_session_id: resolved.play_session_id,
                media_source_id: resolved.media_source_id,
                direct_stream_url: resolved.direct_stream_url,
                local_relay_url,
                user_agent: resolved.user_agent,
                start_position_sec: resolved.start_position_sec,
                duration_sec: resolved.duration_sec,
                intro_start_sec: resolved.segments.intro_start_sec,
                intro_end_sec: resolved.segments.intro_end_sec,
                credits_start_sec: resolved.segments.credits_start_sec,
                raw_session_json,
            })
        })
        .await
    }

    pub async fn report_playback_progress(
        &self,
        report: FfiProgressReport,
    ) -> Result<(), LuminaFfiError> {
        let storage = self.storage.clone();
        let emby = self.emby.clone();
        run_on_tokio(async move {
            let srv = storage
                .get_server(&report.server_id)
                .ok_or_else(|| LuminaFfiError::Runtime("未找到目标媒体服务器".to_string()))?;
            let dev = storage.device_id();
            if report.stopped {
                emby.report_stopped(
                    &srv,
                    &dev,
                    &report.item_id,
                    &report.media_source_id,
                    &report.play_session_id,
                    report.position_sec,
                )
                .await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    struct MockSwiftKeychainVault;

    impl FfiSecretVault for MockSwiftKeychainVault {
        fn seal(&self, plaintext: String) -> Result<String, LuminaFfiError> {
            Ok(format!("swift_kc::{plaintext}"))
        }

        fn open(&self, ciphertext: String) -> Result<String, LuminaFfiError> {
            ciphertext
                .strip_prefix("swift_kc::")
                .map(str::to_string)
                .ok_or_else(|| LuminaFfiError::Vault("Invalid mock keychain prefix".to_string()))
        }
    }

    #[test]
    fn test_uniffi_runtime_initialization_relay_and_foreign_vault() {
        let tmp = std::env::temp_dir().join(format!("lumina_ffi_test_{}", Uuid::new_v4()));
        let data_dir = tmp.join("data").display().to_string();
        let cache_dir = tmp.join("cache").display().to_string();

        let vault: Arc<dyn FfiSecretVault> = Arc::new(MockSwiftKeychainVault);
        let runtime =
            LuminaCoreRuntime::new(data_dir.clone(), cache_dir.clone(), Some(vault.clone()), None)
                .expect("FFI runtime should initialize cleanly");

        assert_eq!(runtime.core_version(), "0.3.1");
        assert!(!runtime.device_id().is_empty());
        assert!(
            runtime.proxy_relay_port() > 0,
            "Local 302 Range stream relay must bind an active loopback port"
        );

        runtime.configure_cloud_sync(FfiSyncConfigInput {
            provider: "webdav".to_string(),
            endpoint: "https://dav.example.com/lumina/".to_string(),
            username: Some("ios_user".to_string()),
            gist_id: None,
            secret_token: Some("dav_pw_123".to_string()),
            passphrase: Some("e2e_pass_456".to_string()),
            auto_sync_on_startup: true,
        });

        // Reload runtime from disk and confirm secrets sealed via foreign FfiSecretVault re-hydrate intact
        let reloaded = LuminaCoreRuntime::new(data_dir, cache_dir, Some(vault), None)
            .expect("FFI runtime reload ok");
        let settings_json = reloaded.get_settings_json().unwrap();
        let val: serde_json::Value = serde_json::from_str(&settings_json).unwrap();
        assert_eq!(
            val["cloudSync"]["endpoint"].as_str(),
            Some("https://dav.example.com/lumina/")
        );
        assert_eq!(
            val["cloudSync"]["passphrase"].as_str(),
            Some("e2e_pass_456")
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
