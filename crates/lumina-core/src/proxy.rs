use crate::traits::{spawn_core, CoreSpawner};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures_util::StreamExt;
use parking_lot::RwLock;
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE,
    LOCATION, RANGE, USER_AGENT,
};
use reqwest::{Client, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use uuid::Uuid;

const MAX_STREAM_SESSIONS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigState {
    /// "system" | "custom" | "direct"
    pub mode: String,
    pub custom_url: String,
}

impl Default for ProxyConfigState {
    fn default() -> Self {
        Self {
            mode: "system".to_string(),
            custom_url: "http://127.0.0.1:7897".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyStatusInfo {
    pub mode: String,
    pub effective_proxy_url: Option<String>,
    pub system_proxy_detected: Option<String>,
    pub summary_label: String,
}

#[derive(Debug, Clone, Default)]
struct SystemProxySnapshot {
    enabled: bool,
    proxy_url: Option<String>,
    overrides: Vec<String>,
}

#[derive(Debug, Clone)]
struct Socks5Upstream {
    server_host_port: String,
    auth: Option<(String, String)>,
    display_url: String,
}

#[derive(Debug, Clone)]
pub struct SmbStreamTarget {
    pub host_port: String,
    pub share: String,
    pub path: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
struct StreamSession {
    original_url: String,
    user_agent: String,
    auth_header: Option<String>,
    extra_headers: Vec<(String, String)>,
    smb_target: Option<SmbStreamTarget>,
    cached_final_url: Option<(String, Instant)>,
}

#[derive(Default)]
struct LruSessionTable {
    map: HashMap<String, StreamSession>,
    order: VecDeque<String>,
}

impl LruSessionTable {
    fn insert(&mut self, token: String, session: StreamSession, max_cap: usize) {
        if self.map.contains_key(&token) {
            self.order.retain(|k| k != &token);
        } else {
            while self.map.len() >= max_cap {
                if let Some(oldest) = self.order.pop_front() {
                    self.map.remove(&oldest);
                } else {
                    break;
                }
            }
        }
        self.order.push_back(token.clone());
        self.map.insert(token, session);
    }

    fn get_and_touch(&mut self, token: &str) -> Option<StreamSession> {
        let found = self.map.get(token).cloned()?;
        if self.order.back().map(|s| s.as_str()) != Some(token) {
            self.order.retain(|k| k != token);
            self.order.push_back(token.to_string());
        }
        Some(found)
    }

    fn update_cached_redirect(&mut self, token: &str, url: Option<(String, Instant)>) {
        if let Some(sess) = self.map.get_mut(token) {
            sess.cached_final_url = url;
        }
    }
}

pub struct ProxyManager {
    config: Arc<RwLock<ProxyConfigState>>,
    sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>>,
    sys_refreshing: Arc<AtomicBool>,
    socks_target: Arc<RwLock<Option<Socks5Upstream>>>,
    socks_bridge_url: String,
    api_client: Client,
    raw_stream_client: Client,
    sessions: Arc<RwLock<LruSessionTable>>,
    local_port: u16,
    is_shutdown: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
}

impl Drop for ProxyManager {
    fn drop(&mut self) {
        self.is_shutdown.store(true, Ordering::SeqCst);
        self.shutdown.notify_waiters();
    }
}

impl ProxyManager {
    pub fn new(
        initial_mode: String,
        initial_custom_url: String,
        spawner: Arc<dyn CoreSpawner>,
    ) -> Arc<Self> {
        let config = Arc::new(RwLock::new(ProxyConfigState {
            mode: initial_mode,
            custom_url: initial_custom_url,
        }));
        let initial_sys_snap = read_os_system_proxy();
        let sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>> =
            Arc::new(RwLock::new(Some((Instant::now(), initial_sys_snap))));
        let sys_refreshing = Arc::new(AtomicBool::new(false));
        let socks_target: Arc<RwLock<Option<Socks5Upstream>>> = Arc::new(RwLock::new(None));

        // Bind local HTTP-to-SOCKS5 protocol bridge guarded by a per-instance random Proxy-Authorization secret!
        let socks_std_listener = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("Failed to bind 127.0.0.1 SOCKS5 bridge");
        let _ = socks_std_listener.set_nonblocking(true);
        let socks_bridge_port = socks_std_listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(0);
        let bridge_secret = Uuid::new_v4().simple().to_string();
        let expected_proxy_auth = Arc::new(format!(
            "Basic {}",
            BASE64.encode(format!("lumina:{bridge_secret}"))
        ));
        let socks_bridge_url =
            format!("http://lumina:{bridge_secret}@127.0.0.1:{socks_bridge_port}");

        let api_proxy = build_dynamic_reqwest_proxy(
            config.clone(),
            sys_cache.clone(),
            sys_refreshing.clone(),
            socks_target.clone(),
            socks_bridge_url.clone(),
        );
        let api_client = Client::builder()
            .timeout(Duration::from_secs(22))
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(8))
            .proxy(api_proxy)
            .build()
            .expect("Failed to build proxied API reqwest client");

        let stream_proxy = build_dynamic_reqwest_proxy(
            config.clone(),
            sys_cache.clone(),
            sys_refreshing.clone(),
            socks_target.clone(),
            socks_bridge_url.clone(),
        );
        let raw_stream_client = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .no_gzip()
            .proxy(stream_proxy)
            .build()
            .expect("Failed to build proxied stream reqwest client");

        let sessions = Arc::new(RwLock::new(LruSessionTable::default()));

        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("Failed to bind 127.0.0.1 stream relay");
        let _ = std_listener.set_nonblocking(true);
        let local_port = std_listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let is_shutdown = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(Notify::new());

        let mgr = Arc::new(Self {
            config,
            sys_cache,
            sys_refreshing,
            socks_target: socks_target.clone(),
            socks_bridge_url,
            api_client,
            raw_stream_client,
            sessions,
            local_port,
            is_shutdown: is_shutdown.clone(),
            shutdown: shutdown.clone(),
        });

        // Hold Weak<ProxyManager> in the background stream relay so dropping the external Arc<ProxyManager>
        // immediately runs `Drop` and shuts down both loopback listeners cleanly.
        let mgr_weak = Arc::downgrade(&mgr);
        let relay_shutdown = shutdown.clone();
        let relay_flag = is_shutdown.clone();
        spawn_core(&spawner, async move {
            if let Ok(listener) = TcpListener::from_std(std_listener) {
                run_local_stream_relay(listener, mgr_weak, relay_flag, relay_shutdown).await;
            }
        });

        let bridge_shutdown = shutdown;
        let bridge_flag = is_shutdown;
        spawn_core(&spawner, async move {
            if let Ok(listener) = TcpListener::from_std(socks_std_listener) {
                run_http_to_socks5_bridge(
                    listener,
                    socks_target,
                    expected_proxy_auth,
                    bridge_flag,
                    bridge_shutdown,
                )
                .await;
            }
        });

        mgr
    }

    pub fn api_client(&self) -> &Client {
        &self.api_client
    }

    pub fn stream_client(&self) -> &Client {
        &self.raw_stream_client
    }

    pub fn relay_port(&self) -> u16 {
        self.local_port
    }

    pub fn update_config(&self, mode: String, custom_url: String) {
        {
            let mut cfg = self.config.write();
            if cfg.mode == mode && cfg.custom_url == custom_url {
                return;
            }
            cfg.mode = mode;
            cfg.custom_url = custom_url;
        }
        let fresh = read_os_system_proxy();
        *self.sys_cache.write() = Some((Instant::now(), fresh));
    }

    pub fn force_refresh_status(&self) -> ProxyStatusInfo {
        let fresh = read_os_system_proxy();
        *self.sys_cache.write() = Some((Instant::now(), fresh));
        self.current_status()
    }

    pub fn current_status(&self) -> ProxyStatusInfo {
        let cfg = self.config.read().clone();
        let sys = get_cached_system_proxy(&self.sys_cache, &self.sys_refreshing);
        let system_proxy_detected = if sys.enabled {
            sys.proxy_url.clone()
        } else {
            None
        };

        let raw_selected = match cfg.mode.as_str() {
            "direct" => None,
            "custom" => normalize_proxy_endpoint(&cfg.custom_url),
            _ => system_proxy_detected.clone(),
        };

        // Materialize HTTP endpoint (translating socks5:// into our local HTTP-CONNECT -> SOCKS5 bridge!)
        let (effective_http_url, display_raw) = match raw_selected {
            Some(raw) => match parse_socks5_upstream(&raw) {
                Some(socks_up) => {
                    let disp = socks_up.display_url.clone();
                    *self.socks_target.write() = Some(socks_up);
                    (Some(self.socks_bridge_url.clone()), Some(disp))
                }
                None => (Some(raw.clone()), Some(raw)),
            },
            None => (None, None),
        };

        let summary_label = match cfg.mode.as_str() {
            "direct" => "强制直连".to_string(),
            "custom" => match &display_raw {
                Some(u) => format!("自定义代理 · {}", strip_scheme_for_label(u)),
                None => "自定义代理 (未配置)".to_string(),
            },
            _ => match &display_raw {
                Some(u) => format!("系统代理 · {}", strip_scheme_for_label(u)),
                None => "系统代理 (当前未开启 -> 直连)".to_string(),
            },
        };

        ProxyStatusInfo {
            mode: cfg.mode,
            effective_proxy_url: effective_http_url,
            system_proxy_detected,
            summary_label,
        }
    }

    pub fn register_stream(
        &self,
        upstream_url: String,
        user_agent: String,
        container_ext: Option<&str>,
    ) -> String {
        self.register_authenticated_stream(upstream_url, user_agent, None, container_ext)
    }

    pub fn register_authenticated_stream(
        &self,
        upstream_url: String,
        user_agent: String,
        auth_header: Option<String>,
        container_ext: Option<&str>,
    ) -> String {
        self.register_stream_with_headers(
            upstream_url,
            user_agent,
            auth_header,
            Vec::new(),
            container_ext,
        )
    }

    pub fn register_stream_with_headers(
        &self,
        upstream_url: String,
        user_agent: String,
        auth_header: Option<String>,
        extra_headers: Vec<(String, String)>,
        container_ext: Option<&str>,
    ) -> String {
        let token = Uuid::new_v4().simple().to_string();
        let ext = container_ext
            .filter(|e| !e.trim().is_empty())
            .and_then(|e| e.split(',').next())
            .unwrap_or("mkv")
            .trim();

        self.sessions.write().insert(
            token.clone(),
            StreamSession {
                original_url: upstream_url,
                user_agent,
                auth_header,
                extra_headers,
                smb_target: None,
                cached_final_url: None,
            },
            MAX_STREAM_SESSIONS,
        );

        format!(
            "http://127.0.0.1:{}/stream/{}/video.{}",
            self.local_port, token, ext
        )
    }

    pub fn register_smb_stream(
        &self,
        target: SmbStreamTarget,
        container_ext: Option<&str>,
    ) -> String {
        let token = Uuid::new_v4().simple().to_string();
        let ext = container_ext
            .filter(|e| !e.trim().is_empty())
            .and_then(|e| e.split(',').next())
            .unwrap_or("mkv")
            .trim();

        self.sessions.write().insert(
            token.clone(),
            StreamSession {
                original_url: format!("smb://{}/{}/{}", target.host_port, target.share, target.path),
                user_agent: "LuminaSMB/0.5.0".to_string(),
                auth_header: None,
                extra_headers: Vec::new(),
                smb_target: Some(target),
                cached_final_url: None,
            },
            MAX_STREAM_SESSIONS,
        );

        format!(
            "http://127.0.0.1:{}/stream/{}/video.{}",
            self.local_port, token, ext
        )
    }

    pub async fn open_binary_download_stream(
        &self,
        start_url: &str,
        user_agent: &str,
        auth_header: Option<&str>,
        start_byte: u64,
    ) -> Result<reqwest::Response, String> {
        let range_val = if start_byte > 0 {
            Some(format!("bytes={start_byte}-"))
        } else {
            None
        };
        fetch_with_manual_redirects(
            self,
            None,
            start_url,
            user_agent,
            auth_header,
            &[],
            range_val.as_deref(),
            "GET",
        )
        .await
    }
}

fn strip_scheme_for_label(url: &str) -> &str {
    url.trim_start_matches("http://")
        .trim_start_matches("https://")
}

fn parse_socks5_upstream(raw: &str) -> Option<Socks5Upstream> {
    let lower = raw.trim().to_ascii_lowercase();
    if !lower.starts_with("socks5://")
        && !lower.starts_with("socks5h://")
        && !lower.starts_with("socks://")
    {
        return None;
    }
    let parsed = Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?;
    let port = parsed.port().unwrap_or(1080);
    let server_host_port = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let auth = if !parsed.username().is_empty() {
        Some((
            parsed.username().to_string(),
            parsed.password().unwrap_or("").to_string(),
        ))
    } else {
        None
    };
    Some(Socks5Upstream {
        display_url: format!("socks5://{server_host_port}"),
        server_host_port,
        auth,
    })
}

fn build_dynamic_reqwest_proxy(
    config: Arc<RwLock<ProxyConfigState>>,
    sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>>,
    sys_refreshing: Arc<AtomicBool>,
    socks_target: Arc<RwLock<Option<Socks5Upstream>>>,
    socks_bridge_url: String,
) -> Proxy {
    Proxy::custom(move |target_url: &Url| -> Option<String> {
        let host = target_url.host_str()?;
        let bare_host = host.trim_matches(['[', ']']);
        if bare_host.eq_ignore_ascii_case("localhost")
            || bare_host == "127.0.0.1"
            || bare_host == "::1"
        {
            return None;
        }

        let cfg = config.read().clone();
        let selected = match cfg.mode.as_str() {
            "direct" => None,
            "custom" => normalize_proxy_endpoint(&cfg.custom_url),
            _ => {
                let snap = get_cached_system_proxy(&sys_cache, &sys_refreshing);
                if !snap.enabled {
                    return None;
                }
                let proxy_url = snap.proxy_url?;
                if should_bypass_host(bare_host, &snap.overrides) {
                    None
                } else {
                    Some(proxy_url)
                }
            }
        }?;

        if let Some(socks_up) = parse_socks5_upstream(&selected) {
            *socks_target.write() = Some(socks_up);
            Some(socks_bridge_url.clone())
        } else {
            Some(selected)
        }
    })
}

/// Non-blocking stale-while-revalidate system proxy cache:
/// Never blocks Tokio async worker threads on subprocess/registry calls during media streaming;
/// spawns at most one singleflight background refresh thread when the 20s TTL expires.
fn get_cached_system_proxy(
    cache: &Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>>,
    refreshing: &Arc<AtomicBool>,
) -> SystemProxySnapshot {
    let cached_opt = cache.read().clone();
    if let Some((ts, snap)) = cached_opt {
        if ts.elapsed() >= Duration::from_secs(20)
            && refreshing
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            let cache_cl = cache.clone();
            let ref_cl = refreshing.clone();
            std::thread::spawn(move || {
                let fresh = read_os_system_proxy();
                *cache_cl.write() = Some((Instant::now(), fresh));
                ref_cl.store(false, Ordering::SeqCst);
            });
        }
        return snap;
    }

    let fresh = read_os_system_proxy();
    *cache.write() = Some((Instant::now(), fresh.clone()));
    fresh
}

#[cfg(windows)]
fn read_os_system_proxy() -> SystemProxySnapshot {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(settings) =
        hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    {
        let enable: u32 = settings.get_value("ProxyEnable").unwrap_or(0);
        let server_raw: String = settings.get_value("ProxyServer").unwrap_or_default();
        let override_raw: String = settings.get_value("ProxyOverride").unwrap_or_default();

        if enable != 0 && !server_raw.trim().is_empty() {
            if let Some(parsed_url) = parse_windows_proxy_server(&server_raw) {
                let overrides = override_raw
                    .split(';')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                return SystemProxySnapshot {
                    enabled: true,
                    proxy_url: Some(parsed_url),
                    overrides,
                };
            }
        }
    }

    read_env_proxy_fallback()
}

#[cfg(target_os = "macos")]
fn read_os_system_proxy() -> SystemProxySnapshot {
    if let Ok(out) = std::process::Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(snap) = parse_macos_scutil_proxy(&text) {
                return snap;
            }
        }
    }
    read_env_proxy_fallback()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_os_system_proxy() -> SystemProxySnapshot {
    read_env_proxy_fallback()
}

fn read_env_proxy_fallback() -> SystemProxySnapshot {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            if let Some(norm) = normalize_proxy_endpoint(&val) {
                return SystemProxySnapshot {
                    enabled: true,
                    proxy_url: Some(norm),
                    overrides: Vec::new(),
                };
            }
        }
    }
    SystemProxySnapshot::default()
}

/// Parses macOS `scutil --proxy` SystemConfiguration dictionary output (ClashX, Surge,
/// Quantumult X, Sing-box, V2RayU, and macOS System Settings Wi-Fi/Ethernet proxies).
#[cfg(any(target_os = "macos", test))]
fn parse_macos_scutil_proxy(output: &str) -> Option<SystemProxySnapshot> {
    let mut kv: HashMap<String, String> = HashMap::new();
    let mut overrides: Vec<String> = Vec::new();
    let mut in_exceptions = false;

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if in_exceptions {
            if line.starts_with('}') {
                in_exceptions = false;
                continue;
            }
            if let Some((_, val)) = line.split_once(':') {
                let pat = val.trim().to_ascii_lowercase();
                if !pat.is_empty() {
                    overrides.push(pat);
                }
            }
            continue;
        }

        if line.starts_with("ExceptionsList") && line.contains('{') {
            in_exceptions = true;
            continue;
        }

        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.contains('{') {
                kv.insert(key.to_string(), val.to_string());
            }
        }
    }

    let is_on = |flag_key: &str| kv.get(flag_key).is_some_and(|v| v == "1");
    let host_port = |host_key: &str, port_key: &str, scheme: &str| -> Option<String> {
        let host = kv.get(host_key)?.trim();
        if host.is_empty() {
            return None;
        }
        let formatted_host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        match kv.get(port_key).and_then(|p| p.parse::<u16>().ok()) {
            Some(port) if port > 0 => Some(format!("{scheme}://{formatted_host}:{port}")),
            _ => normalize_proxy_endpoint(&formatted_host),
        }
    };

    let selected = if is_on("HTTPSEnable") {
        host_port("HTTPSProxy", "HTTPSPort", "http")
    } else {
        None
    }
    .or_else(|| {
        if is_on("HTTPEnable") {
            host_port("HTTPProxy", "HTTPPort", "http")
        } else {
            None
        }
    })
    .or_else(|| {
        if is_on("SOCKSEnable") {
            host_port("SOCKSProxy", "SOCKSPort", "socks5")
        } else {
            None
        }
    })?;

    Some(SystemProxySnapshot {
        enabled: true,
        proxy_url: Some(selected),
        overrides,
    })
}

#[cfg(windows)]
fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.contains('=') {
        let mut https_pick = None;
        let mut http_pick = None;
        let mut socks_pick = None;
        let mut any_pick = None;

        for part in trimmed.split(';') {
            if let Some((proto, addr)) = part.split_once('=') {
                let p = proto.trim().to_lowercase();
                let a = addr.trim();
                if a.is_empty() {
                    continue;
                }
                match p.as_str() {
                    "https" => https_pick = normalize_proxy_endpoint(a),
                    "http" => http_pick = normalize_proxy_endpoint(a),
                    "socks" | "socks5" => {
                        let clean = a
                            .trim_start_matches("socks5://")
                            .trim_start_matches("socks://");
                        socks_pick = Some(format!("socks5://{clean}"));
                    }
                    _ => {
                        if any_pick.is_none() {
                            any_pick = normalize_proxy_endpoint(a);
                        }
                    }
                }
            }
        }
        return https_pick.or(http_pick).or(socks_pick).or(any_pick);
    }

    normalize_proxy_endpoint(trimmed)
}

fn normalize_proxy_endpoint(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://")
        || lower.starts_with("socks5h://")
        || lower.starts_with("socks://")
    {
        Some(t.to_string())
    } else {
        Some(format!("http://{t}"))
    }
}

pub(crate) fn should_bypass_host(host: &str, overrides: &[String]) -> bool {
    let bare = host.trim_matches(['[', ']']);
    let lower = bare.to_lowercase();
    let parsed_ip = bare.parse::<IpAddr>().ok();

    for pat in overrides {
        if pat == "<local>" {
            if !lower.contains('.') {
                return true;
            }
            continue;
        }
        if pat.contains('/') {
            if let Some(ip) = parsed_ip {
                if matches_ip_cidr(ip, pat) {
                    return true;
                }
            }
            continue;
        }
        if let Some(prefix) = pat.strip_suffix('*') {
            if lower.starts_with(prefix) {
                return true;
            }
        } else if let Some(suffix) = pat.strip_prefix('*') {
            if lower.ends_with(suffix) {
                return true;
            }
        } else if lower == pat.trim_matches(['[', ']']) {
            return true;
        }
    }
    false
}

fn matches_ip_cidr(host_ip: IpAddr, cidr_pat: &str) -> bool {
    let Some((net_raw, bits_raw)) = cidr_pat.split_once('/') else {
        return false;
    };
    let Ok(prefix_bits) = bits_raw.trim().parse::<u32>() else {
        return false;
    };
    let clean_net = net_raw.trim().trim_matches(['[', ']']);

    let net_ip = match clean_net.parse::<IpAddr>() {
        Ok(ip) => ip,
        Err(_) if !clean_net.contains(':') => {
            // Support macOS SystemConfiguration shorthand CIDRs such as `169.254/16` or `10/8`
            let mut octets = [0u8; 4];
            let mut count = 0usize;
            for part in clean_net.split('.') {
                if count >= 4 {
                    return false;
                }
                let Ok(b) = part.parse::<u8>() else {
                    return false;
                };
                octets[count] = b;
                count += 1;
            }
            if count == 0 {
                return false;
            }
            IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]))
        }
        Err(_) => return false,
    };

    match (host_ip, net_ip) {
        (IpAddr::V4(h), IpAddr::V4(n)) if prefix_bits <= 32 => {
            let mask = if prefix_bits == 0 {
                0u32
            } else {
                !0u32 << (32 - prefix_bits)
            };
            (u32::from(h) & mask) == (u32::from(n) & mask)
        }
        (IpAddr::V6(h), IpAddr::V6(n)) if prefix_bits <= 128 => {
            let mask = if prefix_bits == 0 {
                0u128
            } else {
                !0u128 << (128 - prefix_bits)
            };
            (u128::from(h) & mask) == (u128::from(n) & mask)
        }
        _ => false,
    }
}

// ============================================================================
// RFC 1928 / RFC 1929 Local HTTP-CONNECT & Forward -> Pure SOCKS5 Bridge
// ============================================================================

async fn run_http_to_socks5_bridge(
    listener: TcpListener,
    socks_target: Arc<RwLock<Option<Socks5Upstream>>>,
    expected_proxy_auth: Arc<String>,
    is_shutdown: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
) {
    loop {
        if is_shutdown.load(Ordering::Relaxed) {
            break;
        }
        let accept_res = tokio::select! {
            _ = shutdown.notified() => break,
            res = listener.accept() => res,
        };
        let Ok((mut client_sock, _)) = accept_res else {
            if is_shutdown.load(Ordering::Relaxed) {
                break;
            }
            continue;
        };
        let _ = client_sock.set_nodelay(true);
        let upstream_opt = socks_target.read().clone();
        let auth_cl = expected_proxy_auth.clone();
        tokio::spawn(async move {
            let _ = handle_socks5_bridge_client(&mut client_sock, upstream_opt.as_ref(), &auth_cl)
                .await;
        });
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn handle_socks5_bridge_client(
    client_sock: &mut TcpStream,
    upstream: Option<&Socks5Upstream>,
    expected_proxy_auth: &str,
) -> Result<(), String> {
    let mut buf = vec![0u8; 8192];
    let mut filled = 0usize;
    let header_end = match tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if filled >= buf.len() {
                return Err("Proxy header too large".to_string());
            }
            let n = client_sock
                .read(&mut buf[filled..])
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(0usize);
            }
            filled += n;
            if let Some(idx) = buf[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
                return Ok(idx + 4);
            }
        }
    })
    .await
    {
        Ok(Ok(0)) => return Ok(()),
        Ok(Ok(end)) => end,
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            let _ = client_sock
                .write_all(b"HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    };

    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.lines();
    let first_line = lines.next().unwrap_or("");
    let header_lines: Vec<&str> = lines.collect();

    let is_authorized = header_lines.iter().any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("proxy-authorization")
                && constant_time_eq(v.trim(), expected_proxy_auth)
        })
    });
    if !is_authorized {
        let _ = client_sock
            .write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Lumina\"\r\nConnection: close\r\n\r\n",
            )
            .await;
        return Ok(());
    }

    let Some(upstream) = upstream else {
        let _ = client_sock
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("HTTP/1.1");

    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_connect_authority(target)?;
        let mut socks_stream = dial_socks5_tunnel(upstream, &host, port).await?;
        client_sock
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .map_err(|e| e.to_string())?;
        if filled > header_end {
            socks_stream
                .write_all(&buf[header_end..filled])
                .await
                .map_err(|e| e.to_string())?;
        }
        let _ = tokio::io::copy_bidirectional(client_sock, &mut socks_stream).await;
    } else if let Ok(parsed_url) = Url::parse(target) {
        let host = parsed_url
            .host_str()
            .ok_or_else(|| "Missing host in HTTP proxy request".to_string())?;
        let port = parsed_url.port_or_known_default().unwrap_or(80);
        let mut socks_stream = dial_socks5_tunnel(upstream, host, port).await?;

        let path_and_q = match parsed_url.query() {
            Some(q) => format!("{}?{}", parsed_url.path(), q),
            None => parsed_url.path().to_string(),
        };
        let mut rewritten = format!("{method} {path_and_q} {version}\r\n");
        for line in header_lines {
            if line.is_empty() {
                continue;
            }
            let lower_line = line.to_ascii_lowercase();
            if lower_line.starts_with("proxy-connection:")
                || lower_line.starts_with("proxy-authorization:")
                || lower_line.starts_with("connection:")
            {
                continue;
            }
            rewritten.push_str(line);
            rewritten.push_str("\r\n");
        }
        // Force single-request HTTP/1.1 framing per SOCKS5 tunnel so Keep-Alive pooling never
        // sends a subsequent plain-HTTP request (potentially for another host) down this socket.
        rewritten.push_str("Connection: close\r\n\r\n");

        socks_stream
            .write_all(rewritten.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        if filled > header_end {
            socks_stream
                .write_all(&buf[header_end..filled])
                .await
                .map_err(|e| e.to_string())?;
        }
        let _ = tokio::io::copy_bidirectional(client_sock, &mut socks_stream).await;
    }

    Ok(())
}

fn split_connect_authority(authority: &str) -> Result<(String, u16), String> {
    if let Ok(sa) = authority.parse::<SocketAddr>() {
        return Ok((sa.ip().to_string(), sa.port()));
    }
    if let Some(rest) = authority.strip_prefix('[') {
        if let Some((ipv6, port_part)) = rest.split_once("]:") {
            let p = port_part.parse::<u16>().map_err(|e| e.to_string())?;
            return Ok((ipv6.to_string(), p));
        }
    }
    let (h, p_str) = authority
        .rsplit_once(':')
        .ok_or_else(|| "Invalid CONNECT authority".to_string())?;
    let p = p_str.parse::<u16>().map_err(|e| e.to_string())?;
    Ok((h.to_string(), p))
}

async fn dial_socks5_tunnel(
    upstream: &Socks5Upstream,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let mut stream = TcpStream::connect(&upstream.server_host_port)
        .await
        .map_err(|e| format!("连接 SOCKS5 代理 ({}) 失败: {e}", upstream.server_host_port))?;
    let _ = stream.set_nodelay(true);

    // 1. Greeting
    if upstream.auth.is_some() {
        stream
            .write_all(&[0x05, 0x02, 0x00, 0x02])
            .await
            .map_err(|e| e.to_string())?;
    } else {
        stream
            .write_all(&[0x05, 0x01, 0x00])
            .await
            .map_err(|e| e.to_string())?;
    }

    let mut method_choice = [0u8; 2];
    stream
        .read_exact(&mut method_choice)
        .await
        .map_err(|e| e.to_string())?;
    if method_choice[0] != 0x05 {
        return Err("SOCKS5 handshake invalid version".to_string());
    }

    // 2. Optional RFC 1929 Username/Password authentication
    if method_choice[1] == 0x02 {
        let (user, pass) = upstream
            .auth
            .as_ref()
            .ok_or_else(|| "SOCKS5 代理要求用户名密码鉴权".to_string())?;
        let ub = user.as_bytes();
        let pb = pass.as_bytes();
        if ub.len() > 255 || pb.len() > 255 {
            return Err("SOCKS5 credentials exceed 255 bytes".to_string());
        }
        let mut auth_pkt = Vec::with_capacity(3 + ub.len() + pb.len());
        auth_pkt.push(0x01);
        auth_pkt.push(ub.len() as u8);
        auth_pkt.extend_from_slice(ub);
        auth_pkt.push(pb.len() as u8);
        auth_pkt.extend_from_slice(pb);
        stream.write_all(&auth_pkt).await.map_err(|e| e.to_string())?;

        let mut auth_resp = [0u8; 2];
        stream
            .read_exact(&mut auth_resp)
            .await
            .map_err(|e| e.to_string())?;
        if auth_resp[1] != 0x00 {
            return Err("SOCKS5 账号密码鉴权失败".to_string());
        }
    } else if method_choice[1] != 0x00 {
        return Err("SOCKS5 代理不支持当前鉴权方式".to_string());
    }

    // 3. CONNECT command (remote DNS ATYP=0x03 for domains, preventing DNS pollution!)
    let mut req = Vec::with_capacity(7 + target_host.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    match target_host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            req.push(0x01);
            req.extend_from_slice(&v4.octets());
        }
        Ok(IpAddr::V6(v6)) => {
            req.push(0x04);
            req.extend_from_slice(&v6.octets());
        }
        Err(_) => {
            let hb = target_host.as_bytes();
            if hb.len() > 255 {
                return Err("Target hostname too long for SOCKS5".to_string());
            }
            req.push(0x03);
            req.push(hb.len() as u8);
            req.extend_from_slice(hb);
        }
    }
    req.extend_from_slice(&target_port.to_be_bytes());
    stream.write_all(&req).await.map_err(|e| e.to_string())?;

    let mut reply_head = [0u8; 4];
    stream
        .read_exact(&mut reply_head)
        .await
        .map_err(|e| e.to_string())?;
    if reply_head[0] != 0x05 || reply_head[1] != 0x00 {
        return Err(format!("SOCKS5 CONNECT rejected (code {})", reply_head[1]));
    }

    // Drain bound address bytes
    let skip_len = match reply_head[3] {
        0x01 => 4 + 2,
        0x04 => 16 + 2,
        0x03 => {
            let mut dlen = [0u8; 1];
            stream.read_exact(&mut dlen).await.map_err(|e| e.to_string())?;
            (dlen[0] as usize) + 2
        }
        _ => return Err("Unknown SOCKS5 ATYP in reply".to_string()),
    };
    let mut discard = vec![0u8; skip_len];
    stream
        .read_exact(&mut discard)
        .await
        .map_err(|e| e.to_string())?;

    Ok(stream)
}

// ============================================================================
// Local Zero-Copy HTTP Range Stream Relay
// ============================================================================

async fn run_local_stream_relay(
    listener: TcpListener,
    mgr_weak: Weak<ProxyManager>,
    is_shutdown: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
) {
    loop {
        if is_shutdown.load(Ordering::Relaxed) {
            break;
        }
        let accept_res = tokio::select! {
            _ = shutdown.notified() => break,
            res = listener.accept() => res,
        };
        let Ok((mut socket, _)) = accept_res else {
            if is_shutdown.load(Ordering::Relaxed) {
                break;
            }
            continue;
        };
        let Some(mgr_cl) = mgr_weak.upgrade() else {
            break;
        };
        let _ = socket.set_nodelay(true);
        tokio::spawn(async move {
            let _ = handle_stream_socket(&mut socket, &mgr_cl).await;
        });
    }
}

async fn handle_stream_socket(socket: &mut TcpStream, mgr: &ProxyManager) -> Result<(), String> {
    let mut buf = vec![0u8; 8192];
    let mut filled = 0usize;

    let read_ok = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if filled >= buf.len() {
                return Ok::<bool, String>(true);
            }
            let n = socket
                .read(&mut buf[filled..])
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(false);
            }
            filled += n;
            if buf[..filled].windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(true);
            }
        }
    })
    .await;

    match read_ok {
        Ok(Ok(false)) => return Ok(()),
        Ok(Ok(true)) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            let _ = socket
                .write_all(b"HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    }

    let req_text = String::from_utf8_lossy(&buf[..filled]);
    let mut lines = req_text.lines();
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let path = parts.next().unwrap_or("/");

    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    if segs.len() < 2 || segs[0] != "stream" {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    }
    let token = segs[1];

    let mut range_header: Option<String> = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
            }
        }
    }

    // Touch LRU order on every Range hit so actively playing streams are never evicted!
    let Some(session) = mgr.sessions.write().get_and_touch(token) else {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Session Expired\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    if let Some(ref smb) = session.smb_target {
        let ext_hint = segs
            .get(2)
            .and_then(|f| f.rsplit('.').next())
            .unwrap_or("mkv");
        return handle_smb_range_stream(socket, smb, range_header.as_deref(), &method, ext_hint)
            .await;
    }

    let cached_url = session.cached_final_url.as_ref().and_then(|(u, ts)| {
        if ts.elapsed() < Duration::from_secs(720) {
            Some(u.clone())
        } else {
            None
        }
    });

    let mut upstream_resp = fetch_with_manual_redirects(
        mgr,
        Some(token),
        cached_url
            .as_deref()
            .unwrap_or(session.original_url.as_str()),
        &session.user_agent,
        if cached_url.is_some() {
            None
        } else {
            session.auth_header.as_deref()
        },
        &session.extra_headers,
        range_header.as_deref(),
        &method,
    )
    .await;

    if cached_url.is_some() {
        let should_refresh = match &upstream_resp {
            Ok(r) => matches!(r.status().as_u16(), 401 | 403 | 410),
            Err(_) => true,
        };
        if should_refresh {
            mgr.sessions.write().update_cached_redirect(token, None);
            upstream_resp = fetch_with_manual_redirects(
                mgr,
                Some(token),
                &session.original_url,
                &session.user_agent,
                session.auth_header.as_deref(),
                &session.extra_headers,
                range_header.as_deref(),
                &method,
            )
            .await;
        }
    }

    let resp = match upstream_resp {
        Ok(r) => r,
        Err(err) => {
            let body = format!("Upstream proxy stream error: {err}");
            let header = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(header.as_bytes()).await;
            return Err(err);
        }
    };

    let status = resp.status();
    let reason = status.canonical_reason().unwrap_or("OK");
    let mut header_out = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), reason);

    let hdrs = resp.headers();
    if let Some(ct) = hdrs.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        header_out.push_str(&format!("Content-Type: {ct}\r\n"));
    } else {
        header_out.push_str("Content-Type: application/octet-stream\r\n");
    }

    if let Some(cl) = hdrs.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()) {
        header_out.push_str(&format!("Content-Length: {cl}\r\n"));
    }
    if let Some(cr) = hdrs.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
        header_out.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    if let Some(ar) = hdrs.get(ACCEPT_RANGES).and_then(|v| v.to_str().ok()) {
        header_out.push_str(&format!("Accept-Ranges: {ar}\r\n"));
    } else {
        header_out.push_str("Accept-Ranges: bytes\r\n");
    }
    header_out.push_str("Connection: close\r\n\r\n");

    if socket.write_all(header_out.as_bytes()).await.is_err() {
        return Ok(());
    }

    if method == "HEAD" {
        return Ok(());
    }

    let mut byte_stream = resp.bytes_stream();
    while let Some(chunk_res) = byte_stream.next().await {
        match chunk_res {
            Ok(chunk) => {
                if socket.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let _ = socket.flush().await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn fetch_with_manual_redirects(
    mgr: &ProxyManager,
    token: Option<&str>,
    start_url: &str,
    user_agent: &str,
    initial_auth_header: Option<&str>,
    extra_headers: &[(String, String)],
    range: Option<&str>,
    method: &str,
) -> Result<reqwest::Response, String> {
    let origin_url = Url::parse(start_url).map_err(|e| format!("Invalid stream URL: {e}"))?;
    let origin_host = origin_url.host_str().unwrap_or("").to_ascii_lowercase();
    let mut current_url = origin_url;

    for hop in 0..8 {
        let mut headers = HeaderMap::new();
        if let Ok(ua) = HeaderValue::from_str(user_agent) {
            headers.insert(USER_AGENT, ua);
        }
        for (hk, hv) in extra_headers {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(hk.trim().as_bytes()),
                HeaderValue::from_str(hv.trim()),
            ) {
                headers.insert(name, val);
            }
        }
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        if let Some(r) = range {
            if let Ok(rv) = HeaderValue::from_str(r) {
                headers.insert(RANGE, rv);
            }
        }
        if hop == 0 {
            if let Some(auth_val) = initial_auth_header {
                let curr_host = current_url.host_str().unwrap_or("").to_ascii_lowercase();
                if curr_host == origin_host {
                    if let Ok(av) = HeaderValue::from_str(auth_val) {
                        headers.insert(reqwest::header::AUTHORIZATION, av.clone());
                        headers.insert("X-Emby-Authorization", av);
                    }
                }
            }
        }

        let req = if method == "HEAD" {
            mgr.stream_client().head(current_url.clone())
        } else {
            mgr.stream_client().get(current_url.clone())
        };

        let resp = req
            .headers(headers)
            .send()
            .await
            .map_err(|e| format!("请求媒体流失败 ({current_url}): {e}"))?;

        if resp.status().is_redirection() {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                let next_url = current_url
                    .join(loc)
                    .or_else(|_| Url::parse(loc))
                    .map_err(|e| format!("无效的 302 重定向地址: {e}"))?;

                if let Some(tok) = token {
                    let next_host = next_url.host_str().unwrap_or("").to_ascii_lowercase();
                    if initial_auth_header.is_none() || next_host != origin_host {
                        mgr.sessions
                            .write()
                            .update_cached_redirect(tok, Some((next_url.to_string(), Instant::now())));
                    }
                }
                current_url = next_url;
                continue;
            }
        }

        return Ok(resp);
    }

    Err("超过最大 302 重定向次数 (8 次)".to_string())
}

fn mime_for_video_ext(ext: &str) -> &'static str {
    match ext.trim().to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "ts" | "m2ts" => "video/mp2t",
        "avi" => "video/x-msvideo",
        _ => "application/octet-stream",
    }
}

pub fn parse_http_byte_range(range_hdr: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = range_hdr.trim().strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_s, end_s) = first_range.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();

    if start_s.is_empty() {
        let suffix_len = end_s.parse::<u64>().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix_len);
        Some((start, total_len - 1))
    } else {
        let start = start_s.parse::<u64>().ok()?;
        if start >= total_len {
            return None;
        }
        let end = if end_s.is_empty() {
            total_len - 1
        } else {
            end_s.parse::<u64>().ok()?.min(total_len - 1)
        };
        if start <= end {
            Some((start, end))
        } else {
            None
        }
    }
}

async fn handle_smb_range_stream(
    socket: &mut TcpStream,
    smb: &SmbStreamTarget,
    range_header: Option<&str>,
    method: &str,
    ext_hint: &str,
) -> Result<(), String> {
    let mut client = tokio::time::timeout(
        Duration::from_secs(8),
        smb2::connect(&smb.host_port, &smb.username, &smb.password),
    )
    .await
    .map_err(|_| format!("连接 SMB 服务器 ({}) 超时", smb.host_port))?
    .map_err(|e| format!("连接 SMB 服务器失败: {e}"))?;

    let tree = client
        .connect_share(&smb.share)
        .await
        .map_err(|e| format!("挂载 SMB 共享目录 ({}) 失败: {e}", smb.share))?;

    let reader = client
        .open_file_reader(&tree, &smb.path)
        .await
        .map_err(|e| format!("打开 SMB 媒体文件 ({}) 失败: {e}", smb.path))?;

    let total_len = reader.size();
    let content_type = mime_for_video_ext(ext_hint);

    let (status_line, start_pos, end_pos, send_len, content_range_hdr) =
        if let Some(rh) = range_header {
            match parse_http_byte_range(rh, total_len) {
                Some((s, e)) => {
                    let len = e - s + 1;
                    (
                        "HTTP/1.1 206 Partial Content",
                        s,
                        e,
                        len,
                        Some(format!("Content-Range: bytes {s}-{e}/{total_len}\r\n")),
                    )
                }
                None => {
                    let hdr = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = reader.close().await;
                    return Ok(());
                }
            }
        } else {
            let end = total_len.saturating_sub(1);
            ("HTTP/1.1 200 OK", 0, end, total_len, None)
        };

    let mut header_out = format!(
        "{status_line}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {send_len}\r\n"
    );
    if let Some(cr) = content_range_hdr {
        header_out.push_str(&cr);
    }
    header_out.push_str("Connection: close\r\n\r\n");

    if socket.write_all(header_out.as_bytes()).await.is_err() || method == "HEAD" || send_len == 0 {
        let _ = reader.close().await;
        return Ok(());
    }

    const SMB_STREAM_CHUNK: u64 = 512 * 1024;
    let mut cursor = start_pos;
    while cursor <= end_pos {
        let want = (end_pos - cursor + 1).min(SMB_STREAM_CHUNK);
        match reader.read_at(cursor, want).await {
            Ok(bytes) if !bytes.is_empty() => {
                if socket.write_all(&bytes).await.is_err() {
                    break;
                }
                cursor += bytes.len() as u64;
            }
            _ => break,
        }
    }
    let _ = socket.flush().await;
    let _ = reader.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lru_session_table_evicts_only_oldest_never_clears_active() {
        let mut table = LruSessionTable::default();
        for i in 0..4 {
            table.insert(
                format!("tok_{i}"),
                StreamSession {
                    original_url: format!("http://example.com/{i}.mkv"),
                    user_agent: "UA".to_string(),
                    auth_header: None,
                    extra_headers: Vec::new(),
                    smb_target: None,
                    cached_final_url: None,
                },
                4,
            );
        }
        // Touch tok_0 (simulating active movie playback Range requests)
        assert!(table.get_and_touch("tok_0").is_some());

        // Insert tok_4 -> should evict tok_1 (oldest untouched), keeping tok_0, tok_2, tok_3, tok_4!
        table.insert(
            "tok_4".to_string(),
            StreamSession {
                original_url: "http://example.com/4.mkv".to_string(),
                user_agent: "UA".to_string(),
                auth_header: None,
                extra_headers: Vec::new(),
                smb_target: None,
                cached_final_url: None,
            },
            4,
        );

        assert!(table.get_and_touch("tok_0").is_some(), "Active session tok_0 must survive");
        assert!(table.get_and_touch("tok_1").is_none(), "Oldest untouched tok_1 should be evicted");
        assert_eq!(table.map.len(), 4);
        assert_eq!(parse_http_byte_range("bytes=0-1023", 4096), Some((0, 1023)));
        assert_eq!(parse_http_byte_range("bytes=1000-", 4096), Some((1000, 4095)));
        assert_eq!(parse_http_byte_range("bytes=-500", 4096), Some((3596, 4095)));
        assert_eq!(parse_http_byte_range("bytes=5000-6000", 4096), None);
    }

    #[test]
    fn test_socks5_and_bypass_parsing() {
        let s = parse_socks5_upstream("socks5://alice:secret@127.0.0.1:10808").unwrap();
        assert_eq!(s.server_host_port, "127.0.0.1:10808");
        assert_eq!(s.auth, Some(("alice".to_string(), "secret".to_string())));

        let overrides = vec!["192.168.*".to_string(), "*.local".to_string(), "<local>".to_string()];
        assert!(should_bypass_host("192.168.1.50", &overrides));
        assert!(should_bypass_host("nas.local", &overrides));
        assert!(should_bypass_host("intranet", &overrides));
        assert!(!should_bypass_host("emby.example.com", &overrides));
    }

    #[test]
    fn test_macos_scutil_proxy_parser_http_and_socks5() {
        let clashx_out = r#"<dictionary> {
  ExceptionsList : <array> {
    0 : 127.0.0.1
    1 : localhost
    2 : 192.168.0.0/16
    3 : 172.16.0.0/12
    4 : 169.254/16
    5 : *.local
  }
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7890
  HTTPSProxy : 127.0.0.1
  SOCKSEnable : 1
  SOCKSPort : 7891
  SOCKSProxy : 127.0.0.1
}"#;
        let snap = parse_macos_scutil_proxy(clashx_out).expect("parsed macOS proxy");
        assert!(snap.enabled);
        assert_eq!(snap.proxy_url.as_deref(), Some("http://127.0.0.1:7890"));
        assert!(should_bypass_host("192.168.50.2", &snap.overrides));
        assert!(should_bypass_host("172.24.10.8", &snap.overrides));
        assert!(should_bypass_host("169.254.12.9", &snap.overrides));
        assert!(!should_bypass_host("172.32.0.1", &snap.overrides));
        assert!(should_bypass_host("macmini.local", &snap.overrides));

        let socks_only = r#"<dictionary> {
  HTTPEnable : 0
  HTTPSEnable : 0
  SOCKSEnable : 1
  SOCKSPort : 1080
  SOCKSProxy : 127.0.0.1
}"#;
        let snap_socks = parse_macos_scutil_proxy(socks_only).expect("parsed SOCKS5 proxy");
        assert_eq!(
            snap_socks.proxy_url.as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
    }

    #[tokio::test]
    async fn test_socks5_bridge_rejects_unauthenticated_local_probe_and_drops_cleanly() {
        let spawner = Arc::new(crate::traits::TokioHandleSpawner(
            tokio::runtime::Handle::current(),
        ));
        let mgr = ProxyManager::new(
            "custom".to_string(),
            "socks5://127.0.0.1:19999".to_string(),
            spawner,
        );
        let status = mgr.current_status();
        let bridge_url = Url::parse(
            status
                .effective_proxy_url
                .as_deref()
                .expect("bridge URL present"),
        )
        .unwrap();
        assert_eq!(bridge_url.username(), "lumina");
        assert!(bridge_url.password().is_some_and(|p| p.len() >= 16));
        let bridge_port = bridge_url.port().unwrap();
        let relay_port = mgr.relay_port();

        // Unauthenticated local process probing the SOCKS5 bridge MUST be rejected with HTTP 407!
        let mut probe = TcpStream::connect(("127.0.0.1", bridge_port))
            .await
            .expect("connect to local bridge");
        probe
            .write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
            .await
            .unwrap();
        let mut resp_buf = vec![0u8; 256];
        let n = probe.read(&mut resp_buf).await.unwrap();
        let resp_str = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            resp_str.starts_with("HTTP/1.1 407"),
            "Expected HTTP 407, got: {resp_str}"
        );
        drop(probe);

        // Dropping ProxyManager must immediately notify and release both loopback listeners!
        drop(mgr);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect(("127.0.0.1", bridge_port)).await.is_err());
        assert!(TcpStream::connect(("127.0.0.1", relay_port)).await.is_err());
    }
}
