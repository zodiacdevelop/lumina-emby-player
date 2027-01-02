use lumina_core::emby::{EmbyClient, LibraryQueryParams};
use lumina_core::iptv::IptvManager;
use lumina_core::proxy::ProxyManager;
use lumina_core::sources::ExternalSourceManager;
use lumina_core::storage::{
    ClientIdentityConfig, EmbyServerProfile, ServerRoute, StorageManager, VaultHandle,
};
use lumina_core::sync::CloudSyncService;
use lumina_core::traits::{SecretVault, TokioHandleSpawner};
use reqwest::header::RANGE;
use reqwest::StatusCode;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use parking_lot::RwLock;
use uuid::Uuid;

struct TestVault(&'static str);

impl SecretVault for TestVault {
    fn seal(&self, plaintext: &str) -> Result<String, String> {
        Ok(format!("{}::{plaintext}", self.0))
    }

    fn open(&self, ciphertext: &str) -> Result<String, String> {
        ciphertext
            .strip_prefix(&format!("{}::", self.0))
            .map(str::to_string)
            .ok_or_else(|| "vault prefix mismatch".to_string())
    }
}

#[derive(Default)]
struct MockServerState {
    sync_blob: RwLock<Option<String>>,
    cdn_received_emby_auth: RwLock<bool>,
    cdn_received_custom_referer: RwLock<Option<String>>,
}

const MOCK_VIDEO_BYTES: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_LUMINA_4K_DOVI_PAYLOAD";

async fn spawn_mock_media_ecosystem() -> (u16, Arc<MockServerState>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local mock server");
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(MockServerState::default());
    let state_cl = state.clone();

    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let st = state_cl.clone();
            let p = port;
            tokio::spawn(async move {
                let _ = handle_mock_http(&mut sock, p, &st).await;
            });
        }
    });

    (port, state)
}

async fn handle_mock_http(
    sock: &mut TcpStream,
    port: u16,
    state: &MockServerState,
) -> Result<(), String> {
    let mut buf = vec![0u8; 32768];
    let mut filled = 0usize;
    let header_end = loop {
        let n = sock.read(&mut buf[filled..]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        filled += n;
        if let Some(idx) = buf[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
            break idx + 4;
        }
    };

    let head_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head_str.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let raw_target = parts.next().unwrap_or("/");

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    while filled < header_end + content_len {
        if filled >= buf.len() {
            buf.resize(header_end + content_len + 64, 0);
        }
        let n = sock
            .read(&mut buf[filled..header_end + content_len])
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    let body_bytes = &buf[header_end..(header_end + content_len).min(filled)];
    let body_str = String::from_utf8_lossy(body_bytes);

    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_target, ""),
    };

    // 1. Emby Views
    if path == "/emby/Users/u1/Views" {
        let json = serde_json::json!({
            "Items": [
                { "Id": "lib_movies", "Name": "4K 电影库", "Type": "CollectionFolder", "CollectionType": "movies" },
                { "Id": "lib_private", "Name": "私人珍藏", "Type": "CollectionFolder", "CollectionType": "movies" }
            ],
            "TotalRecordCount": 2
        });
        return write_json(sock, 200, &json).await;
    }

    // 2. Emby Genres
    if path == "/emby/Genres" {
        let json = serde_json::json!({
            "Items": [
                { "Id": "g1", "Name": "科幻", "Type": "Genre" },
                { "Id": "g2", "Name": "恐怖", "Type": "Genre" }
            ],
            "TotalRecordCount": 2
        });
        return write_json(sock, 200, &json).await;
    }

    // 3. Emby Paginated Library Items (Page 0 = 2 horror items filtered out; Page 1 at StartIndex=2 = 1 visible 4K DoVi item!)
    if path == "/emby/Users/u1/Items" {
        let start_idx = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("StartIndex="))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);

        let json = if start_idx == 0 {
            serde_json::json!({
                "Items": [
                    {
                        "Id": "hor_1",
                        "Name": "Saw X",
                        "Type": "Movie",
                        "Genres": ["恐怖"],
                        "MediaSources": [{
                            "Id": "ms_h1",
                            "MediaStreams": [{ "Index": 0, "Type": "Video", "Width": 3840, "Height": 2160, "VideoRange": "HDR", "VideoDoViTitle": "DV" }]
                        }]
                    },
                    {
                        "Id": "hor_2",
                        "Name": "Adult Secret",
                        "Type": "Movie",
                        "OfficialRating": "NC-17",
                        "Genres": ["剧情"],
                        "MediaSources": [{
                            "Id": "ms_h2",
                            "MediaStreams": [{ "Index": 0, "Type": "Video", "Width": 3840, "Height": 2160, "VideoRange": "HDR", "VideoDoViTitle": "DV" }]
                        }]
                    }
                ],
                "TotalRecordCount": 3
            })
        } else {
            serde_json::json!({
                "Items": [
                    {
                        "Id": "mov_dune2",
                        "Name": "Dune: Part Two",
                        "Type": "Movie",
                        "ProductionYear": 2024,
                        "Genres": ["科幻"],
                        "RunTimeTicks": 90_000_000_000i64,
                        "MediaSources": [{
                            "Id": "ms_dune2",
                            "Container": "mkv",
                            "MediaStreams": [{
                                "Index": 0,
                                "Type": "Video",
                                "Width": 3840,
                                "Height": 2160,
                                "RealFrameRate": 23.976,
                                "VideoRange": "HDR",
                                "VideoDoViTitle": "DV Profile 8.1"
                            }]
                        }]
                    }
                ],
                "TotalRecordCount": 3
            })
        };
        return write_json(sock, 200, &json).await;
    }

    // 4. Emby Item Detail & PlaybackInfo
    if path == "/emby/Users/u1/Items/mov_dune2" {
        let json = serde_json::json!({
            "Id": "mov_dune2",
            "Name": "Dune: Part Two",
            "Type": "Movie",
            "ProductionYear": 2024,
            "RunTimeTicks": 90_000_000_000i64,
            "MediaSources": [{
                "Id": "ms_dune2",
                "Container": "mkv",
                "Path": "/mnt/media/Dune.Part.Two.2024.2160p.DoVi.mkv",
                "SupportsDirectPlay": true,
                "SupportsDirectStream": true,
                "MediaStreams": [{
                    "Index": 0,
                    "Type": "Video",
                    "Width": 3840,
                    "Height": 2160,
                    "RealFrameRate": 23.976,
                    "VideoRange": "HDR",
                    "VideoDoViTitle": "DV Profile 8.1"
                }]
            }]
        });
        return write_json(sock, 200, &json).await;
    }

    if path == "/emby/Items/mov_dune2/PlaybackInfo" {
        let json = serde_json::json!({
            "PlaySessionId": "ps_e2e_1",
            "MediaSources": [{
                "Id": "ms_dune2",
                "Container": "mkv",
                "Path": "/mnt/media/Dune.Part.Two.2024.2160p.DoVi.mkv",
                "SupportsDirectPlay": true,
                "SupportsDirectStream": true,
                "MediaStreams": [{
                    "Index": 0,
                    "Type": "Video",
                    "Width": 3840,
                    "Height": 2160,
                    "RealFrameRate": 23.976,
                    "VideoRange": "HDR",
                    "VideoDoViTitle": "DV Profile 8.1"
                }]
            }]
        });
        return write_json(sock, 200, &json).await;
    }

    // 5. Emby Stream -> 302 Redirect to Cross-Domain Cloud CDN (`localhost` vs `127.0.0.1`)
    if path.starts_with("/emby/Videos/mov_dune2/stream") {
        let loc = format!("http://localhost:{port}/cdn/dune2.mkv?sig=cloud123");
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        return Ok(());
    }

    // 6. Mock Cloud Drive CDN supporting HTTP 206 Byte-Range & recording leaked headers
    if path == "/cdn/dune2.mkv" || path == "/cdn/openlist_ep1.mkv" {
        if headers.contains_key("x-emby-authorization") || headers.contains_key("authorization") {
            *state.cdn_received_emby_auth.write() = true;
        }
        if let Some(refr) = headers.get("referer") {
            *state.cdn_received_custom_referer.write() = Some(refr.clone());
        }
        let total = MOCK_VIDEO_BYTES.len();
        if let Some(r_hdr) = headers.get("range") {
            if let Some((s, e)) = lumina_core::proxy::parse_http_byte_range(r_hdr, total as u64) {
                let slice = &MOCK_VIDEO_BYTES[s as usize..=e as usize];
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {s}-{e}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(slice).await;
                return Ok(());
            }
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
        );
        let _ = sock.write_all(head.as_bytes()).await;
        let _ = sock.write_all(MOCK_VIDEO_BYTES).await;
        return Ok(());
    }

    // 7. Native OpenList / Alist API v3 (`/api/auth/login`, `/api/fs/list`, `/api/fs/get`)
    if path == "/api/auth/login" && method == "POST" {
        return write_json(
            sock,
            200,
            &serde_json::json!({
                "code": 200,
                "message": "success",
                "data": { "token": "openlist_jwt_tok_2027" }
            }),
        )
        .await;
    }

    if path == "/api/fs/list" && method == "POST" {
        if headers.get("authorization").map(String::as_str) != Some("openlist_jwt_tok_2027") {
            return write_json(
                sock,
                200,
                &serde_json::json!({ "code": 401, "message": "unauthorized" }),
            )
            .await;
        }
        let req_json: serde_json::Value = serde_json::from_str(&body_str).unwrap_or_default();
        let dir_p = req_json["path"].as_str().unwrap_or("/");
        let content = if dir_p == "/Shows" {
            serde_json::json!([
                { "name": "Severance", "size": 0, "is_dir": true, "thumb": "" }
            ])
        } else {
            serde_json::json!([
                {
                    "name": "Severance.2022.S02E01.2160p.DoVi.mkv",
                    "size": 5_368_709_120u64,
                    "is_dir": false,
                    "thumb": ""
                }
            ])
        };
        return write_json(
            sock,
            200,
            &serde_json::json!({
                "code": 200,
                "message": "success",
                "data": { "content": content }
            }),
        )
        .await;
    }

    if path == "/api/fs/get" && method == "POST" {
        let cdn_url = format!("http://localhost:{port}/cdn/openlist_ep1.mkv");
        return write_json(
            sock,
            200,
            &serde_json::json!({
                "code": 200,
                "message": "success",
                "data": {
                    "raw_url": cdn_url,
                    "header": {
                        "Referer": ["https://pan.quark.cn/"]
                    }
                }
            }),
        )
        .await;
    }

    // 8. WebDAV E2EE Cloud Sync Blob Endpoint (`PUT` & `GET`)
    if path == "/sync/lumina_sync_v1.enc.json" {
        if method == "PUT" {
            *state.sync_blob.write() = Some(body_str.into_owned());
            let _ = sock
                .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        } else if method == "GET" {
            let saved_opt = { state.sync_blob.read().clone() };
            if let Some(saved) = saved_opt {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    saved.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(saved.as_bytes()).await;
                return Ok(());
            }
        }
    }

    let _ = sock
        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await;
    Ok(())
}

async fn write_json(
    sock: &mut TcpStream,
    code: u16,
    val: &serde_json::Value,
) -> Result<(), String> {
    let body = serde_json::to_vec(val).unwrap();
    let head = format!(
        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    sock.write_all(&body).await.map_err(|e| e.to_string())
}

#[tokio::test]
async fn test_e2e_emby_302_proxy_openlist_v3_and_family_e2ee_sync() {
    let (port, mock_state) = spawn_mock_media_ecosystem().await;
    let tmp_root = std::env::temp_dir().join(format!("lumina_e2e_{}", Uuid::new_v4()));

    // Device A (Admin Desktop / Phone configuring servers, OpenList v3 & family content filter)
    let vault_a: Arc<dyn SecretVault> = Arc::new(TestVault("devA"));
    let storage_a = Arc::new(StorageManager::with_vault(
        tmp_root.join("devA_data"),
        tmp_root.join("devA_cache"),
        vault_a.clone(),
    ));
    let spawner = Arc::new(TokioHandleSpawner(tokio::runtime::Handle::current()));
    let proxy_a = ProxyManager::new("direct".to_string(), String::new(), spawner.clone());
    let emby_a = Arc::new(EmbyClient::with_storage(proxy_a.clone(), storage_a.clone()));
    let iptv_a = IptvManager::new(storage_a.clone(), proxy_a.clone(), emby_a.clone());
    let sources_a = ExternalSourceManager::new(storage_a.clone(), proxy_a.clone());
    let sync_a = CloudSyncService::with_managers(
        storage_a.clone(),
        proxy_a.clone(),
        Some(iptv_a.clone()),
        Some(sources_a.clone()),
    );

    let enc_tok = storage_a.seal_secret("emby_secret_tok_999").unwrap();
    let srv_profile = EmbyServerProfile {
        id: "srv_home".to_string(),
        name: "Home Emby".to_string(),
        server_system_name: Some("Lumina Mock Emby".to_string()),
        server_type: "emby".to_string(),
        routes: vec![ServerRoute {
            id: "r1".to_string(),
            label: "LAN".to_string(),
            url: format!("http://127.0.0.1:{port}"),
            last_ping_ms: Some(2),
        }],
        active_route_id: "r1".to_string(),
        username: "admin".to_string(),
        user_id: "u1".to_string(),
        encrypted_token: enc_tok,
        identity: ClientIdentityConfig::default(),
        vault_override: Some(VaultHandle(vault_a.clone())),
    };
    let srv = storage_a.upsert_server_profile(srv_profile);

    // Enable Family / Parent Content Filter hiding `lib_private`, blocking `"恐怖"`, and blocking adult ratings
    {
        let mut cfg = storage_a.config.write();
        cfg.settings.content_filter.enabled = true;
        cfg.settings.content_filter.default_enabled_on_sync = true;
        cfg.settings.content_filter.hide_adult_content = true;
        cfg.settings.content_filter.hidden_library_ids = vec!["lib_private".to_string()];
        cfg.settings.content_filter.blocked_categories = vec!["恐怖".to_string()];
        cfg.settings.content_filter.pin_code = Some("2468".to_string());
    }
    storage_a.save();

    let dev_id = storage_a.device_id();

    // Verify Genre list strips blocked `"恐怖"`
    let visible_genres = emby_a
        .get_library_genres(&srv, &dev_id, Some("lib_movies"))
        .await
        .expect("genres ok");
    assert_eq!(visible_genres, vec!["科幻".to_string()]);

    // Verify Multi-Dimensional Filter (`4k` + `dovi`) + Empty-Page Lookahead advances past Page 0's 2 filtered items!
    let page = emby_a
        .query_items(
            &srv,
            &dev_id,
            &LibraryQueryParams {
                parent_id: Some("lib_movies".to_string()),
                resolution: Some("4k".to_string()),
                video_range: Some("dovi".to_string()),
                limit: 2,
                ..Default::default()
            },
        )
        .await
        .expect("paged query ok");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, "mov_dune2");

    // Verify DirectPlay + 302 Cross-Domain Cloud CDN Redirect strips Emby auth & serves HTTP 206 Byte-Ranges!
    let resolved = emby_a
        .resolve_direct_playback(&srv, &dev_id, "mov_dune2", None, false)
        .await
        .expect("resolve direct play ok");
    let relay_url = proxy_a.register_authenticated_stream(
        resolved.direct_stream_url,
        resolved.user_agent,
        resolved.stream_auth_header,
        Some("mkv"),
    );

    let range_resp = reqwest::Client::new()
        .get(&relay_url)
        .header(RANGE, "bytes=10-19")
        .send()
        .await
        .expect("relay range request");
    assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
    let range_bytes = range_resp.bytes().await.unwrap();
    assert_eq!(&range_bytes[..], &MOCK_VIDEO_BYTES[10..=19]);
    assert!(
        !*mock_state.cdn_received_emby_auth.read(),
        "Emby Authorization header MUST be stripped on cross-domain 302 redirect to Cloud CDN"
    );

    // Verify Native OpenList / Alist API v3 mount -> JSON scan -> /api/fs/get 302 CDN + Custom Referer header!
    let ext_payload = sources_a
        .add_and_scan_source(
            "Xiaoya OpenList".to_string(),
            "openlist".to_string(),
            format!("http://127.0.0.1:{port}/Shows"),
            Some("alist_user".to_string()),
            Some("alist_pass".to_string()),
        )
        .await
        .expect("OpenList v3 scan succeeds");
    assert_eq!(ext_payload.groups.len(), 1);
    assert_eq!(ext_payload.groups[0].clean_query_title, "Severance");
    assert_eq!(ext_payload.groups[0].media_type, "tv");

    let resolved_ext = sources_a
        .resolve_external_playback(&ext_payload.groups[0].id, None)
        .await
        .expect("OpenList v3 playback resolve succeeds");
    let openlist_resp = reqwest::Client::new()
        .get(&resolved_ext.playback_url_or_path)
        .header(RANGE, "bytes=0-9")
        .send()
        .await
        .expect("OpenList relay range request");
    assert_eq!(openlist_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(&openlist_resp.bytes().await.unwrap()[..], &MOCK_VIDEO_BYTES[0..=9]);
    assert_eq!(
        mock_state.cdn_received_custom_referer.read().as_deref(),
        Some("https://pan.quark.cn/"),
        "OpenList /api/fs/get custom Referer header must be forwarded to upstream cloud CDN"
    );

    // Verify E2EE ChaCha20-Poly1305 Cloud Sync Push from Device A -> Pull onto fresh Device B (Parents' TV)!
    {
        let mut cfg = storage_a.config.write();
        cfg.settings.cloud_sync.enabled = true;
        cfg.settings.cloud_sync.provider = "webdav".to_string();
        cfg.settings.cloud_sync.endpoint = format!("http://127.0.0.1:{port}/sync/");
        cfg.settings.cloud_sync.passphrase = Some("family_e2ee_key_2027".to_string());
    }
    sync_a.push_snapshot().await.expect("E2EE cloud push ok");
    let raw_cipher = mock_state.sync_blob.read().clone().expect("sync blob uploaded");
    assert!(
        !raw_cipher.contains("emby_secret_tok_999") && !raw_cipher.contains("alist_pass"),
        "Cloud sync envelope must NEVER expose plaintext tokens or passwords"
    );

    let vault_b: Arc<dyn SecretVault> = Arc::new(TestVault("devB_tv"));
    let storage_b = Arc::new(StorageManager::with_vault(
        tmp_root.join("devB_data"),
        tmp_root.join("devB_cache"),
        vault_b,
    ));
    let proxy_b = ProxyManager::new("direct".to_string(), String::new(), spawner);
    let emby_b = Arc::new(EmbyClient::with_storage(proxy_b.clone(), storage_b.clone()));
    let iptv_b = IptvManager::new(storage_b.clone(), proxy_b.clone(), emby_b.clone());
    let sources_b = ExternalSourceManager::new(storage_b.clone(), proxy_b.clone());
    let sync_b = CloudSyncService::with_managers(
        storage_b.clone(),
        proxy_b.clone(),
        Some(iptv_b),
        Some(sources_b.clone()),
    );
    {
        let mut cfg_b = storage_b.config.write();
        cfg_b.settings.cloud_sync.enabled = true;
        cfg_b.settings.cloud_sync.provider = "webdav".to_string();
        cfg_b.settings.cloud_sync.endpoint = format!("http://127.0.0.1:{port}/sync/");
        cfg_b.settings.cloud_sync.passphrase = Some("family_e2ee_key_2027".to_string());
        cfg_b.settings.cloud_sync.auto_sync_on_startup = true;
    }

    let pull_out = sync_b
        .maybe_auto_pull_on_startup()
        .await
        .expect("Startup auto-pull on Device B succeeds");
    assert_eq!(pull_out.servers_merged, 1);
    assert_eq!(pull_out.sources_merged, 1);

    // Fresh Device B must automatically enable Family Content Filter (`default_enabled_on_sync = true`)
    // without inheriting Device A's local PIN!
    let cf_b = storage_b.config.read().settings.content_filter.clone();
    assert!(cf_b.enabled, "Fresh TV device must auto-enable family filter on sync");
    assert!(!cf_b.has_pin(), "Device-local PIN must not leak across devices");
    assert_eq!(sources_b.get_payload().groups.len(), 1);

    let _ = std::fs::remove_dir_all(&tmp_root);
}
