use crate::iptv::{IptvManager, LiveSubscription};
use crate::proxy::ProxyManager;
use crate::sources::{ExternalSourceManager, SyncableExternalSource};
use crate::storage::{
    CloudSyncConfig, EmbyServerProfile, LocalPlaybackRecord, PlayerSettings, SeriesSkipRule,
    StorageManager, VaultHandle,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SYNC_ENVELOPE_FORMAT: &str = "lumina-e2e-sync-v1";
const SYNC_AEAD_AAD: &[u8] = b"lumina-e2e-sync-v1";
const PBKDF2_ITERATIONS: u32 = 120_000;
const GIST_SYNC_FILENAME: &str = "lumina_sync_v1.enc.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedSyncEnvelope {
    pub format: String,
    pub kdf: String,
    pub iterations: u32,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
    pub updated_at_ms: u64,
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncableServerRecord {
    pub id: String,
    pub name: String,
    pub server_system_name: Option<String>,
    pub server_type: String,
    pub routes: Vec<crate::storage::ServerRoute>,
    pub active_route_id: String,
    pub username: String,
    pub user_id: String,
    /// Decrypted token protected exclusively inside the E2E ChaCha20-Poly1305 ciphertext
    pub access_token: String,
    pub identity: crate::storage::ClientIdentityConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotPayload {
    pub schema_version: u32,
    pub updated_at_ms: u64,
    pub source_device_id: String,
    #[serde(default)]
    pub servers: Vec<SyncableServerRecord>,
    pub active_server_id: Option<String>,
    pub settings: PlayerSettings,
    #[serde(default)]
    pub series_skip_rules: HashMap<String, SeriesSkipRule>,
    #[serde(default)]
    pub local_history: Vec<LocalPlaybackRecord>,
    #[serde(default)]
    pub iptv_subscriptions: Vec<LiveSubscription>,
    #[serde(default)]
    pub iptv_favorite_ids: Vec<String>,
    #[serde(default)]
    pub external_sources: Vec<SyncableExternalSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncOutcome {
    pub action: String,
    pub updated_at_ms: u64,
    pub servers_merged: usize,
    pub history_merged: usize,
    #[serde(default)]
    pub iptv_merged: usize,
    #[serde(default)]
    pub sources_merged: usize,
    pub gist_id: Option<String>,
    pub message: String,
}

pub struct CloudSyncService {
    storage: Arc<StorageManager>,
    proxy: Arc<ProxyManager>,
    iptv: Option<Arc<IptvManager>>,
    sources: Option<Arc<ExternalSourceManager>>,
    auto_push_gen: AtomicU64,
}

impl CloudSyncService {
    pub fn new(storage: Arc<StorageManager>, proxy: Arc<ProxyManager>) -> Arc<Self> {
        Self::with_managers(storage, proxy, None, None)
    }

    pub fn with_managers(
        storage: Arc<StorageManager>,
        proxy: Arc<ProxyManager>,
        iptv: Option<Arc<IptvManager>>,
        sources: Option<Arc<ExternalSourceManager>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            storage,
            proxy,
            iptv,
            sources,
            auto_push_gen: AtomicU64::new(0),
        })
    }

    /// Runs a non-blocking incremental pull & merge on startup if `enabled && auto_sync_on_startup`.
    pub async fn maybe_auto_pull_on_startup(&self) -> Option<CloudSyncOutcome> {
        let should_run = {
            let cfg = &self.storage.config.read().settings.cloud_sync;
            cfg.enabled && cfg.auto_sync_on_startup
        };
        if !should_run {
            return None;
        }
        self.pull_and_merge().await.ok()
    }

    /// Schedules a 4-second debounced background encrypted push if `enabled && auto_push_on_change`.
    pub fn trigger_auto_push_debounced(self: &Arc<Self>) {
        let should_run = {
            let cfg = &self.storage.config.read().settings.cloud_sync;
            cfg.enabled && cfg.auto_push_on_change
        };
        if !should_run {
            return;
        }
        let gen = self.auto_push_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let svc = self.clone();
        handle.spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            if svc.auto_push_gen.load(Ordering::SeqCst) != gen {
                return;
            }
            let still_enabled = {
                let cfg = &svc.storage.config.read().settings.cloud_sync;
                cfg.enabled && cfg.auto_push_on_change
            };
            if still_enabled {
                let _ = svc.push_snapshot().await;
            }
        });
    }

    pub async fn push_snapshot(&self) -> Result<CloudSyncOutcome, String> {
        let cfg = self.storage.config.read().settings.cloud_sync.clone();
        validate_sync_config(&cfg)?;
        let passphrase = cfg
            .passphrase
            .as_deref()
            .map(str::trim)
            .filter(|s| s.len() >= 4)
            .ok_or_else(|| "请先设置至少 4 位的端到端加密同步口令".to_string())?;

        let snapshot = self.build_local_snapshot();
        let envelope = seal_sync_snapshot(&snapshot, passphrase)?;
        let body_json = serde_json::to_string_pretty(&envelope)
            .map_err(|e| format!("序列化加密同步包失败: {e}"))?;

        let mut returned_gist_id = cfg.gist_id.clone();
        match cfg.provider.as_str() {
            "webdav" => {
                self.webdav_put(&cfg, &body_json).await?;
            }
            "gist" => {
                let gid = self.gist_push(&cfg, &body_json).await?;
                returned_gist_id = Some(gid);
            }
            "s3_url" => {
                self.s3_url_put(&cfg, &body_json).await?;
            }
            other => return Err(format!("不支持的云同步后端: {other}")),
        }

        let now = now_ms();
        {
            let mut st = self.storage.config.write();
            st.settings.cloud_sync.last_sync_ms = Some(now);
            st.settings.cloud_sync.last_sync_status = Some(format!(
                "已加密上传 ({} 服务器 / {} 直播源 / {} WebDAV)",
                snapshot.servers.len(),
                snapshot.iptv_subscriptions.len(),
                snapshot.external_sources.len()
            ));
            if let Some(ref gid) = returned_gist_id {
                st.settings.cloud_sync.gist_id = Some(gid.clone());
            }
        }
        self.storage.save();

        Ok(CloudSyncOutcome {
            action: "push".to_string(),
            updated_at_ms: snapshot.updated_at_ms,
            servers_merged: snapshot.servers.len(),
            history_merged: snapshot.local_history.len(),
            iptv_merged: snapshot.iptv_subscriptions.len(),
            sources_merged: snapshot.external_sources.len(),
            gist_id: returned_gist_id,
            message: format!(
                "已端到端加密上传至 {}（{} 个服务器、{} 个直播源、{} 个 WebDAV 源）",
                provider_label(&cfg.provider),
                snapshot.servers.len(),
                snapshot.iptv_subscriptions.len(),
                snapshot.external_sources.len()
            ),
        })
    }

    pub async fn pull_and_merge(&self) -> Result<CloudSyncOutcome, String> {
        let cfg = self.storage.config.read().settings.cloud_sync.clone();
        validate_sync_config(&cfg)?;
        let passphrase = cfg
            .passphrase
            .as_deref()
            .map(str::trim)
            .filter(|s| s.len() >= 4)
            .ok_or_else(|| "请先输入端到端加密同步口令以解密云端快照".to_string())?;

        let raw_json = match cfg.provider.as_str() {
            "webdav" => self.webdav_get(&cfg).await?,
            "gist" => self.gist_pull(&cfg).await?,
            "s3_url" => self.s3_url_get(&cfg).await?,
            other => return Err(format!("不支持的云同步后端: {other}")),
        };

        let envelope: EncryptedSyncEnvelope = serde_json::from_str(&raw_json)
            .map_err(|e| format!("云端同步文件格式无效: {e}"))?;
        let remote = open_sync_snapshot(&envelope, passphrase)?;
        let remote_iptv_subs = remote.iptv_subscriptions.clone();
        let remote_iptv_favs = remote.iptv_favorite_ids.clone();
        let remote_ext_sources = remote.external_sources.clone();
        let (servers_merged, history_merged) = self.merge_remote_snapshot(remote.clone())?;

        let iptv_fut = async {
            if let Some(iptv) = &self.iptv {
                tokio::time::timeout(
                    std::time::Duration::from_secs(20),
                    iptv.merge_synced_iptv(remote_iptv_subs, remote_iptv_favs),
                )
                .await
                .unwrap_or(0)
            } else {
                0
            }
        };
        let sources_fut = async {
            if let Some(sources) = &self.sources {
                tokio::time::timeout(
                    std::time::Duration::from_secs(20),
                    sources.merge_synced_sources(remote_ext_sources),
                )
                .await
                .unwrap_or(0)
            } else {
                0
            }
        };
        let (iptv_merged, sources_merged) = tokio::join!(iptv_fut, sources_fut);

        let now = now_ms();
        {
            let mut st = self.storage.config.write();
            st.settings.cloud_sync.last_sync_ms = Some(now);
            st.settings.cloud_sync.last_sync_status = Some(format!(
                "已解密合并 ({servers_merged} 服务器 / {iptv_merged} 直播源 / {sources_merged} 存储源)"
            ));
        }
        self.storage.save();

        Ok(CloudSyncOutcome {
            action: "pull".to_string(),
            updated_at_ms: remote.updated_at_ms,
            servers_merged,
            history_merged,
            iptv_merged,
            sources_merged,
            gist_id: cfg.gist_id,
            message: format!(
                "已解密并合并云端配置（{servers_merged} 个服务器、{iptv_merged} 个直播源、{sources_merged} 个存储源）"
            ),
        })
    }

    fn build_local_snapshot(&self) -> SyncSnapshotPayload {
        let cfg = self.storage.config.read();
        let mut servers = Vec::with_capacity(cfg.servers.len());
        for s in &cfg.servers {
            let mut cloned = s.clone();
            if cloned.vault_override.is_none() {
                cloned.vault_override = Some(VaultHandle(self.storage.vault.clone()));
            }
            if let Ok(token) = cloned.access_token() {
                servers.push(SyncableServerRecord {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    server_system_name: s.server_system_name.clone(),
                    server_type: s.server_type.clone(),
                    routes: s.routes.clone(),
                    active_route_id: s.active_route_id.clone(),
                    username: s.username.clone(),
                    user_id: s.user_id.clone(),
                    access_token: token,
                    identity: s.identity.clone(),
                });
            }
        }

        // Strip local cloud sync credentials & device PIN from the synced settings copy
        let mut portable_settings = cfg.settings.clone();
        portable_settings.cloud_sync.secret_token = None;
        portable_settings.cloud_sync.passphrase = None;
        portable_settings.content_filter.pin_code = None;

        let (iptv_subscriptions, iptv_favorite_ids) = self
            .iptv
            .as_ref()
            .map(|m| m.export_syncable_iptv())
            .unwrap_or_default();
        let external_sources = self
            .sources
            .as_ref()
            .map(|m| m.export_syncable_sources())
            .unwrap_or_default();

        SyncSnapshotPayload {
            schema_version: 2,
            updated_at_ms: now_ms(),
            source_device_id: cfg.device_id.clone(),
            servers,
            active_server_id: cfg.active_server_id.clone(),
            settings: portable_settings,
            series_skip_rules: cfg.series_skip_rules.clone(),
            local_history: cfg.local_history.clone(),
            iptv_subscriptions,
            iptv_favorite_ids,
            external_sources,
        }
    }

    fn merge_remote_snapshot(
        &self,
        remote: SyncSnapshotPayload,
    ) -> Result<(usize, usize), String> {
        let mut cfg = self.storage.config.write();

        // 1. Merge servers (re-encrypting tokens with this machine's DPAPI / macOS Keychain!)
        // Matches either by UUID `id` OR by logical server identity `(server_type, user_id, route_url)`
        // so two devices that logged into the same Emby/Jellyfin server independently before enabling
        // sync merge cleanly without creating duplicate server entries or breaking local downloads.
        for rs in remote.servers {
            let Ok(re_encrypted) = self.storage.seal_secret(&rs.access_token) else {
                continue;
            };
            let profile = EmbyServerProfile {
                id: rs.id.clone(),
                name: rs.name,
                server_system_name: rs.server_system_name,
                server_type: rs.server_type,
                routes: rs.routes,
                active_route_id: rs.active_route_id,
                username: rs.username,
                user_id: rs.user_id,
                encrypted_token: re_encrypted,
                identity: rs.identity,
                vault_override: Some(VaultHandle(self.storage.vault.clone())),
            };
            if let Some(existing) = cfg
                .servers
                .iter_mut()
                .find(|s| is_same_logical_server(s, &profile))
            {
                let preserved_local_id = existing.id.clone();
                let merged_routes = merge_server_routes(&existing.routes, &profile.routes);
                let next_active_route = if merged_routes
                    .iter()
                    .any(|r| r.id == existing.active_route_id)
                {
                    existing.active_route_id.clone()
                } else {
                    merged_routes
                        .first()
                        .map(|r| r.id.clone())
                        .unwrap_or_else(|| profile.active_route_id.clone())
                };
                *existing = profile;
                existing.id = preserved_local_id;
                existing.routes = merged_routes;
                existing.active_route_id = next_active_route;
            } else {
                cfg.servers.push(profile);
            }
        }
        if cfg.active_server_id.is_none()
            || !cfg
                .servers
                .iter()
                .any(|s| Some(s.id.as_str()) == cfg.active_server_id.as_deref())
        {
            let remote_valid = remote
                .active_server_id
                .filter(|rid| cfg.servers.iter().any(|s| &s.id == rid));
            cfg.active_server_id =
                remote_valid.or_else(|| cfg.servers.first().map(|s| s.id.clone()));
        }

        // 2. Merge series skip rules
        for (k, v) in remote.series_skip_rules {
            cfg.series_skip_rules.insert(k, v);
        }

        // 3. Merge local playback history keeping newest timestamp per path
        merge_local_history(&mut cfg.local_history, remote.local_history);

        // 4. Apply portable settings while strictly preserving THIS device's machine-local
        // settings (sync auth, OS hardware decoder, macOS render backend, local proxy, local
        // filesystem shader paths, window close behavior, and non-empty local API keys).
        cfg.settings = merge_portable_player_settings(&cfg.settings, remote.settings);

        Ok((cfg.servers.len(), cfg.local_history.len()))
    }

    async fn webdav_put(&self, cfg: &CloudSyncConfig, body: &str) -> Result<(), String> {
        let target_url = resolve_webdav_sync_url(&cfg.endpoint)?;
        let mut req = self
            .proxy
            .api_client()
            .put(&target_url)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body.to_string());
        if let Some(auth) = build_webdav_basic_auth(cfg) {
            req = req.header(AUTHORIZATION, auth);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("WebDAV 上传失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("WebDAV 上传返回 HTTP {}", resp.status()));
        }
        Ok(())
    }

    async fn webdav_get(&self, cfg: &CloudSyncConfig) -> Result<String, String> {
        let target_url = resolve_webdav_sync_url(&cfg.endpoint)?;
        let mut req = self.proxy.api_client().get(&target_url);
        if let Some(auth) = build_webdav_basic_auth(cfg) {
            req = req.header(AUTHORIZATION, auth);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("WebDAV 拉取失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("WebDAV 拉取返回 HTTP {}", resp.status()));
        }
        resp.text().await.map_err(|e| format!("读取响应失败: {e}"))
    }

    async fn gist_push(&self, cfg: &CloudSyncConfig, body: &str) -> Result<String, String> {
        let token = cfg
            .secret_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "GitHub Gist 同步需要填写 Personal Access Token (gist 权限)".to_string())?;
        let payload = serde_json::json!({
            "description": "Lumina End-to-End Encrypted Config Sync",
            "public": false,
            "files": {
                GIST_SYNC_FILENAME: {
                    "content": body
                }
            }
        });

        let client = self.proxy.api_client();
        let gist_id_opt = cfg
            .gist_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let req = if let Some(gid) = gist_id_opt {
            client.patch(format!("https://api.github.com/gists/{gid}"))
        } else {
            client.post("https://api.github.com/gists")
        };

        let resp = req
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(ACCEPT, "application/vnd.github+json")
            .header(USER_AGENT, "Lumina-Sync/0.3")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("GitHub Gist 上传失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("GitHub Gist API 返回 HTTP {}", resp.status()));
        }
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("解析 Gist 响应失败: {e}"))?;
        let id = val
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| gist_id_opt.map(|s| s.to_string()))
            .ok_or_else(|| "Gist 响应缺少 id".to_string())?;
        Ok(id)
    }

    async fn gist_pull(&self, cfg: &CloudSyncConfig) -> Result<String, String> {
        let token = cfg
            .secret_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "GitHub Gist 拉取需要填写 Personal Access Token".to_string())?;
        let gid = cfg
            .gist_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "请先填入目标 Gist ID（或先在主设备执行一次上传自动创建）".to_string())?;

        let resp = self
            .proxy
            .api_client()
            .get(format!("https://api.github.com/gists/{gid}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(ACCEPT, "application/vnd.github+json")
            .header(USER_AGENT, "Lumina-Sync/0.3")
            .send()
            .await
            .map_err(|e| format!("GitHub Gist 拉取失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("GitHub Gist API 返回 HTTP {}", resp.status()));
        }
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("解析 Gist 响应失败: {e}"))?;
        let file_obj = val
            .get("files")
            .and_then(|f| f.get(GIST_SYNC_FILENAME))
            .ok_or_else(|| format!("Gist 中未找到 {GIST_SYNC_FILENAME}"))?;

        if file_obj.get("truncated").and_then(|v| v.as_bool()) == Some(true) {
            if let Some(raw_url) = file_obj
                .get("raw_url")
                .and_then(|v| v.as_str())
                .filter(|u| u.starts_with("https://"))
            {
                let raw_resp = self
                    .proxy
                    .api_client()
                    .get(raw_url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(USER_AGENT, "Lumina-Sync/0.3")
                    .send()
                    .await
                    .map_err(|e| format!("拉取 Gist raw_url 失败: {e}"))?;
                if !raw_resp.status().is_success() {
                    return Err(format!("Gist raw_url 返回 HTTP {}", raw_resp.status()));
                }
                return raw_resp
                    .text()
                    .await
                    .map_err(|e| format!("读取 Gist 完整内容失败: {e}"));
            }
        }

        file_obj
            .get("content")
            .and_then(|c| c.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("Gist 文件 {GIST_SYNC_FILENAME} 内容为空"))
    }

    async fn s3_url_put(&self, cfg: &CloudSyncConfig, body: &str) -> Result<(), String> {
        let url = cfg.endpoint.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("请输入有效的 S3 / R2 对象 URL".to_string());
        }
        let mut req = self
            .proxy
            .api_client()
            .put(url)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body.to_string());
        if let Some(tok) = cfg.secret_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let auth_val = if tok.contains(' ') {
                tok.to_string()
            } else {
                format!("Bearer {tok}")
            };
            req = req.header(AUTHORIZATION, auth_val);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("S3 / R2 上传失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("S3 / R2 上传返回 HTTP {}", resp.status()));
        }
        Ok(())
    }

    async fn s3_url_get(&self, cfg: &CloudSyncConfig) -> Result<String, String> {
        let url = cfg.endpoint.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("请输入有效的 S3 / R2 对象 URL".to_string());
        }
        let mut req = self.proxy.api_client().get(url);
        if let Some(tok) = cfg.secret_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let auth_val = if tok.contains(' ') {
                tok.to_string()
            } else {
                format!("Bearer {tok}")
            };
            req = req.header(AUTHORIZATION, auth_val);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("S3 / R2 拉取失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("S3 / R2 拉取返回 HTTP {}", resp.status()));
        }
        resp.text().await.map_err(|e| format!("读取响应失败: {e}"))
    }
}

fn validate_sync_config(cfg: &CloudSyncConfig) -> Result<(), String> {
    match cfg.provider.as_str() {
        "webdav" | "s3_url" => {
            let ep = cfg.endpoint.trim();
            if !(ep.starts_with("https://") || ep.starts_with("http://")) {
                return Err("请填写以 http:// 或 https:// 开头的同步地址".to_string());
            }
            Ok(())
        }
        "gist" => Ok(()),
        other => Err(format!("未知同步后端: {other}")),
    }
}

fn provider_label(p: &str) -> &'static str {
    match p {
        "webdav" => "WebDAV",
        "gist" => "GitHub Private Gist",
        "s3_url" => "S3 / R2 兼容存储",
        _ => "云端",
    }
}

fn resolve_webdav_sync_url(endpoint: &str) -> Result<String, String> {
    let trimmed = endpoint.trim();
    if trimmed.ends_with(".json") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("{}/{GIST_SYNC_FILENAME}", trimmed.trim_end_matches('/')))
    }
}

fn build_webdav_basic_auth(cfg: &CloudSyncConfig) -> Option<String> {
    let user = cfg.username.as_deref()?.trim();
    if user.is_empty() {
        return None;
    }
    let pw = cfg.secret_token.as_deref().unwrap_or_default();
    Some(format!("Basic {}", BASE64.encode(format!("{user}:{pw}"))))
}

fn merge_local_history(target: &mut Vec<LocalPlaybackRecord>, incoming: Vec<LocalPlaybackRecord>) {
    for rec in incoming {
        if let Some(existing) = target
            .iter_mut()
            .find(|r| r.file_path.eq_ignore_ascii_case(&rec.file_path))
        {
            if rec.last_played_ms > existing.last_played_ms {
                *existing = rec;
            }
        } else {
            target.push(rec);
        }
    }
    target.sort_by_key(|a| std::cmp::Reverse(a.last_played_ms));
    if target.len() > 60 {
        target.truncate(60);
    }
}

/// RFC 2104 HMAC-SHA256 using `sha2::Sha256`
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut o_key_pad = [0x5cu8; 64];
    let mut i_key_pad = [0x36u8; 64];
    for i in 0..64 {
        o_key_pad[i] ^= k_block[i];
        i_key_pad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(i_key_pad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key_pad);
    outer.update(inner_hash);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// Standard RFC 2898 PBKDF2-HMAC-SHA256 deriving a 32-byte AEAD key
pub fn pbkdf2_hmac_sha256_32(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut block_input = Vec::with_capacity(salt.len() + 4);
    block_input.extend_from_slice(salt);
    block_input.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &block_input);
    let mut acc = u;
    for _ in 1..iterations.max(1) {
        u = hmac_sha256(password, &u);
        for (a, b) in acc.iter_mut().zip(u.iter()) {
            *a ^= *b;
        }
    }
    acc
}

fn normalize_route_url_key(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_ascii_lowercase()
}

pub(crate) fn is_same_logical_server(a: &EmbyServerProfile, b: &EmbyServerProfile) -> bool {
    if a.id == b.id {
        return true;
    }
    if !a.server_type.eq_ignore_ascii_case(&b.server_type) {
        return false;
    }
    if a.user_id.trim().is_empty() || a.user_id != b.user_id {
        return false;
    }
    a.routes.iter().any(|ra| {
        let ka = normalize_route_url_key(&ra.url);
        !ka.is_empty() && b.routes.iter().any(|rb| normalize_route_url_key(&rb.url) == ka)
    })
}

pub(crate) fn merge_server_routes(
    local_routes: &[crate::storage::ServerRoute],
    remote_routes: &[crate::storage::ServerRoute],
) -> Vec<crate::storage::ServerRoute> {
    let mut merged = local_routes.to_vec();
    for rr in remote_routes {
        let rk = normalize_route_url_key(&rr.url);
        if rk.is_empty() {
            continue;
        }
        if !merged
            .iter()
            .any(|lr| normalize_route_url_key(&lr.url) == rk)
        {
            merged.push(rr.clone());
        }
    }
    merged
}

fn merge_portable_player_settings(
    local: &PlayerSettings,
    remote: PlayerSettings,
) -> PlayerSettings {
    let mut merged = remote;
    // Machine-local / OS-specific fields must NEVER be overwritten by another device's snapshot
    merged.cloud_sync = local.cloud_sync.clone();
    merged.hwdec_mode = local.hwdec_mode.clone();
    merged.macos_render_backend = local.macos_render_backend.clone();
    merged.apple_player_engine = local.apple_player_engine.clone();
    merged.auto_frame_rate_match = local.auto_frame_rate_match;
    merged.proxy_mode = local.proxy_mode.clone();
    merged.custom_proxy_url = local.custom_proxy_url.clone();
    merged.close_behavior = local.close_behavior.clone();
    merged.custom_shader_paths = local.custom_shader_paths.clone();
    if merged.shader_preset.eq_ignore_ascii_case("custom") && merged.custom_shader_paths.is_empty()
    {
        merged.shader_preset = "off".to_string();
    }

    // Preserve non-empty local API keys if remote snapshot did not include them
    if merged
        .tmdb_api_key
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.tmdb_api_key = local.tmdb_api_key.clone();
    }
    if merged
        .assrt_api_token
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.assrt_api_token = local.assrt_api_token.clone();
    }
    if merged
        .opensubtitles_api_key
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.opensubtitles_api_key = local.opensubtitles_api_key.clone();
    }
    if merged
        .danmaku_app_secret
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.danmaku_app_secret = local.danmaku_app_secret.clone();
    }
    if merged
        .scrobble
        .trakt_client_id
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.scrobble.trakt_client_id = local.scrobble.trakt_client_id.clone();
    }
    if merged
        .scrobble
        .trakt_access_token
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.scrobble.trakt_access_token = local.scrobble.trakt_access_token.clone();
    }
    if merged
        .scrobble
        .bangumi_access_token
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        merged.scrobble.bangumi_access_token = local.scrobble.bangumi_access_token.clone();
    }

    for (k, v) in &local.keybindings {
        merged
            .keybindings
            .entry(k.clone())
            .or_insert_with(|| v.clone());
    }

    // Preserve local device's PIN and per-device `enabled` toggle unless this device has no local filter rules
    // and the remote snapshot explicitly requested `default_enabled_on_sync = true` (e.g. setting up parents' TV).
    let local_had_no_rules = !local.content_filter.enabled
        && local.content_filter.hidden_library_ids.is_empty()
        && local.content_filter.hidden_iptv_groups.is_empty()
        && local.content_filter.hidden_source_ids.is_empty()
        && local.content_filter.blocked_categories.is_empty()
        && !local.content_filter.has_pin();
    merged.content_filter.pin_code = local.content_filter.pin_code.clone();
    if local_had_no_rules && merged.content_filter.default_enabled_on_sync {
        merged.content_filter.enabled = true;
    } else {
        merged.content_filter.enabled = local.content_filter.enabled;
    }

    merged
}

fn build_envelope_aad(format: &str, kdf: &str, iterations: u32) -> Vec<u8> {
    format!("{format}|{kdf}|{iterations}").into_bytes()
}

fn random_bytes_16() -> [u8; 16] {
    let key = ChaCha20Poly1305::generate_key(&mut OsRng);
    let mut out = [0u8; 16];
    out.copy_from_slice(&key[..16]);
    out
}

fn random_nonce_12() -> [u8; 12] {
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
    let mut out = [0u8; 12];
    out.copy_from_slice(&nonce);
    out
}

pub fn seal_sync_snapshot(
    snapshot: &SyncSnapshotPayload,
    passphrase: &str,
) -> Result<EncryptedSyncEnvelope, String> {
    let plaintext =
        serde_json::to_vec(snapshot).map_err(|e| format!("序列化快照失败: {e}"))?;
    let salt = random_bytes_16();
    let nonce_bytes = random_nonce_12();
    let kdf = "pbkdf2-hmac-sha256";
    let key = pbkdf2_hmac_sha256_32(passphrase.as_bytes(), &salt, PBKDF2_ITERATIONS);
    let aad = build_envelope_aad(SYNC_ENVELOPE_FORMAT, kdf, PBKDF2_ITERATIONS);

    let cipher = ChaCha20Poly1305::new((&key).into());
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| "ChaCha20-Poly1305 加密失败".to_string())?;

    Ok(EncryptedSyncEnvelope {
        format: SYNC_ENVELOPE_FORMAT.to_string(),
        kdf: kdf.to_string(),
        iterations: PBKDF2_ITERATIONS,
        salt_b64: BASE64.encode(salt),
        nonce_b64: BASE64.encode(nonce_bytes),
        ciphertext_b64: BASE64.encode(ciphertext),
        updated_at_ms: snapshot.updated_at_ms,
        device_id: snapshot.source_device_id.clone(),
    })
}

pub fn open_sync_snapshot(
    envelope: &EncryptedSyncEnvelope,
    passphrase: &str,
) -> Result<SyncSnapshotPayload, String> {
    if envelope.format != SYNC_ENVELOPE_FORMAT {
        return Err(format!("不支持的同步包版本: {}", envelope.format));
    }
    if envelope.kdf != "pbkdf2-hmac-sha256" {
        return Err(format!("不支持的密钥派生算法: {}", envelope.kdf));
    }
    if !(10_000..=2_000_000).contains(&envelope.iterations) {
        return Err("同步包迭代参数超出安全范围".to_string());
    }
    let salt = BASE64
        .decode(&envelope.salt_b64)
        .map_err(|_| "同步包 salt 解码失败".to_string())?;
    if salt.len() < 16 {
        return Err("同步包 salt 长度不足".to_string());
    }
    let nonce_bytes = BASE64
        .decode(&envelope.nonce_b64)
        .map_err(|_| "同步包 nonce 解码失败".to_string())?;
    if nonce_bytes.len() != 12 {
        return Err("同步包 nonce 长度异常".to_string());
    }
    let ciphertext = BASE64
        .decode(&envelope.ciphertext_b64)
        .map_err(|_| "同步包密文解码失败".to_string())?;

    let key = pbkdf2_hmac_sha256_32(passphrase.as_bytes(), &salt, envelope.iterations);
    let cipher = ChaCha20Poly1305::new((&key).into());
    let bound_aad = build_envelope_aad(&envelope.format, &envelope.kdf, envelope.iterations);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plaintext = match cipher.decrypt(
        nonce,
        Payload {
            msg: &ciphertext,
            aad: &bound_aad,
        },
    ) {
        Ok(pt) => pt,
        // Backward compatibility for envelopes sealed with legacy static AAD
        Err(_) => cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &ciphertext,
                    aad: SYNC_AEAD_AAD,
                },
            )
            .map_err(|_| "解密失败：同步口令错误或云端数据已被篡改".to_string())?,
    };

    serde_json::from_slice::<SyncSnapshotPayload>(&plaintext)
        .map_err(|e| format!("解析同步内容失败: {e}"))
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
    fn test_pbkdf2_hmac_sha256_rfc6070_vector() {
        // RFC 6070 / OpenSSL standard test vector: password="password", salt="salt", c=1
        let dk = pbkdf2_hmac_sha256_32(b"password", b"salt", 1);
        assert_eq!(
            hex::encode(dk),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        // c=2
        let dk2 = pbkdf2_hmac_sha256_32(b"password", b"salt", 2);
        assert_eq!(
            hex::encode(dk2),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
    }

    #[test]
    fn test_e2e_sync_seal_open_wrong_passphrase_and_tamper_detection() {
        let snap = SyncSnapshotPayload {
            schema_version: 1,
            updated_at_ms: 1_735_689_600_000,
            source_device_id: "dev-mac".to_string(),
            settings: PlayerSettings {
                buffer_size_mb: 512,
                ..Default::default()
            },
            ..Default::default()
        };

        let env = seal_sync_snapshot(&snap, "my-strong-sync-pass").expect("seal ok");
        assert_eq!(env.format, SYNC_ENVELOPE_FORMAT);

        let opened = open_sync_snapshot(&env, "my-strong-sync-pass").expect("open ok");
        assert_eq!(opened.source_device_id, "dev-mac");
        assert_eq!(opened.settings.buffer_size_mb, 512);

        // Wrong passphrase must fail AEAD authentication
        assert!(open_sync_snapshot(&env, "wrong-pass").is_err());

        // Bit-flipped ciphertext must fail Poly1305 tag verification
        let mut tampered = env.clone();
        let mut raw = BASE64.decode(&tampered.ciphertext_b64).unwrap();
        raw[0] ^= 0xFF;
        tampered.ciphertext_b64 = BASE64.encode(raw);
        assert!(open_sync_snapshot(&tampered, "my-strong-sync-pass").is_err());

        // Tampering with envelope KDF iterations must fail AAD / key verification
        let mut downgraded = env.clone();
        downgraded.iterations = 20_000;
        assert!(open_sync_snapshot(&downgraded, "my-strong-sync-pass").is_err());
    }

    #[test]
    fn test_merge_portable_settings_preserves_machine_local_fields_and_dedups_servers() {
        let local = PlayerSettings {
            hwdec_mode: "videotoolbox".to_string(),
            macos_render_backend: "metal_gpu_next".to_string(),
            proxy_mode: "direct".to_string(),
            custom_shader_paths: vec!["/Users/mac/shaders/cas.glsl".to_string()],
            tmdb_api_key: Some("local-tmdb-key".to_string()),
            ..Default::default()
        };

        let remote = PlayerSettings {
            hwdec_mode: "d3d11va".to_string(),
            macos_render_backend: "opengl_edr".to_string(),
            proxy_mode: "custom".to_string(),
            custom_shader_paths: vec![r"C:\Shaders\win.glsl".to_string()],
            buffer_size_mb: 512,
            tmdb_api_key: None,
            ..Default::default()
        };

        let merged = merge_portable_player_settings(&local, remote);
        assert_eq!(merged.hwdec_mode, "videotoolbox");
        assert_eq!(merged.macos_render_backend, "metal_gpu_next");
        assert_eq!(merged.proxy_mode, "direct");
        assert_eq!(
            merged.custom_shader_paths,
            vec!["/Users/mac/shaders/cas.glsl".to_string()]
        );
        assert_eq!(merged.tmdb_api_key.as_deref(), Some("local-tmdb-key"));
        assert_eq!(merged.buffer_size_mb, 512);

        let srv_win = EmbyServerProfile {
            id: "uuid-win".to_string(),
            name: "Home Emby".to_string(),
            server_system_name: None,
            server_type: "emby".to_string(),
            routes: vec![crate::storage::ServerRoute {
                id: "r1".to_string(),
                label: "Main".to_string(),
                url: "https://emby.example.com/".to_string(),
                last_ping_ms: None,
            }],
            active_route_id: "r1".to_string(),
            username: "alice".to_string(),
            user_id: "u-123".to_string(),
            encrypted_token: "enc1".to_string(),
            identity: crate::storage::ClientIdentityConfig::default(),
            vault_override: None,
        };
        let mut srv_mac = srv_win.clone();
        srv_mac.id = "uuid-mac".to_string();
        srv_mac.routes[0].url = "https://EMBY.example.com".to_string();
        assert!(is_same_logical_server(&srv_mac, &srv_win));

        // Verify v2 snapshot carrying IPTV subscriptions + WebDAV external sources seals & opens intact
        let snap_v2 = SyncSnapshotPayload {
            schema_version: 2,
            updated_at_ms: 1_735_700_000_000,
            source_device_id: "dev-win".to_string(),
            iptv_subscriptions: vec![LiveSubscription {
                id: "iptv-1".to_string(),
                name: "Global Live".to_string(),
                kind: "url".to_string(),
                source_url_or_path: "https://iptv.example.com/live.m3u".to_string(),
                epg_url: Some("https://iptv.example.com/epg.xml".to_string()),
                channel_count: 120,
                updated_at_ms: 100,
            }],
            iptv_favorite_ids: vec!["ch-1".to_string()],
            external_sources: vec![SyncableExternalSource {
                id: "dav-1".to_string(),
                name: "Home Alist WebDAV".to_string(),
                kind: "webdav".to_string(),
                endpoint: "https://alist.example.com/dav/Movies".to_string(),
                username: Some("admin".to_string()),
                password: Some("dav-secret-pw".to_string()),
            }],
            ..Default::default()
        };
        let env_v2 = seal_sync_snapshot(&snap_v2, "cross-device-pass").unwrap();
        let dec_v2 = open_sync_snapshot(&env_v2, "cross-device-pass").unwrap();
        assert_eq!(dec_v2.iptv_subscriptions.len(), 1);
        assert_eq!(dec_v2.iptv_favorite_ids, vec!["ch-1".to_string()]);
        assert_eq!(dec_v2.external_sources.len(), 1);
        assert_eq!(
            dec_v2.external_sources[0].password.as_deref(),
            Some("dav-secret-pw")
        );
    }

    #[test]
    fn test_merge_local_history_keeps_newest_timestamp() {
        let mut local = vec![LocalPlaybackRecord {
            file_path: "/Movies/Dune.mkv".to_string(),
            file_name: "Dune.mkv".to_string(),
            file_size: 100,
            position_sec: 120.0,
            duration_sec: 9000.0,
            last_played_ms: 1000,
        }];
        let remote = vec![
            LocalPlaybackRecord {
                file_path: "/Movies/Dune.mkv".to_string(),
                file_name: "Dune.mkv".to_string(),
                file_size: 100,
                position_sec: 640.0,
                duration_sec: 9000.0,
                last_played_ms: 2000,
            },
            LocalPlaybackRecord {
                file_path: "/Movies/Arrival.mkv".to_string(),
                file_name: "Arrival.mkv".to_string(),
                file_size: 200,
                position_sec: 50.0,
                duration_sec: 7000.0,
                last_played_ms: 1500,
            },
        ];
        merge_local_history(&mut local, remote);
        assert_eq!(local.len(), 2);
        assert_eq!(local[0].file_name, "Dune.mkv");
        assert!((local[0].position_sec - 640.0).abs() < 0.01);
        assert_eq!(local[1].file_name, "Arrival.mkv");
    }

    #[test]
    fn test_default_enabled_on_sync_auto_activates_on_fresh_device_only() {
        // Adult's primary device pushes filter rules with `enabled = false` on their own device,
        // while enabling `default_enabled_on_sync = true` for family/parents' devices.
        let remote_from_primary = PlayerSettings {
            content_filter: crate::content_filter::ContentFilterConfig {
                enabled: false,
                default_enabled_on_sync: true,
                hidden_library_ids: vec!["lib_nsfw".to_string()],
                blocked_categories: vec!["恐怖".to_string()],
                ..Default::default()
            },
            ..Default::default()
        };

        // 1. Parents' brand-new TV / iPad (no local filter rules yet) pulls snapshot -> MUST auto-enable!
        let fresh_local = PlayerSettings::default();
        let merged_on_parents_tv =
            merge_portable_player_settings(&fresh_local, remote_from_primary.clone());
        assert!(
            merged_on_parents_tv.content_filter.enabled,
            "Fresh device must auto-enable content filter when default_enabled_on_sync is true"
        );
        assert_eq!(
            merged_on_parents_tv.content_filter.hidden_library_ids,
            vec!["lib_nsfw".to_string()]
        );

        // 2. Adult's own laptop (already configured with rules and `enabled = false`) pulls later -> MUST stay disabled!
        let adult_laptop = PlayerSettings {
            content_filter: crate::content_filter::ContentFilterConfig {
                enabled: false,
                hidden_library_ids: vec!["lib_nsfw".to_string()],
                pin_code: Some("2580".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged_on_adult =
            merge_portable_player_settings(&adult_laptop, remote_from_primary);
        assert!(
            !merged_on_adult.content_filter.enabled,
            "Existing configured device must keep its own per-device enabled=false toggle"
        );
        assert_eq!(
            merged_on_adult.content_filter.pin_code.as_deref(),
            Some("2580")
        );
    }
}
