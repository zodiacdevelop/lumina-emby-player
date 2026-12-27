use crate::proxy::ProxyManager;
use crate::storage::EmbyServerProfile;
use md5::{Digest, Md5};
use reqwest::header::{RANGE, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSubtitleCandidate {
    pub id: String,
    /// "emby_remote" | "shooter_hash" | "assrt"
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

#[derive(Deserialize)]
struct ShooterSubItem {
    #[serde(rename = "Desc")]
    desc: Option<String>,
    #[serde(rename = "Delay")]
    _delay: Option<i64>,
    #[serde(rename = "Files", default)]
    files: Vec<ShooterSubFile>,
}

#[derive(Deserialize)]
struct ShooterSubFile {
    #[serde(rename = "Ext")]
    ext: Option<String>,
    #[serde(rename = "Link")]
    link: Option<String>,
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

    /// Downloads an Emby-hosted external subtitle with proper X-Emby-Token and whitelisted User-Agent
    /// into local subtitle cache so libmpv can load it cleanly even across 302 cross-domain video streams.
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

        let resp = self
            .http()
            .get(&url)
            .header(USER_AGENT, &ua)
            .header("X-Emby-Token", &token)
            .header("X-MediaBrowser-Token", &token)
            .send()
            .await
            .map_err(|e| format!("下载外挂字幕失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("外挂字幕接口返回 HTTP {}", resp.status()));
        }

        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        fs::write(&dest, &bytes)
            .await
            .map_err(|e| format!("保存字幕缓存失败: {e}"))?;
        Ok(dest)
    }

    /// Searches Emby/Jellyfin Remote Subtitles API (when attached to a server), zero-config Shooter 4-chunk stream/file hash API, and Assrt
    pub async fn search_online_subtitles(
        &self,
        server: Option<&EmbyServerProfile>,
        item_id: &str,
        title: &str,
        stream_url: Option<&str>,
        file_size: Option<u64>,
        assrt_token: Option<&str>,
    ) -> Result<Vec<OnlineSubtitleCandidate>, String> {
        let mut results = Vec::new();
        let ua = server
            .map(|s| s.identity.resolve().3)
            .unwrap_or_else(|| "LuminaPlayer/0.2.0 (Windows NT 10.0; Win64; x64)".to_string());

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

        // 2. Zero-config Shooter 4-point 4KB Stream / Local File Hash Match (only 16KB total traffic!)
        if let Some(s_url) = stream_url {
            let hash_opt = if s_url.starts_with("http://") || s_url.starts_with("https://") {
                if let Some(total_len) = file_size.filter(|&l| l > 65536) {
                    compute_shooter_hash(self.http(), s_url, &ua, total_len)
                        .await
                        .ok()
                } else {
                    None
                }
            } else {
                compute_local_file_shooter_hash(s_url).await.ok()
            };

            if let Some(filehash) = hash_opt {
                if let Ok(resp) = self
                    .http()
                    .post("https://www.shooter.cn/api/subapi.php")
                    .form(&[
                        ("filehash", filehash.as_str()),
                        ("pathinfo", title),
                        ("format", "json"),
                        ("lang", "Chn"),
                    ])
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(items) = resp.json::<Vec<ShooterSubItem>>().await {
                            for (idx, item) in items.into_iter().enumerate() {
                                for (f_idx, f) in item.files.into_iter().enumerate() {
                                    if let Some(link) = f.link {
                                        let ext = f.ext.unwrap_or_else(|| "ass".to_string());
                                        results.push(OnlineSubtitleCandidate {
                                            id: format!("shooter_{idx}_{f_idx}"),
                                            source: "shooter_hash".to_string(),
                                            name: format!(
                                                "[哈希精准匹配] {} ({})",
                                                item.desc
                                                    .clone()
                                                    .filter(|d| !d.is_empty())
                                                    .unwrap_or_else(|| format!(
                                                        "{title} 中文字幕 #{}",
                                                        idx + 1
                                                    )),
                                                ext.to_uppercase()
                                            ),
                                            language: "zh-CN".to_string(),
                                            format: ext,
                                            download_url: Some(link),
                                            score: None,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. Optional Assrt (射手伪) Keyword Search if user configured token
        if let Some(tok) = assrt_token.filter(|t| t.trim().len() >= 16) {
            if let Ok(resp) = self
                .http()
                .get("https://api.assrt.net/v1/sub/search")
                .query(&[("token", tok.trim()), ("q", title), ("cnt", "10"), ("no_muxer", "1")])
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
                                    name: format!("[射手网] {native_name}"),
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
        assrt_token: Option<&str>,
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
            "shooter_hash" => {
                let url = candidate
                    .download_url
                    .as_deref()
                    .ok_or_else(|| "缺少字幕下载链接".to_string())?;
                let bytes = self
                    .http()
                    .get(url)
                    .send()
                    .await
                    .map_err(|e| format!("下载匹配字幕失败: {e}"))?
                    .bytes()
                    .await
                    .map_err(|e| e.to_string())?;
                fs::write(&dest, &bytes).await.map_err(|e| e.to_string())?;
                Ok(dest)
            }
            "emby_remote" => {
                let srv = server.ok_or_else(|| "当前未连接媒体服，无法拉取服务端字幕".to_string())?;
                let token = srv.access_token()?;
                let (_, _, _, ua) = srv.identity.resolve();
                let base = srv.active_url();
                let prefix = srv.api_prefix();
                let url = format!(
                    "{base}{prefix}/Providers/Subtitles/Subtitles/{}?api_key={token}",
                    candidate.id
                );
                let bytes = self
                    .http()
                    .get(&url)
                    .header(USER_AGENT, &ua)
                    .header("X-Emby-Token", &token)
                    .header("X-MediaBrowser-Token", &token)
                    .send()
                    .await
                    .map_err(|e| format!("获取服务端远程字幕失败: {e}"))?
                    .bytes()
                    .await
                    .map_err(|e| e.to_string())?;
                fs::write(&dest, &bytes).await.map_err(|e| e.to_string())?;
                Ok(dest)
            }
            "assrt" => {
                let tok = assrt_token
                    .filter(|t| !t.trim().is_empty())
                    .ok_or_else(|| "请在设置中填写 Assrt API Token".to_string())?;
                let detail = self
                    .http()
                    .get("https://api.assrt.net/v1/sub/detail")
                    .query(&[("token", tok.trim()), ("id", candidate.id.as_str())])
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

                let bytes = self
                    .http()
                    .get(dl_url)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .bytes()
                    .await
                    .map_err(|e| e.to_string())?;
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

async fn compute_shooter_hash(
    http: &reqwest::Client,
    url: &str,
    ua: &str,
    total_len: u64,
) -> Result<String, String> {
    let offsets = [
        4096u64,
        total_len / 3 * 2,
        total_len / 3,
        total_len.saturating_sub(8192),
    ];
    let mut hashes = Vec::with_capacity(4);
    for off in offsets {
        let end = (off + 4095).min(total_len.saturating_sub(1));
        let resp = http
            .get(url)
            .header(USER_AGENT, ua)
            .header(RANGE, format!("bytes={off}-{end}"))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err("Stream does not support HTTP Range".to_string());
        }
        let chunk = resp.bytes().await.map_err(|e| e.to_string())?;
        let slice = if chunk.len() > 4096 {
            &chunk[..4096]
        } else {
            &chunk[..]
        };
        let mut md5 = Md5::new();
        md5.update(slice);
        hashes.push(hex::encode(md5.finalize()));
    }
    Ok(hashes.join(";"))
}

async fn compute_local_file_shooter_hash(file_path: &str) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = fs::File::open(file_path).await.map_err(|e| e.to_string())?;
    let total_len = file.metadata().await.map_err(|e| e.to_string())?.len();
    if total_len <= 65536 {
        return Err("File too small for Shooter hash".to_string());
    }
    let offsets = [
        4096u64,
        total_len / 3 * 2,
        total_len / 3,
        total_len.saturating_sub(8192),
    ];
    let mut hashes = Vec::with_capacity(4);
    let mut buf = [0u8; 4096];
    for off in offsets {
        file.seek(std::io::SeekFrom::Start(off))
            .await
            .map_err(|e| e.to_string())?;
        let mut read_n = 0usize;
        while read_n < 4096 {
            let n = file
                .read(&mut buf[read_n..])
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            read_n += n;
        }
        let mut md5 = Md5::new();
        md5.update(&buf[..read_n]);
        hashes.push(hex::encode(md5.finalize()));
    }
    Ok(hashes.join(";"))
}
