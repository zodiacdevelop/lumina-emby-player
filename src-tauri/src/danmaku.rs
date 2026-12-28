use crate::proxy::ProxyManager;
use crate::storage::PlayerSettings;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures_util::StreamExt;
use md5::{Digest as Md5DigestTrait, Md5};
use reqwest::header::{HeaderMap, HeaderValue, RANGE, USER_AGENT};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest as Sha256DigestTrait, Sha256};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const HASH_SLICE_BYTES: usize = 16 * 1024 * 1024; // 16 MB

#[derive(Debug, Clone)]
pub struct DanmakuEndpointAuth {
    pub base_url: String,
    pub app_id: Option<String>,
    pub app_secret: Option<String>,
}

impl DanmakuEndpointAuth {
    pub fn from_settings(s: &PlayerSettings) -> Self {
        let base = s.danmaku_api_base_url.trim().trim_end_matches('/').to_string();
        Self {
            base_url: if base.is_empty() {
                "https://api.dandanplay.net".to_string()
            } else {
                base
            },
            app_id: s
                .danmaku_app_id
                .clone()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            app_secret: s
                .danmaku_app_secret
                .clone()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
        }
    }

    /// Generates official DandanPlay OpenAPI v2 SHA-256 signature headers when AppId + AppSecret are configured:
    /// `X-Signature = Base64(SHA256(AppId + Timestamp + Path + AppSecret))`
    fn sign_headers(&self, api_path: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let (Some(app_id), Some(secret)) = (&self.app_id, &self.app_secret) {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string();
            let payload = format!("{app_id}{ts}{api_path}{secret}");
            let sig = BASE64.encode(<Sha256 as Sha256DigestTrait>::digest(payload.as_bytes()));

            if let Ok(v) = HeaderValue::from_str(app_id) {
                headers.insert("X-AppId", v);
            }
            if let Ok(v) = HeaderValue::from_str(&ts) {
                headers.insert("X-Timestamp", v);
            }
            if let Ok(v) = HeaderValue::from_str(&sig) {
                headers.insert("X-Signature", v);
            }
        }
        headers
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuComment {
    pub time_sec: f64,
    /// 1 = normal scroll, 4 = bottom fixed, 5 = top fixed
    pub mode: u8,
    pub color_hex: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuEpisodeCandidate {
    pub episode_id: i64,
    pub anime_title: String,
    pub episode_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuLoadResult {
    pub matched: bool,
    pub episode_id: Option<i64>,
    pub matched_title: String,
    pub count: usize,
    pub comments: Vec<DanmakuComment>,
    pub candidates: Vec<DanmakuEpisodeCandidate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DandanSearchResponse {
    #[serde(default)]
    animes: Vec<DandanAnimeItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DandanAnimeItem {
    anime_title: String,
    #[serde(default)]
    episodes: Vec<DandanEpisodeItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DandanEpisodeItem {
    episode_id: i64,
    episode_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DandanMatchResponse {
    #[serde(default)]
    is_matched: bool,
    #[serde(default)]
    matches: Vec<DandanMatchItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DandanMatchItem {
    episode_id: i64,
    anime_title: String,
    episode_title: String,
}

#[derive(Deserialize)]
struct DandanCommentResponse {
    #[serde(default)]
    comments: Vec<RawDandanComment>,
}

#[derive(Deserialize)]
struct RawDandanComment {
    p: String,
    m: String,
}

pub struct DanmakuService {
    proxy: Arc<ProxyManager>,
}

impl DanmakuService {
    pub fn new(proxy: Arc<ProxyManager>) -> Self {
        Self { proxy }
    }

    fn http(&self) -> &reqwest::Client {
        self.proxy.api_client()
    }

    pub async fn search_episodes(
        &self,
        keyword: &str,
        auth: &DanmakuEndpointAuth,
    ) -> Result<Vec<DanmakuEpisodeCandidate>, String> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Ok(Vec::new());
        }
        let api_path = "/api/v2/search/episodes";
        let url = format!("{}{api_path}", auth.base_url);
        let resp = self
            .http()
            .get(&url)
            .headers(auth.sign_headers(api_path))
            .query(&[("anime", kw)])
            .send()
            .await
            .map_err(|e| format!("弹幕搜索请求失败: {e}"))?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return Err(format!(
                "弹幕接口鉴权受限 (HTTP {})，可在设置中配置自定义弹幕源或 AppId/AppSecret",
                resp.status()
            ));
        }
        if !resp.status().is_success() {
            return Err(format!("弹幕接口返回 HTTP {}", resp.status()));
        }

        let parsed = resp
            .json::<DandanSearchResponse>()
            .await
            .map_err(|e| format!("解析弹幕剧集结果失败: {e}"))?;

        let mut out = Vec::new();
        for anime in parsed.animes {
            for ep in anime.episodes {
                out.push(DanmakuEpisodeCandidate {
                    episode_id: ep.episode_id,
                    anime_title: anime.anime_title.clone(),
                    episode_title: ep.episode_title,
                });
            }
        }
        Ok(out)
    }

    pub async fn load_by_episode_id(
        &self,
        episode_id: i64,
        title_label: String,
        auth: &DanmakuEndpointAuth,
    ) -> Result<DanmakuLoadResult, String> {
        let api_path = format!("/api/v2/comment/{episode_id}");
        let url = format!("{}{api_path}", auth.base_url);
        let resp = self
            .http()
            .get(&url)
            .headers(auth.sign_headers(&api_path))
            .query(&[("withRelated", "true"), ("chConvert", "1")])
            .send()
            .await
            .map_err(|e| format!("拉取弹幕池失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("弹幕池接口返回 HTTP {}", resp.status()));
        }

        let raw = resp
            .json::<DandanCommentResponse>()
            .await
            .map_err(|e| format!("弹幕池 JSON 解析失败: {e}"))?;

        let mut comments: Vec<DanmakuComment> = raw
            .comments
            .into_iter()
            .filter_map(|c| parse_dandan_comment(&c.p, c.m))
            .collect();

        comments.sort_by(|a, b| {
            a.time_sec
                .partial_cmp(&b.time_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let count = comments.len();
        Ok(DanmakuLoadResult {
            matched: true,
            episode_id: Some(episode_id),
            matched_title: title_label,
            count,
            comments,
            candidates: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn auto_match_and_load(
        &self,
        series_or_movie_title: &str,
        season_number: Option<u32>,
        episode_number: Option<u32>,
        file_name: Option<&str>,
        file_size: Option<u64>,
        stream_url: Option<&str>,
        stream_user_agent: Option<&str>,
        auth: &DanmakuEndpointAuth,
    ) -> Result<DanmakuLoadResult, String> {
        let query_title = if let Some(season) = season_number {
            if season > 1 {
                format!("{series_or_movie_title} {season}")
            } else {
                series_or_movie_title.to_string()
            }
        } else {
            series_or_movie_title.to_string()
        };

        // Strategy 1: Fast Zero-Traffic Metadata Search
        if let Ok(mut candidates) = self.search_episodes(&query_title, auth).await {
            if candidates.is_empty() && query_title != series_or_movie_title {
                candidates = self
                    .search_episodes(series_or_movie_title, auth)
                    .await
                    .unwrap_or_default();
            }

            if !candidates.is_empty() {
                let picked = pick_best_episode_candidate(&candidates, episode_number);
                if let Some(best) = picked {
                    let label = format!("{} · {}", best.anime_title, best.episode_title);
                    if let Ok(mut res) = self.load_by_episode_id(best.episode_id, label, auth).await
                    {
                        res.candidates = candidates;
                        return Ok(res);
                    }
                }
            }
        }

        // Strategy 2: Bounded Streaming First-16MB Hash Match (OOM-safe!)
        if let Some(src_url_or_path) = stream_url {
            let computed_hash_and_size: Option<(String, u64)> =
                if src_url_or_path.starts_with("http://")
                    || src_url_or_path.starts_with("https://")
                {
                    if let Some(size) = file_size.filter(|&s| s > 0) {
                        compute_stream_16mb_md5_bounded(
                            self.http(),
                            src_url_or_path,
                            stream_user_agent.unwrap_or("Infuse-Direct/8.0.6"),
                        )
                        .await
                        .ok()
                        .map(|h| (h, size))
                    } else {
                        None
                    }
                } else {
                    compute_local_file_16mb_md5(src_url_or_path).await.ok()
                };

            if let Some((hash, size)) = computed_hash_and_size {
                let api_path = "/api/v2/match";
                let match_url = format!("{}{api_path}", auth.base_url);
                let body = serde_json::json!({
                    "fileName": file_name.unwrap_or(series_or_movie_title),
                    "fileHash": hash,
                    "fileSize": size,
                    "matchMode": "hashAndFileName"
                });
                if let Ok(resp) = self
                    .http()
                    .post(&match_url)
                    .headers(auth.sign_headers(api_path))
                    .json(&body)
                    .send()
                    .await
                {
                    if let Ok(m) = resp.json::<DandanMatchResponse>().await {
                        if let Some(first) = m.matches.first() {
                            let label =
                                format!("{} · {}", first.anime_title, first.episode_title);
                            let candidates: Vec<DanmakuEpisodeCandidate> = m
                                .matches
                                .iter()
                                .map(|x| DanmakuEpisodeCandidate {
                                    episode_id: x.episode_id,
                                    anime_title: x.anime_title.clone(),
                                    episode_title: x.episode_title.clone(),
                                })
                                .collect();
                            if let Ok(mut loaded) =
                                self.load_by_episode_id(first.episode_id, label, auth).await
                            {
                                loaded.matched = m.is_matched || !candidates.is_empty();
                                loaded.candidates = candidates;
                                return Ok(loaded);
                            }
                        }
                    }
                }
            }
        }

        Ok(DanmakuLoadResult {
            matched: false,
            episode_id: None,
            matched_title: "未自动匹配到弹幕，可手动搜索选集".to_string(),
            count: 0,
            comments: Vec::new(),
            candidates: Vec::new(),
        })
    }
}

fn pick_best_episode_candidate(
    candidates: &[DanmakuEpisodeCandidate],
    episode_number: Option<u32>,
) -> Option<DanmakuEpisodeCandidate> {
    let Some(ep_num) = episode_number else {
        return candidates.first().cloned();
    };
    let needle_padded = format!("第{:02}话", ep_num);
    let needle_plain = format!("第{}话", ep_num);
    let needle_ji_pad = format!("第{:02}集", ep_num);
    let needle_ji = format!("第{}集", ep_num);

    for c in candidates {
        let t = &c.episode_title;
        if t.contains(&needle_padded)
            || t.contains(&needle_plain)
            || t.contains(&needle_ji_pad)
            || t.contains(&needle_ji)
        {
            return Some(c.clone());
        }
    }

    for c in candidates {
        let digits: String = c
            .episode_title
            .chars()
            .map(|ch| if ch.is_ascii_digit() { ch } else { ' ' })
            .collect();
        if digits
            .split_whitespace()
            .any(|tok| tok.parse::<u32>().ok() == Some(ep_num))
        {
            return Some(c.clone());
        }
    }

    candidates.get((ep_num as usize).saturating_sub(1)).cloned()
}

fn parse_dandan_comment(p: &str, text: String) -> Option<DanmakuComment> {
    if text.trim().is_empty() {
        return None;
    }
    let mut parts = p.split(',');
    let time_sec = parts.next()?.parse::<f64>().ok()?;
    let mode_raw = parts.next()?.parse::<u8>().unwrap_or(1);
    let color_int = parts.next()?.parse::<u32>().unwrap_or(0xFFFFFF);
    let mode = match mode_raw {
        4 => 4,
        5 => 5,
        _ => 1,
    };
    let color_hex = format!("#{:06X}", color_int & 0xFF_FFFF);
    Some(DanmakuComment {
        time_sec,
        mode,
        color_hex,
        text,
    })
}

/// Streams at most `16 MB` chunk-by-chunk into incremental MD5 and immediately drops the connection,
/// eliminating OOM risk even if an upstream proxy ignores `Range` and responds `200 OK` with a 50 GB body.
async fn compute_stream_16mb_md5_bounded(
    client: &reqwest::Client,
    url: &str,
    ua: &str,
) -> Result<String, String> {
    let resp = client
        .get(url)
        .header(USER_AGENT, ua)
        .header(RANGE, format!("bytes=0-{}", HASH_SLICE_BYTES - 1))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let status = resp.status();
    if status != StatusCode::PARTIAL_CONTENT && status != StatusCode::OK {
        return Err(format!("Range request failed: {status}"));
    }

    let mut hasher = Md5::new();
    let mut consumed = 0usize;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| e.to_string())?;
        if chunk.is_empty() {
            continue;
        }
        let remaining = HASH_SLICE_BYTES - consumed;
        if chunk.len() >= remaining {
            hasher.update(&chunk[..remaining]);
            consumed += remaining;
            break;
        } else {
            hasher.update(&chunk);
            consumed += chunk.len();
        }
    }

    if consumed == 0 {
        return Err("Empty video stream".to_string());
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn compute_local_file_16mb_md5(file_path: &str) -> Result<(String, u64), String> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(file_path)
        .await
        .map_err(|e| e.to_string())?;
    let meta = file.metadata().await.map_err(|e| e.to_string())?;
    let total_size = meta.len();
    if total_size == 0 {
        return Err("Empty local video file".to_string());
    }
    let to_read = (total_size as usize).min(HASH_SLICE_BYTES);
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut read_total = 0usize;
    while read_total < to_read {
        let want = (to_read - read_total).min(buf.len());
        let n = file
            .read(&mut buf[..want])
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        read_total += n;
    }
    Ok((hex::encode(hasher.finalize()), total_size))
}
