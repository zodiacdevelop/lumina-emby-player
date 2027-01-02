use crate::AppState;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use md5::{Digest, Md5};
use reqwest::Url;
use tauri::{http, AppHandle, Manager};

pub use lumina_core::media_ext::{
    embyimg_url, fetch_bounded_external_image, is_allowed_external_image_url,
    normalize_embyimg_url, sniff_valid_image_mime, EMBYIMG_ORIGIN,
};

pub async fn handle_emby_image_protocol(
    app: &AppHandle,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let Some(state) = app.try_state::<AppState>() else {
        return empty_response(503);
    };

    let uri = request.uri();
    let segs: Vec<&str> = uri
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    if segs.is_empty() {
        return empty_response(400);
    }

    // Route 0: Real-time libmpv offscreen keyframe thumbnail -> /__live_thumb/{cache_key}
    if segs[0] == "__live_thumb" && segs.len() >= 2 {
        if let Some(th) = &state.mpv.thumbnailer {
            if let Some(bmp) = th.get_cached_bmp(segs[1]) {
                return image_bytes_response(bmp, "image/bmp");
            }
        }
        return empty_response(404);
    }

    // Route 1: Emby .bif Trickplay frame -> /__bif/{cache_key}/{frame_idx}
    if segs[0] == "__bif" && segs.len() >= 3 {
        if let Ok(idx) = segs[2].parse::<usize>() {
            if let Some(jpeg) = state.trickplay.get_bif_frame_jpeg(segs[1], idx).await {
                return image_bytes_response(jpeg, "image/jpeg");
            }
        }
        return empty_response(404);
    }

    // Route 2: Jellyfin Trickplay tile grid -> /__jftile/{server_id}/{item_id}/{ms_id}/{width}/{tile_idx}
    if segs[0] == "__jftile" && segs.len() >= 6 {
        let (Ok(w), Ok(t_idx)) = (segs[4].parse::<u32>(), segs[5].parse::<u32>()) else {
            return empty_response(400);
        };
        if let Some(server) = state.storage.get_server(segs[1]) {
            let device_id = state.storage.device_id();
            if let Some(jpeg) = state
                .trickplay
                .fetch_jellyfin_tile_jpeg(&server, &device_id, segs[2], segs[3], w, t_idx)
                .await
            {
                return image_bytes_response(jpeg, "image/jpeg");
            }
        }
        return empty_response(404);
    }

    // Route 3b: Local poster/fanart image inside mounted local/SMB external source roots -> /__localimg/{url_safe_b64}
    // Strictly validates canonical path containment within mounted external sources & magic-byte image header.
    if segs[0] == "__localimg" && segs.len() >= 2 {
        let Ok(raw_path_bytes) = URL_SAFE_NO_PAD.decode(segs[1]) else {
            return empty_response(400);
        };
        let Ok(path_str) = String::from_utf8(raw_path_bytes) else {
            return empty_response(400);
        };
        let path = std::path::Path::new(&path_str);
        if !state.sources.is_path_within_mounted_local_sources(path) {
            return empty_response(403);
        }
        if let Ok(meta) = tokio::fs::metadata(path).await {
            if meta.is_file() && meta.len() <= 15 * 1024 * 1024 {
                if let Ok(bytes) = tokio::fs::read(path).await {
                    if let Some(mime) = sniff_valid_image_mime(&bytes) {
                        return image_bytes_response(bytes, mime);
                    }
                }
            }
        }
        return empty_response(404);
    }

    // Route 3: External proxied & disk-cached image (TMDB posters / backdrops) -> /__extimg/{url_safe_b64}
    // Hardened against SSRF (blocks loopback / RFC1918 / link-local targets) and bounded to <= 10 MB image payloads.
    if segs[0] == "__extimg" && segs.len() >= 2 {
        let Ok(raw_url_bytes) = URL_SAFE_NO_PAD.decode(segs[1]) else {
            return empty_response(400);
        };
        let Ok(remote_url) = String::from_utf8(raw_url_bytes) else {
            return empty_response(400);
        };
        let Ok(parsed_url) = Url::parse(&remote_url) else {
            return empty_response(400);
        };
        if !is_allowed_external_image_url(&parsed_url) {
            return empty_response(403);
        }

        let mut hasher = Md5::new();
        hasher.update(remote_url.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let cache_file = state
            .storage
            .image_cache_dir
            .join(format!("ext_{hash_hex}.img"));

        if cache_file.exists() {
            if let Ok(bytes) = tokio::fs::read(&cache_file).await {
                if let Some(mime) = sniff_valid_image_mime(&bytes) {
                    return image_bytes_response(bytes, mime);
                }
            }
        }

        let _permit = state.image_semaphore.acquire().await;
        if let Some(vec) =
            fetch_bounded_external_image(state.proxy.stream_client(), &parsed_url).await
        {
            if let Some(mime) = sniff_valid_image_mime(&vec) {
                let _ = tokio::fs::write(&cache_file, &vec).await;
                return image_bytes_response(vec, mime);
            }
        }
        return empty_response(404);
    }

    if segs.len() < 3 {
        return empty_response(400);
    }

    let server_id = segs[0];
    let item_id = segs[1];
    let image_type = segs[2];

    let mut tag: Option<String> = None;
    let mut max_width: Option<u32> = None;
    if let Some(q) = uri.query() {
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
    let cache_file = state.storage.image_cache_dir.join(format!("{hash_hex}.img"));

    if cache_file.exists() {
        if let Ok(bytes) = tokio::fs::read(&cache_file).await {
            if !bytes.is_empty() {
                let mime = sniff_valid_image_mime(&bytes).unwrap_or("image/jpeg");
                return image_bytes_response(bytes, mime);
            }
        }
    }

    let Some(server) = state.storage.get_server(server_id) else {
        return empty_response(404);
    };
    let _permit = state.image_semaphore.acquire().await;
    let device_id = state.storage.device_id();

    match state
        .emby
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
            image_bytes_response(bytes, &content_type)
        }
        _ => empty_response(404),
    }
}

fn image_bytes_response(bytes: Vec<u8>, content_type: &str) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(200)
        .header(http::header::CONTENT_TYPE, content_type)
        .header(
            http::header::CACHE_CONTROL,
            "public, max-age=31536000, immutable",
        )
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .unwrap()
}

fn empty_response(status: u16) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .body(Vec::new())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumina_core::media_ext::resolve_and_validate_redirect_url;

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
        assert!(resolve_and_validate_redirect_url(&origin, "https://cdn.example.com/a.webp").is_some());
        assert!(resolve_and_validate_redirect_url(&origin, "/t/p/original/poster.jpg").is_some());
        assert!(resolve_and_validate_redirect_url(&origin, "http://127.0.0.1:8096/secret").is_none());
        assert!(resolve_and_validate_redirect_url(&origin, "http://192.168.1.10/img.png").is_none());
        assert!(resolve_and_validate_redirect_url(&origin, "http://localhost/admin").is_none());
    }
}
