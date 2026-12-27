use futures_util::StreamExt;
use parking_lot::RwLock;
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE,
    LOCATION, RANGE, USER_AGENT,
};
use reqwest::{Client, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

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
struct StreamSession {
    original_url: String,
    user_agent: String,
    auth_header: Option<String>,
    cached_final_url: Option<(String, Instant)>,
}

pub struct ProxyManager {
    config: Arc<RwLock<ProxyConfigState>>,
    sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>>,
    api_client: Client,
    raw_stream_client: Client,
    sessions: Arc<RwLock<HashMap<String, StreamSession>>>,
    local_port: u16,
}

impl ProxyManager {
    pub fn new(initial_mode: String, initial_custom_url: String) -> Arc<Self> {
        let config = Arc::new(RwLock::new(ProxyConfigState {
            mode: initial_mode,
            custom_url: initial_custom_url,
        }));
        let sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>> =
            Arc::new(RwLock::new(None));

        let api_proxy = build_dynamic_reqwest_proxy(config.clone(), sys_cache.clone());
        let api_client = Client::builder()
            .timeout(Duration::from_secs(22))
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(8))
            .proxy(api_proxy)
            .build()
            .expect("Failed to build proxied API reqwest client");

        // Raw binary stream client: manual redirect handling (to cache 302 CDN URLs) + no_gzip (to preserve exact Content-Length / Range!)
        let stream_proxy = build_dynamic_reqwest_proxy(config.clone(), sys_cache.clone());
        let raw_stream_client = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .no_gzip()
            .proxy(stream_proxy)
            .build()
            .expect("Failed to build proxied stream reqwest client");

        let sessions = Arc::new(RwLock::new(HashMap::new()));

        // Bind synchronous std::net::TcpListener on 127.0.0.1:0 so port is immediately known before Tokio accept loop starts
        let std_listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("Failed to bind 127.0.0.1 stream relay");
        let _ = std_listener.set_nonblocking(true);
        let local_port = std_listener.local_addr().map(|a| a.port()).unwrap_or(0);

        let mgr = Arc::new(Self {
            config,
            sys_cache,
            api_client,
            raw_stream_client,
            sessions,
            local_port,
        });

        let mgr_clone = mgr.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(listener) = TcpListener::from_std(std_listener) {
                run_local_stream_relay(listener, mgr_clone).await;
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

    pub fn update_config(&self, mode: String, custom_url: String) {
        let mut cfg = self.config.write();
        cfg.mode = mode;
        cfg.custom_url = custom_url;
        // Invalidate system registry cache so status refreshes immediately
        *self.sys_cache.write() = None;
    }

    pub fn current_status(&self) -> ProxyStatusInfo {
        let cfg = self.config.read().clone();
        let sys = read_windows_system_proxy();
        let system_proxy_detected = if sys.enabled {
            sys.proxy_url.clone()
        } else {
            None
        };

        let effective_proxy_url = match cfg.mode.as_str() {
            "direct" => None,
            "custom" => normalize_proxy_endpoint(&cfg.custom_url),
            _ => system_proxy_detected.clone(),
        };

        let summary_label = match cfg.mode.as_str() {
            "direct" => "强制直连".to_string(),
            "custom" => match &effective_proxy_url {
                Some(u) => format!("自定义代理 · {}", strip_scheme(u)),
                None => "自定义代理 (未配置)".to_string(),
            },
            _ => match &effective_proxy_url {
                Some(u) => format!("系统代理 · {}", strip_scheme(u)),
                None => "系统代理 (当前未开启 -> 直连)".to_string(),
            },
        };

        ProxyStatusInfo {
            mode: cfg.mode,
            effective_proxy_url,
            system_proxy_detected,
            summary_label,
        }
    }

    /// Registers an Emby DirectPlay stream URL in the local loopback relay so libmpv
    /// plays `http://127.0.0.1:<port>/stream/<token>/video.<ext>` while Rust handles
    /// HTTPS + 302 Redirects + HTTP Range + Clash/System Proxy tunneling!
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
        let token = Uuid::new_v4().simple().to_string();
        let ext = container_ext
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("mkv");

        {
            let mut map = self.sessions.write();
            if map.len() >= 24 {
                map.clear();
            }
            map.insert(
                token.clone(),
                StreamSession {
                    original_url: upstream_url,
                    user_agent,
                    auth_header,
                    cached_final_url: None,
                },
            );
        }

        format!(
            "http://127.0.0.1:{}/stream/{}/video.{}",
            self.local_port, token, ext
        )
    }

    /// Opens a long-lived binary HTTP stream (no total body timeout) following up to 8 302 hops,
    /// stripping Basic/Bearer auth when redirected across hosts (e.g. Alist -> Cloud Drive CDN).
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
            range_val.as_deref(),
            "GET",
        )
        .await
    }
}

fn strip_scheme(url: &str) -> &str {
    url.trim_start_matches("http://")
        .trim_start_matches("https://")
}

fn build_dynamic_reqwest_proxy(
    config: Arc<RwLock<ProxyConfigState>>,
    sys_cache: Arc<RwLock<Option<(Instant, SystemProxySnapshot)>>>,
) -> Proxy {
    Proxy::custom(move |target_url: &Url| -> Option<String> {
        let host = target_url.host_str()?;
        // Never route local loopback through proxy
        if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
            return None;
        }

        let cfg = config.read().clone();
        match cfg.mode.as_str() {
            "direct" => None,
            "custom" => normalize_proxy_endpoint(&cfg.custom_url),
            _ => {
                let snap = get_cached_system_proxy(&sys_cache);
                if !snap.enabled {
                    return None;
                }
                let proxy_url = snap.proxy_url?;
                if should_bypass_host(host, &snap.overrides) {
                    None
                } else {
                    Some(proxy_url)
                }
            }
        }
    })
}

fn get_cached_system_proxy(
    cache: &RwLock<Option<(Instant, SystemProxySnapshot)>>,
) -> SystemProxySnapshot {
    {
        let guard = cache.read();
        if let Some((ts, snap)) = &*guard {
            if ts.elapsed() < Duration::from_millis(1500) {
                return snap.clone();
            }
        }
    }
    let fresh = read_windows_system_proxy();
    *cache.write() = Some((Instant::now(), fresh.clone()));
    fresh
}

#[cfg(windows)]
fn read_windows_system_proxy() -> SystemProxySnapshot {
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

    // Fallback to standard environment variables if registry proxy is off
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

fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Case 1: Per-protocol list like "http=127.0.0.1:7897;https=127.0.0.1:7897"
    if trimmed.contains('=') {
        let mut https_pick = None;
        let mut http_pick = None;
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
                    _ => {
                        if any_pick.is_none() {
                            any_pick = normalize_proxy_endpoint(a);
                        }
                    }
                }
            }
        }
        return https_pick.or(http_pick).or(any_pick);
    }

    // Case 2: Unified endpoint like "127.0.0.1:7897" or "http://127.0.0.1:7897"
    normalize_proxy_endpoint(trimmed)
}

fn normalize_proxy_endpoint(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("http://") || t.starts_with("https://") {
        Some(t.to_string())
    } else if let Some(rest) = t.strip_prefix("socks5://").or_else(|| t.strip_prefix("socks://")) {
        // Clash / v2rayN mixed ports accept HTTP CONNECT on the same port, or keep http:// fallback
        // since reqwest without socks feature uses HTTP CONNECT cleanly
        Some(format!("http://{rest}"))
    } else {
        Some(format!("http://{t}"))
    }
}

fn should_bypass_host(host: &str, overrides: &[String]) -> bool {
    let lower = host.to_lowercase();
    for pat in overrides {
        if pat == "<local>" {
            if !lower.contains('.') {
                return true;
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
        } else if lower == *pat {
            return true;
        }
    }
    false
}

async fn run_local_stream_relay(listener: TcpListener, mgr: Arc<ProxyManager>) {
    loop {
        let Ok((mut socket, _)) = listener.accept().await else {
            continue;
        };
        let _ = socket.set_nodelay(true);
        let mgr_cl = mgr.clone();
        tokio::spawn(async move {
            let _ = handle_stream_socket(&mut socket, &mgr_cl).await;
        });
    }
}

async fn handle_stream_socket(socket: &mut TcpStream, mgr: &ProxyManager) -> Result<(), String> {
    let mut buf = vec![0u8; 8192];
    let mut filled = 0usize;

    loop {
        if filled >= buf.len() {
            break;
        }
        let n = socket
            .read(&mut buf[filled..])
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        filled += n;
        if buf[..filled].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }

    let req_text = String::from_utf8_lossy(&buf[..filled]);
    let mut lines = req_text.lines();
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let path = parts.next().unwrap_or("/");

    // Expected path: /stream/{token}/video.{ext}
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

    let Some(session) = mgr.sessions.read().get(token).cloned() else {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Session Expired\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    // Determine starting URL (reuse cached 302 CDN URL if fresh within 12 minutes)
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
        range_header.as_deref(),
        &method,
    )
    .await;

    // Self-healing fallback: if cached 302 CDN link expired (401/403/410), re-resolve from original_url
    if cached_url.is_some() {
        let should_refresh = match &upstream_resp {
            Ok(r) => matches!(r.status().as_u16(), 401 | 403 | 410),
            Err(_) => true,
        };
        if should_refresh {
            if let Some(s) = mgr.sessions.write().get_mut(token) {
                s.cached_final_url = None;
            }
            upstream_resp = fetch_with_manual_redirects(
                mgr,
                Some(token),
                &session.original_url,
                &session.user_agent,
                session.auth_header.as_deref(),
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

async fn fetch_with_manual_redirects(
    mgr: &ProxyManager,
    token: Option<&str>,
    start_url: &str,
    user_agent: &str,
    initial_auth_header: Option<&str>,
    range: Option<&str>,
    method: &str,
) -> Result<reqwest::Response, String> {
    let origin_url = Url::parse(start_url).map_err(|e| format!("Invalid stream URL: {e}"))?;
    let origin_host = origin_url.host_str().unwrap_or("").to_ascii_lowercase();
    let mut current_url = origin_url;

    for _hop in 0..8 {
        let mut headers = HeaderMap::new();
        if let Ok(ua) = HeaderValue::from_str(user_agent) {
            headers.insert(USER_AGENT, ua);
        }
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        if let Some(r) = range {
            if let Ok(rv) = HeaderValue::from_str(r) {
                headers.insert(RANGE, rv);
            }
        }
        // Only send WebDAV Basic/Bearer Authorization to the origin host; strip on cross-host 302 redirects (e.g. Alist -> OSS/S3 CDN)
        if let Some(auth_val) = initial_auth_header {
            let curr_host = current_url.host_str().unwrap_or("").to_ascii_lowercase();
            if curr_host == origin_host {
                if let Ok(av) = HeaderValue::from_str(auth_val) {
                    headers.insert(reqwest::header::AUTHORIZATION, av);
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
                    // Only cache cross-host CDN redirect URLs when auth is no longer needed
                    if initial_auth_header.is_none() || next_host != origin_host {
                        if let Some(sess) = mgr.sessions.write().get_mut(tok) {
                            sess.cached_final_url = Some((next_url.to_string(), Instant::now()));
                        }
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
