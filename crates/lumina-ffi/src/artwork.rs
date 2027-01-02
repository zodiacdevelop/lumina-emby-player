use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::StreamExt;
use lumina_core::emby::EmbyClient;
use lumina_core::proxy::ProxyManager;
use lumina_core::storage::StorageManager;
use md5::{Digest, Md5};
use reqwest::header::LOCATION;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

const MAX_EXT_IMAGE_BYTES: usize = 10 * 1024 * 1024;

pub struct ArtworkRelayServer {
    port: u16,
    token: String,
    abort_handle: tokio::task::AbortHandle,
}

impl Drop for ArtworkRelayServer {
    fn drop(&mut self) {
        self.abort_handle.abort();
    }
}

impl ArtworkRelayServer {
    pub fn spawn(
        handle: &tokio::runtime::Handle,
        storage: Arc<StorageManager>,
        proxy: Arc<ProxyManager>,
        emby: Arc<EmbyClient>,
    ) -> Self {
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("Failed to bind 127.0.0.1 mobile/TV artwork relay");
        let _ = std_listener.set_nonblocking(true);
        let port = std_listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let token = Uuid::new_v4().simple().to_string();
        let token_for_task = token.clone();
        let sem = Arc::new(Semaphore::new(12));

        let join_handle = handle.spawn(async move {
            let Ok(listener) = TcpListener::from_std(std_listener) else {
                return;
            };
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    continue;
                };
                let token_cl = token_for_task.clone();
                let storage_cl = storage.clone();
                let proxy_cl = proxy.clone();
                let emby_cl = emby.clone();
                let sem_cl = sem.clone();
                tokio::spawn(async move {
                    let _ = handle_artwork_connection(
                        &mut sock,
                        &token_cl,
                        &storage_cl,
                        &proxy_cl,
                        &emby_cl,
                        &sem_cl,
                    )
                    .await;
                });
            }
        });

        Self {
            port,
            token,
            abort_handle: join_handle.abort_handle(),
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

pub fn build_emby_item_image_url(
    port: u16,
    token: &str,
    server_id: &str,
    item_id: &str,
    image_type: &str,
    tag: Option<&str>,
    max_width: Option<u32>,
) -> String {
    let mut url = format!("http://127.0.0.1:{port}/__art_{token}/{server_id}/{item_id}/{image_type}");
    let mut params = Vec::new();
    if let Some(w) = max_width.filter(|&w| w > 0) {
        params.push(format!("maxWidth={w}"));
    }
    if let Some(t) = tag.filter(|t| !t.is_empty()) {
        params.push(format!("tag={t}"));
    }
    if !params.is_empty() {
        url.push('?');
        url.push_str(&params.join("&"));
    }
    url
}

pub fn rewrite_artwork_url(port: u16, token: &str, raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://127.0.0.1:") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed
        .strip_prefix("embyimg://localhost/")
        .or_else(|| trimmed.strip_prefix("http://embyimg.localhost/"))
        .or_else(|| trimmed.strip_prefix("https://embyimg.localhost/"))
    {
        return Some(format!("http://127.0.0.1:{port}/__art_{token}/{rest}"));
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        let encoded = URL_SAFE_NO_PAD.encode(trimmed.as_bytes());
        return Some(format!("http://127.0.0.1:{port}/__art_{token}/__extimg/{encoded}"));
    }
    None
}

async fn handle_artwork_connection(
    sock: &mut TcpStream,
    expected_token: &str,
    storage: &StorageManager,
    proxy: &ProxyManager,
    emby: &EmbyClient,
    sem: &Semaphore,
) -> Result<(), String> {
    let mut buf = vec![0u8; 4096];
    let mut filled = 0usize;
    let read_res = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if filled >= buf.len() {
                return Ok::<bool, String>(false);
            }
            let n = sock
                .read(&mut buf[filled..])
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(true);
            }
            filled += n;
            if buf[..filled].windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(true);
            }
        }
    })
    .await;

    match read_res {
        Err(_) => {
            write_empty_status(sock, 408, "Request Timeout").await;
            return Ok(());
        }
        Ok(Ok(false)) => {
            write_empty_status(sock, 400, "Bad Request").await;
            return Ok(());
        }
        Ok(Err(e)) => return Err(e),
        Ok(Ok(true)) => {
            if filled == 0 {
                return Ok(());
            }
        }
    }

    let req_str = String::from_utf8_lossy(&buf[..filled]);
    let first_line = req_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_target = parts.next().unwrap_or("/");
    if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("HEAD") {
        write_empty_status(sock, 405, "Method Not Allowed").await;
        return Ok(());
    }
    let head_only = method.eq_ignore_ascii_case("HEAD");

    let (path_part, query_part) = match raw_target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw_target, None),
    };
    let all_segs: Vec<&str> = path_part
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    let expected_prefix = format!("__art_{expected_token}");
    if all_segs.first().copied() != Some(expected_prefix.as_str()) {
        write_empty_status(sock, 403, "Forbidden").await;
        return Ok(());
    }
    let segs = &all_segs[1..];
    if segs.is_empty() {
        write_empty_status(sock, 400, "Bad Request").await;
        return Ok(());
    }

    // Route 1: SSRF-hardened external artwork (TMDB / IPTV logos) -> /__extimg/{url_safe_b64}
    if segs[0] == "__extimg" && segs.len() >= 2 {
        let Ok(raw_bytes) = URL_SAFE_NO_PAD.decode(segs[1]) else {
            write_empty_status(sock, 400, "Bad Request").await;
            return Ok(());
        };
        let Ok(remote_url) = String::from_utf8(raw_bytes) else {
            write_empty_status(sock, 400, "Bad Request").await;
            return Ok(());
        };
        let Ok(parsed_url) = Url::parse(&remote_url) else {
            write_empty_status(sock, 400, "Bad Request").await;
            return Ok(());
        };
        if !is_allowed_external_image_url(&parsed_url) {
            write_empty_status(sock, 403, "Forbidden").await;
            return Ok(());
        }

        let mut hasher = Md5::new();
        hasher.update(remote_url.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let cache_file = storage.image_cache_dir.join(format!("ext_{hash_hex}.img"));

        if cache_file.exists() {
            if let Ok(bytes) = tokio::fs::read(&cache_file).await {
                if let Some(mime) = sniff_valid_image_mime(&bytes) {
                    write_image_payload(sock, &bytes, mime, head_only).await;
                    return Ok(());
                }
            }
        }

        let _permit = sem.acquire().await;
        if let Some(bytes) = fetch_bounded_external_image(proxy.stream_client(), &parsed_url).await
        {
            if let Some(mime) = sniff_valid_image_mime(&bytes) {
                let _ = tokio::fs::write(&cache_file, &bytes).await;
                write_image_payload(sock, &bytes, mime, head_only).await;
                return Ok(());
            }
        }
        write_empty_status(sock, 404, "Not Found").await;
        return Ok(());
    }

    // Route 2: Emby / Jellyfin authenticated item artwork -> /{server_id}/{item_id}/{image_type}
    if segs.len() < 3 {
        write_empty_status(sock, 400, "Bad Request").await;
        return Ok(());
    }
    let server_id = segs[0];
    let item_id = segs[1];
    let image_type = segs[2];

    let mut tag: Option<String> = None;
    let mut max_width: Option<u32> = None;
    if let Some(q) = query_part {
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
    let cache_file = storage.image_cache_dir.join(format!("{hash_hex}.img"));

    if cache_file.exists() {
        if let Ok(bytes) = tokio::fs::read(&cache_file).await {
            if !bytes.is_empty() {
                let mime = sniff_valid_image_mime(&bytes).unwrap_or("image/jpeg");
                write_image_payload(sock, &bytes, mime, head_only).await;
                return Ok(());
            }
        }
    }

    let Some(server) = storage.get_server(server_id) else {
        write_empty_status(sock, 404, "Not Found").await;
        return Ok(());
    };
    let _permit = sem.acquire().await;
    let device_id = storage.device_id();

    match emby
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
            let mime = sniff_valid_image_mime(&bytes).unwrap_or(content_type.as_str());
            write_image_payload(sock, &bytes, mime, head_only).await;
        }
        _ => write_empty_status(sock, 404, "Not Found").await,
    }
    Ok(())
}

async fn write_image_payload(sock: &mut TcpStream, bytes: &[u8], mime: &str, head_only: bool) {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: public, max-age=31536000, immutable\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    if sock.write_all(header.as_bytes()).await.is_ok() && !head_only {
        let _ = sock.write_all(bytes).await;
    }
    let _ = sock.flush().await;
}

async fn write_empty_status(sock: &mut TcpStream, code: u16, reason: &str) {
    let header =
        format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = sock.write_all(header.as_bytes()).await;
    let _ = sock.flush().await;
}

fn resolve_and_validate_redirect_url(current: &Url, location: &str) -> Option<Url> {
    let next = current
        .join(location)
        .or_else(|_| Url::parse(location))
        .ok()?;
    if is_allowed_external_image_url(&next) {
        Some(next)
    } else {
        None
    }
}

async fn fetch_bounded_external_image(
    no_redirect_client: &reqwest::Client,
    initial_url: &Url,
) -> Option<Vec<u8>> {
    const MAX_REDIRECT_HOPS: usize = 5;

    let fut = async move {
        let mut current_url = initial_url.clone();
        let mut final_resp = None;

        for _ in 0..=MAX_REDIRECT_HOPS {
            if !is_allowed_external_image_url(&current_url) {
                return None;
            }
            let resp = no_redirect_client.get(current_url.clone()).send().await.ok()?;
            if resp.status().is_redirection() {
                let loc = resp.headers().get(LOCATION)?.to_str().ok()?;
                current_url = resolve_and_validate_redirect_url(&current_url, loc)?;
                continue;
            }
            final_resp = Some(resp);
            break;
        }

        let resp = final_resp?;
        if !resp.status().is_success() {
            return None;
        }
        if resp
            .content_length()
            .is_some_and(|cl| cl > MAX_EXT_IMAGE_BYTES as u64)
        {
            return None;
        }
        let mut out = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.ok()?;
            if out.len().saturating_add(chunk.len()) > MAX_EXT_IMAGE_BYTES {
                return None;
            }
            out.extend_from_slice(&chunk);
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    };

    tokio::time::timeout(Duration::from_secs(20), fut)
        .await
        .ok()
        .flatten()
}

pub(crate) fn is_allowed_external_image_url(url: &Url) -> bool {
    let scheme = url.scheme();
    if scheme != "https" && scheme != "http" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !is_non_public_ipv4(ip),
        Some(url::Host::Ipv6(ip)) => !is_non_public_ipv6(ip),
        Some(url::Host::Domain(d)) => {
            let dl = d.trim_end_matches('.').to_ascii_lowercase();
            !(dl.is_empty()
                || dl == "localhost"
                || dl.ends_with(".localhost")
                || dl.ends_with(".local")
                || dl.ends_with(".lan")
                || dl.ends_with(".internal")
                || !dl.contains('.'))
        }
        None => false,
    }
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || o[0] == 0
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(v4);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00
        || (seg0 & 0xffc0) == 0xfe80
}

pub(crate) fn sniff_valid_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 4 {
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}
