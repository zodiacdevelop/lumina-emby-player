use futures_util::StreamExt;
use reqwest::header::LOCATION;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::Duration;
use url::Url;

/// 10 MB strict cap for external proxied artwork payloads (TMDB / IPTV logos).
pub const MAX_EXT_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// Tauri v2 custom URI scheme origin for cached images:
/// - Windows (WebView2 / Chromium): `http://embyimg.localhost`
/// - macOS & Linux (WKWebView / WebKitGTK): `embyimg://localhost`
#[cfg(windows)]
pub const EMBYIMG_ORIGIN: &str = "http://embyimg.localhost";
#[cfg(not(windows))]
pub const EMBYIMG_ORIGIN: &str = "embyimg://localhost";

pub fn embyimg_url(path: &str) -> String {
    let clean = path.trim_start_matches('/');
    format!("{EMBYIMG_ORIGIN}/{clean}")
}

pub fn normalize_embyimg_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("http://embyimg.localhost/") {
        return embyimg_url(rest);
    }
    if let Some(rest) = url.strip_prefix("embyimg://localhost/") {
        return embyimg_url(rest);
    }
    url.to_string()
}

pub fn is_supported_video_path(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mkv"
            | "mp4"
            | "m4v"
            | "mov"
            | "avi"
            | "ts"
            | "m2ts"
            | "mts"
            | "webm"
            | "flv"
            | "wmv"
            | "mpg"
            | "mpeg"
            | "rmvb"
            | "iso"
    )
}

pub fn resolve_and_validate_redirect_url(current: &Url, location: &str) -> Option<Url> {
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

/// Fetches an external image using a no-redirect client so EVERY 3xx redirect hop is
/// independently validated against the SSRF allowlist before dialing, bounded to <= 10 MB and 20s.
pub async fn fetch_bounded_external_image(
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
            let resp = no_redirect_client
                .get(current_url.clone())
                .send()
                .await
                .ok()?;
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

pub fn is_allowed_external_image_url(url: &Url) -> bool {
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
        || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 Unique Local
        || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 Link-Local
}

pub fn sniff_valid_image_mime(bytes: &[u8]) -> Option<&'static str> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extimg_ssrf_guard_blocks_private_and_loopback_targets() {
        let allowed = Url::parse("https://image.tmdb.org/t/p/w500/abc.jpg").unwrap();
        assert!(is_allowed_external_image_url(&allowed));

        for blocked_raw in [
            "http://127.0.0.1:45120/stream/secret",
            "http://localhost:8096/emby/System/Info",
            "http://192.168.1.1/admin.png",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]:8080/test.png",
            "http://nas.local/poster.jpg",
            "file:///C:/Windows/win.ini",
        ] {
            let u = Url::parse(blocked_raw).unwrap();
            assert!(
                !is_allowed_external_image_url(&u),
                "Must block private/local URL: {blocked_raw}"
            );
        }
    }

    #[test]
    fn test_sniff_valid_image_mime_rejects_non_image_payloads() {
        assert_eq!(
            sniff_valid_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00]),
            Some("image/jpeg")
        );
        assert_eq!(
            sniff_valid_image_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A]),
            Some("image/png")
        );
        assert_eq!(sniff_valid_image_mime(b"<html>not an image</html>"), None);
    }

    #[test]
    fn test_redirect_hop_ssrf_guard_blocks_private_redirect_targets() {
        let origin = Url::parse("https://image.tmdb.org/t/p/w500/poster.jpg").unwrap();
        assert!(
            resolve_and_validate_redirect_url(&origin, "https://cdn.example.com/a.webp").is_some()
        );
        assert!(resolve_and_validate_redirect_url(&origin, "/t/p/original/poster.jpg").is_some());
        assert!(
            resolve_and_validate_redirect_url(&origin, "http://127.0.0.1:8096/secret").is_none()
        );
        assert!(
            resolve_and_validate_redirect_url(&origin, "http://192.168.1.10/img.png").is_none()
        );
        assert!(resolve_and_validate_redirect_url(&origin, "http://localhost/admin").is_none());
    }
}
