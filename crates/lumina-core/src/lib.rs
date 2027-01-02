pub mod content_filter;
pub mod danmaku;
pub mod downloads;
pub mod emby;
pub mod fs_utils;
pub mod iptv;
pub mod media_ext;
pub mod proxy;
pub mod scrobble;
pub mod shaders;
pub mod sources;
pub mod storage;
pub mod subtitle;
pub mod sync;
pub mod traits;
pub mod trickplay;

#[cfg(test)]
mod headless_tests {
    use super::media_ext::{embyimg_url, is_supported_video_path, normalize_embyimg_url};
    use super::traits::{CoreEventSink, NoopEventSink};

    #[test]
    fn test_lumina_core_headless_traits_and_media_helpers() {
        let sink = NoopEventSink;
        sink.emit_json("test-event", serde_json::json!({ "ok": true }));
        assert!(is_supported_video_path("/Movies/Dune.2160p.mkv"));
        assert!(!is_supported_video_path("/Movies/Dune.nfo"));
        let u = embyimg_url("__extimg/abc");
        assert_eq!(normalize_embyimg_url("http://embyimg.localhost/__extimg/abc"), u);
        assert_eq!(normalize_embyimg_url("embyimg://localhost/__extimg/abc"), u);
    }
}
