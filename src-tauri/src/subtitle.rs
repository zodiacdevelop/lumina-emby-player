use crate::proxy::ProxyManager;
use crate::storage::{EmbyServerProfile, PlayerSettings};
use futures_util::StreamExt;
use reqwest::header::{CONTENT_TYPE, RANGE, USER_AGENT};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs;

const OS_HASH_CHUNK_SIZE: usize = 65536; // 64 KB head + 64 KB tail

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSubtitleCandidate {
    pub id: String,
    /// "emby_remote" | "opensubtitles" | "assrt"
    pub source: String,
    pub name: String,
    pub language: String,
    pub format: String,
    pub download_url: Option<String>,
    pub score: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EmbyRemoteSubtitleInfo {
    id: Option<String>,
    name: Option<String>,
    format: Option<String>,
    three_letter_i_s_o_language_name: Option<String>,
    provider_name: Option<String>,
    community_rating: Option<f64>,
}

pub struct SubtitleService {
    proxy: Arc<ProxyManager>,
}

impl SubtitleService {
    pub fn new(proxy: Arc<ProxyManager>) -> Self {
        Self { proxy }
    }

    fn http(&self) -> &reqwest::Client {
        self.proxy.api_client()
    }

    /// Downloads an Emby/Jellyfin-hosted external subtitle into local cache
    pub async fn fetch_emby_external_subtitle(
        &self,
        server: &EmbyServerProfile,
        item_id: &str,
        media_source_id: &str,
        stream_index: i64,
        codec: &str,
        sub_cache_dir: &Path,
    ) -> Result<PathBuf, String> {
        let token = server.access_token()?;
        let (_, _, _, ua) = server.identity.resolve();
        let ext = normalize_sub_ext(codec);
        let file_name = format!(
            "emby_{}_{}_{}_{}.{}",
            server.id, item_id, media_source_id, stream_index, ext
        );
        let dest = sub_cache_dir.join(file_name);
        if dest.exists() {
            return Ok(dest);
        }

        let base = server.active_url();
        let prefix = server.api_prefix();
        let url = format!(
            "{base}{prefix}/Videos/{item_id}/{media_source_id}/Subtitles/{stream_index}/Stream.{ext}?api_key={token}"
        );

        let bytes = read_bounded_bytes(
            self.http()
                .get(&url)
                .header(USER_AGENT, &ua)
                .header("X-Emby-Token", &token)
                .header("X-MediaBrowser-Token", &token),
            25 * 1024 * 1024,
        )
        .await
        .map_err(|e| format!("下载外挂字幕失败: {e}"))?;

        fs::write(&dest, &bytes)
            .await
            .map_err(|e| format!("保存字幕缓存失败: {e}"))?;
        Ok(dest)
    }

    /// Searches Emby/Jellyfin Remote Subtitles API, OpenSubtitles REST API v1 (64KB MovieHash + query), and Assrt v1
    pub async fn search_online_subtitles(
        &self,
        server: Option<&EmbyServerProfile>,
        item_id: &str,
        title: &str,
        stream_url: Option<&str>,
        file_size: Option<u64>,
        settings: &PlayerSettings,
    ) -> Result<Vec<OnlineSubtitleCandidate>, String> {
        let mut results = Vec::new();
        let ua = server
            .map(|s| s.identity.resolve().3)
            .unwrap_or_else(|| concat!("LuminaPlayer v", env!("CARGO_PKG_VERSION")).to_string());

        // 1. Emby / Jellyfin Server Remote Subtitle Search (chi)
        if let Some(srv) = server {
            if let Ok(token) = srv.access_token() {
                let base = srv.active_url();
                let prefix = srv.api_prefix();
                let label_prefix = if srv.server_type.eq_ignore_ascii_case("jellyfin") {
                    "Jellyfin"
                } else {
                    "Emby"
                };
                let emby_remote_url = format!(
                    "{base}{prefix}/Items/{item_id}/RemoteSearch/Subtitles/chi?api_key={token}"
                );
                if let Ok(resp) = self
                    .http()
                    .get(&emby_remote_url)
                    .header(USER_AGENT, &ua)
                    .header("X-Emby-Token", &token)
                    .header("X-MediaBrowser-Token", &token)
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(list) = resp.json::<Vec<EmbyRemoteSubtitleInfo>>().await {
                            for item in list.into_iter().take(12) {
                                if let Some(sub_id) = item.id {
                                    results.push(OnlineSubtitleCandidate {
                                        id: sub_id,
                                        source: "emby_remote".to_string(),
                                        name: format!(
                                            "[{label_prefix} {}] {}",
                                            item.provider_name
                                                .unwrap_or_else(|| "远程".to_string()),
                                            item.name.unwrap_or_else(|| title.to_string())
                                        ),
                                        language: item
                                            .three_letter_i_s_o_language_name
                                            .unwrap_or_else(|| "chi".to_string()),
                                        format: item.format.unwrap_or_else(|| "srt".to_string()),
                                        download_url: None,
                                        score: item.community_rating,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Modern OpenSubtitles.com REST API v1 (64-bit MovieHash + Keyword Search)
        if let Some(os_key) = settings
            .opensubtitles_api_key
            .as_deref()
            .map(|k| k.trim())
            .filter(|k| k.len() >= 12)
        {
            let movie_hash_opt = match stream_url {
                Some(s_url) if s_url.starts_with("http://") || s_url.starts_with("https://") => {
                    if let Some(total_len) = file_size.filter(|&l| l >= 131072) {
                        compute_stream_opensubtitles_hash(self.http(), s_url, &ua, total_len)
                            .await
                            .ok()
                    } else {
                        None
                    }
                }
                Some(local_path) => compute_local_opensubtitles_hash(local_path).await.ok(),
                None => None,
            };

            let mut query_params: Vec<(&str, String)> = vec![
                ("languages", "zh-cn,zh-tw,en".to_string()),
                ("query", title.to_string()),
            ];
            if let Some(ref mh) = movie_hash_opt {
                query_params.push(("moviehash", mh.clone()));
            }

            if let Ok(resp) = self
                .http()
                .get("https://api.opensubtitles.com/api/v1/subtitles")
                .header("Api-Key", os_key)
                .header(
                    USER_AGENT,
                    concat!("LuminaPlayer v", env!("CARGO_PKG_VERSION")),
                )
                .query(&query_params)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(data_arr) = val.get("data").and_then(|d| d.as_array()) {
                            for entry in data_arr.iter().take(12) {
                                let Some(attrs) = entry.get("attributes") else {
                                    continue;
                                };
                                let Some(file_obj) = attrs
                                    .get("files")
                                    .and_then(|f| f.as_array())
                                    .and_then(|a| a.first())
                                else {
                                    continue;
                                };
                                let Some(file_id) = file_obj.get("file_id").and_then(|v| v.as_i64())
                                else {
                                    continue;
                                };
                                let release_name = attrs
                                    .get("release")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty())
                                    .or_else(|| file_obj.get("file_name").and_then(|v| v.as_str()))
                                    .unwrap_or(title);
                                let lang = attrs
                                    .get("language")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("zh-cn")
                                    .to_string();
                                let hash_matched = attrs
                                    .get("moviehash_match")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false);
                                let prefix = if hash_matched {
                                    "[OpenSubtitles 哈希匹配]"
                                } else {
                                    "[OpenSubtitles]"
                                };
                                let ext = file_obj
                                    .get("file_name")
                                    .and_then(|v| v.as_str())
                                    .and_then(|n| n.rsplit('.').next())
                                    .unwrap_or("srt")
                                    .to_lowercase();

                                results.push(OnlineSubtitleCandidate {
                                    id: file_id.to_string(),
                                    source: "opensubtitles".to_string(),
                                    name: format!("{prefix} {release_name} ({lang})"),
                                    language: lang,
                                    format: ext,
                                    download_url: None,
                                    score: attrs.get("ratings").and_then(|v| v.as_f64()),
                                });
                            }
                        }
                    }
                }
            }
        }

        // 3. Assrt (射手网伪) Keyword Search if user configured token
        if let Some(tok) = settings
            .assrt_api_token
            .as_deref()
            .map(|t| t.trim())
            .filter(|t| t.len() >= 16)
        {
            if let Ok(resp) = self
                .http()
                .get("https://api.assrt.net/v1/sub/search")
                .query(&[
                    ("token", tok),
                    ("q", title),
                    ("cnt", "10"),
                    ("no_muxer", "1"),
                ])
                .send()
                .await
            {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    if let Some(subs) = val
                        .get("sub")
                        .and_then(|s| s.get("subs"))
                        .and_then(|arr| arr.as_array())
                    {
                        for s in subs {
                            let id_num = s.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                            if id_num > 0 {
                                let native_name = s
                                    .get("native_name")
                                    .and_then(|v| v.as_str())
                                    .filter(|x| !x.is_empty())
                                    .or_else(|| s.get("videoname").and_then(|v| v.as_str()))
                                    .unwrap_or(title);
                                let subtype = s
                                    .get("subtype")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("ASS");
                                results.push(OnlineSubtitleCandidate {
                                    id: id_num.to_string(),
                                    source: "assrt".to_string(),
                                    name: format!("[Assrt] {native_name}"),
                                    language: "zh".to_string(),
                                    format: subtype.to_lowercase(),
                                    download_url: None,
                                    score: None,
                                });
                            }
                        }
                    }
                }
            }
        }

        Ok(results)
    }

    pub async fn download_online_subtitle(
        &self,
        server: Option<&EmbyServerProfile>,
        candidate: &OnlineSubtitleCandidate,
        settings: &PlayerSettings,
        sub_cache_dir: &Path,
    ) -> Result<PathBuf, String> {
        let ext = normalize_sub_ext(&candidate.format);
        let safe_id: String = candidate
            .id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dest = sub_cache_dir.join(format!("online_{}_{}.{}", candidate.source, safe_id, ext));
        if dest.exists() {
            return Ok(dest);
        }

        match candidate.source.as_str() {
            "emby_remote" => {
                let srv =
                    server.ok_or_else(|| "当前未连接媒体服，无法拉取服务端字幕".to_string())?;
                let token = srv.access_token()?;
                let (_, _, _, ua) = srv.identity.resolve();
                let base = srv.active_url();
                let prefix = srv.api_prefix();
                let url = format!(
                    "{base}{prefix}/Providers/Subtitles/Subtitles/{}?api_key={token}",
                    candidate.id
                );
                let bytes = read_bounded_bytes(
                    self.http()
                        .get(&url)
                        .header(USER_AGENT, &ua)
                        .header("X-Emby-Token", &token)
                        .header("X-MediaBrowser-Token", &token),
                    20 * 1024 * 1024,
                )
                .await
                .map_err(|e| format!("获取服务端远程字幕失败: {e}"))?;
                fs::write(&dest, &bytes).await.map_err(|e| e.to_string())?;
                Ok(dest)
            }
            "opensubtitles" => {
                let os_key = settings
                    .opensubtitles_api_key
                    .as_deref()
                    .map(|k| k.trim())
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| "请在设置中填写 OpenSubtitles API Key".to_string())?;
                let file_id = candidate
                    .id
                    .parse::<i64>()
                    .map_err(|_| "无效的 OpenSubtitles File ID".to_string())?;

                let dl_info = self
                    .http()
                    .post("https://api.opensubtitles.com/api/v1/download")
                    .header("Api-Key", os_key)
                    .header(
                        USER_AGENT,
                        concat!("LuminaPlayer v", env!("CARGO_PKG_VERSION")),
                    )
                    .header(CONTENT_TYPE, "application/json")
                    .json(&serde_json::json!({ "file_id": file_id }))
                    .send()
                    .await
                    .map_err(|e| format!("请求 OpenSubtitles 下载令牌失败: {e}"))?
                    .json::<serde_json::Value>()
                    .await
                    .map_err(|e| e.to_string())?;

                let dl_url = dl_info
                    .get("link")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "OpenSubtitles 未返回下载链接（可能已达免费额度上限）".to_string())?;

                let bytes = read_bounded_bytes(self.http().get(dl_url), 15 * 1024 * 1024).await?;
                fs::write(&dest, &bytes).await.map_err(|e| e.to_string())?;
                Ok(dest)
            }
            "assrt" => {
                let tok = settings
                    .assrt_api_token
                    .as_deref()
                    .map(|t| t.trim())
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| "请在设置中填写 Assrt API Token".to_string())?;
                let detail = self
                    .http()
                    .get("https://api.assrt.net/v1/sub/detail")
                    .query(&[("token", tok), ("id", candidate.id.as_str())])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .json::<serde_json::Value>()
                    .await
                    .map_err(|e| e.to_string())?;

                let dl_url = detail
                    .get("sub")
                    .and_then(|s| s.get("subs"))
                    .and_then(|arr| arr.get(0))
                    .and_then(|item| {
                        item.get("filelist")
                            .and_then(|fl| fl.as_array())
                            .and_then(|arr| {
                                arr.iter().find_map(|f| {
                                    let fnm = f.get("f")?.as_str()?.to_lowercase();
                                    if fnm.ends_with(".ass")
                                        || fnm.ends_with(".ssa")
                                        || fnm.ends_with(".srt")
                                    {
                                        f.get("url")?.as_str()
                                    } else {
                                        None
                                    }
                                })
                            })
                            .or_else(|| item.get("url").and_then(|u| u.as_str()))
                    })
                    .ok_or_else(|| "未找到可直接挂载的 ASS/SRT 字幕文件链接".to_string())?;

                let bytes = read_bounded_bytes(self.http().get(dl_url), 20 * 1024 * 1024).await?;
                fs::write(&dest, &bytes).await.map_err(|e| e.to_string())?;
                Ok(dest)
            }
            _ => Err("未知的字幕源类型".to_string()),
        }
    }
}

fn normalize_sub_ext(codec: &str) -> &'static str {
    let lower = codec.to_lowercase();
    if lower.contains("ass") {
        "ass"
    } else if lower.contains("ssa") {
        "ssa"
    } else if lower.contains("vtt") {
        "vtt"
    } else if lower.contains("pgs") || lower.contains("sup") {
        "sup"
    } else {
        "srt"
    }
}

/// Strictly validates `206 Partial Content` AND caps streaming read to `exact_len` bytes
/// so a misbehaving server returning `200 OK` with a 50 GB movie NEVER triggers OOM!
async fn fetch_strict_partial_range(
    http: &reqwest::Client,
    url: &str,
    ua: &str,
    start: u64,
    exact_len: usize,
) -> Result<Vec<u8>, String> {
    let end = start + (exact_len as u64) - 1;
    let resp = http
        .get(url)
        .header(USER_AGENT, ua)
        .header(RANGE, format!("bytes={start}-{end}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if resp.status() != StatusCode::PARTIAL_CONTENT {
        return Err(format!(
            "Upstream ignored Range (expected 206, got {})",
            resp.status()
        ));
    }

    let mut out = Vec::with_capacity(exact_len);
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| e.to_string())?;
        let need = exact_len - out.len();
        if chunk.len() >= need {
            out.extend_from_slice(&chunk[..need]);
            break;
        } else {
            out.extend_from_slice(&chunk);
        }
    }

    if out.len() != exact_len {
        return Err("Incomplete Range slice".to_string());
    }
    Ok(out)
}

async fn read_bounded_bytes(
    req: reqwest::RequestBuilder,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| e.to_string())?;
        if out.len() + chunk.len() > max_bytes {
            return Err("Response exceeded maximum safe size".to_string());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn fold_u64_le_words(acc: u64, buf: &[u8]) -> u64 {
    let mut sum = acc;
    for word in buf.chunks_exact(8) {
        if let Ok(arr) = word.try_into() {
            sum = sum.wrapping_add(u64::from_le_bytes(arr));
        }
    }
    sum
}

async fn compute_stream_opensubtitles_hash(
    http: &reqwest::Client,
    url: &str,
    ua: &str,
    total_len: u64,
) -> Result<String, String> {
    if total_len < (OS_HASH_CHUNK_SIZE as u64) * 2 {
        return Err("Stream too small".to_string());
    }
    let head = fetch_strict_partial_range(http, url, ua, 0, OS_HASH_CHUNK_SIZE).await?;
    let tail = fetch_strict_partial_range(
        http,
        url,
        ua,
        total_len - (OS_HASH_CHUNK_SIZE as u64),
        OS_HASH_CHUNK_SIZE,
    )
    .await?;

    let mut hash = total_len;
    hash = fold_u64_le_words(hash, &head);
    hash = fold_u64_le_words(hash, &tail);
    Ok(format!("{hash:016x}"))
}

async fn compute_local_opensubtitles_hash(file_path: &str) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = fs::File::open(file_path).await.map_err(|e| e.to_string())?;
    let total_len = file.metadata().await.map_err(|e| e.to_string())?.len();
    if total_len < (OS_HASH_CHUNK_SIZE as u64) * 2 {
        return Err("File too small".to_string());
    }

    let mut head = vec![0u8; OS_HASH_CHUNK_SIZE];
    file.read_exact(&mut head)
        .await
        .map_err(|e| e.to_string())?;

    let mut tail = vec![0u8; OS_HASH_CHUNK_SIZE];
    file.seek(std::io::SeekFrom::Start(
        total_len - (OS_HASH_CHUNK_SIZE as u64),
    ))
    .await
    .map_err(|e| e.to_string())?;
    file.read_exact(&mut tail)
        .await
        .map_err(|e| e.to_string())?;

    let mut hash = total_len;
    hash = fold_u64_le_words(hash, &head);
    hash = fold_u64_le_words(hash, &tail);
    Ok(format!("{hash:016x}"))
}
