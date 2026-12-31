use std::path::Path;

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
