use crate::proxy::ProxyManager;
use parking_lot::RwLock;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const BANGUMI_USER_AGENT: &str =
    "ZodiacDevelop/LuminaPlayer/0.5.0 (https://github.com/zodiacdevelop/lumina-emby-player)";
const SCROBBLE_COMPLETION_RATIO: f64 = 0.85;
const DEDUP_TTL: Duration = Duration::from_secs(20 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleConfig {
    #[serde(default)]
    pub trakt_enabled: bool,
    #[serde(default)]
    pub trakt_client_id: Option<String>,
    /// Runtime-only OAuth access token; encrypted via platform `SecretVault` on disk
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trakt_access_token: Option<String>,
    #[serde(default)]
    pub bangumi_enabled: bool,
    /// Runtime-only Bangumi Personal Access Token; encrypted via platform `SecretVault` on disk
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bangumi_access_token: Option<String>,
}

impl ScrobbleConfig {
    pub fn has_any_active_target(&self) -> bool {
        let trakt_ok = self.trakt_enabled
            && self
                .trakt_client_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            && self
                .trakt_access_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        let bgm_ok = self.bangumi_enabled
            && self
                .bangumi_access_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        trakt_ok || bgm_ok
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleMediaEvent {
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<u32>,
    /// "movie" | "episode"
    pub media_type: String,
    pub tmdb_id: Option<u64>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub position_sec: f64,
    pub duration_sec: f64,
    #[serde(default)]
    pub completed_override: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleOutcome {
    pub triggered: bool,
    pub trakt_synced: bool,
    pub bangumi_synced: bool,
    pub errors: Vec<String>,
}

pub struct ScrobbleService {
    proxy: Arc<ProxyManager>,
    recent_checkins: RwLock<HashMap<String, Instant>>,
}

impl ScrobbleService {
    pub fn new(proxy: Arc<ProxyManager>) -> Arc<Self> {
        Arc::new(Self {
            proxy,
            recent_checkins: RwLock::new(HashMap::new()),
        })
    }

    pub fn is_completion_eligible(event: &ScrobbleMediaEvent) -> bool {
        if event.completed_override {
            return true;
        }
        if event.duration_sec <= 30.0 || !event.position_sec.is_finite() {
            return false;
        }
        (event.position_sec / event.duration_sec) >= SCROBBLE_COMPLETION_RATIO
    }

    fn dedup_key(event: &ScrobbleMediaEvent) -> String {
        format!(
            "{}::{}::{:?}::{:?}::{:?}",
            event.media_type.trim().to_ascii_lowercase(),
            event.title.trim().to_lowercase(),
            event.tmdb_id,
            event.season_number,
            event.episode_number
        )
    }

    fn check_and_mark_dedup(&self, key: &str) -> bool {
        let mut map = self.recent_checkins.write();
        map.retain(|_, ts| ts.elapsed() < DEDUP_TTL);
        if map.contains_key(key) {
            return false;
        }
        map.insert(key.to_string(), Instant::now());
        true
    }

    pub async fn scrobble_if_eligible(
        &self,
        cfg: &ScrobbleConfig,
        event: &ScrobbleMediaEvent,
    ) -> ScrobbleOutcome {
        if !cfg.has_any_active_target() || !Self::is_completion_eligible(event) {
            return ScrobbleOutcome::default();
        }
        let key = Self::dedup_key(event);
        if !self.check_and_mark_dedup(&key) {
            return ScrobbleOutcome::default();
        }

        let mut outcome = ScrobbleOutcome {
            triggered: true,
            ..Default::default()
        };

        if cfg.trakt_enabled {
            if let (Some(cid), Some(tok)) = (
                cfg.trakt_client_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                cfg.trakt_access_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) {
                match self.push_trakt_checkin(cid, tok, event).await {
                    Ok(()) => outcome.trakt_synced = true,
                    Err(e) => outcome.errors.push(format!("Trakt: {e}")),
                }
            }
        }

        if cfg.bangumi_enabled {
            if let Some(tok) = cfg
                .bangumi_access_token
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match self.push_bangumi_checkin(tok, event).await {
                    Ok(()) => outcome.bangumi_synced = true,
                    Err(e) => outcome.errors.push(format!("Bangumi: {e}")),
                }
            }
        }

        outcome
    }

    async fn push_trakt_checkin(
        &self,
        client_id: &str,
        access_token: &str,
        event: &ScrobbleMediaEvent,
    ) -> Result<(), String> {
        let progress_pct = if event.duration_sec > 0.0 {
            ((event.position_sec / event.duration_sec) * 100.0).clamp(85.0, 100.0)
        } else {
            100.0
        };
        let payload = build_trakt_stop_payload(event, progress_pct);
        let resp = self
            .proxy
            .api_client()
            .post("https://api.trakt.tv/scrobble/stop")
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, BANGUMI_USER_AGENT)
            .header("trakt-api-version", "2")
            .header("trakt-api-key", client_id)
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("网络请求失败 ({e})"))?;

        // HTTP 409 on Trakt /scrobble/stop indicates the episode/movie was just scrobbled recently.
        if resp.status().is_success() || resp.status().as_u16() == 409 {
            Ok(())
        } else {
            Err(format!("HTTP {}", resp.status()))
        }
    }

    async fn push_bangumi_checkin(
        &self,
        access_token: &str,
        event: &ScrobbleMediaEvent,
    ) -> Result<(), String> {
        let keyword = event
            .title
            .trim()
            .non_empty_or(event.original_title.as_deref())
            .ok_or_else(|| "缺少剧集标题".to_string())?;

        let search_body = serde_json::json!({
            "keyword": keyword,
            "filter": {
                "type": [2, 6]
            }
        });

        let search_resp = self
            .proxy
            .api_client()
            .post("https://api.bgm.tv/v0/search/subjects?limit=5")
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, BANGUMI_USER_AGENT)
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .json(&search_body)
            .send()
            .await
            .map_err(|e| format!("检索条目失败 ({e})"))?;

        if !search_resp.status().is_success() {
            return Err(format!("搜索返回 HTTP {}", search_resp.status()));
        }

        let search_json: serde_json::Value = search_resp
            .json()
            .await
            .map_err(|e| format!("解析搜索结果失败 ({e})"))?;
        let subject_id = search_json
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("id"))
            .and_then(|id| id.as_u64())
            .ok_or_else(|| format!("未在 Bangumi 匹配到「{keyword}」"))?;

        let is_episode = event.media_type.eq_ignore_ascii_case("episode")
            || event.episode_number.is_some();

        if !is_episode {
            // Movie / OVA standalone: mark subject collection as watched (type = 2)
            let col_resp = self
                .proxy
                .api_client()
                .post(format!(
                    "https://api.bgm.tv/v0/users/-/collections/{subject_id}"
                ))
                .header(CONTENT_TYPE, "application/json")
                .header(USER_AGENT, BANGUMI_USER_AGENT)
                .header(AUTHORIZATION, format!("Bearer {access_token}"))
                .json(&serde_json::json!({ "type": 2 }))
                .send()
                .await
                .map_err(|e| format!("更新收藏状态失败 ({e})"))?;
            if !col_resp.status().is_success() {
                return Err(format!("标记看过返回 HTTP {}", col_resp.status()));
            }
            return Ok(());
        }

        let ep_num = event.episode_number.unwrap_or(1);
        // Ensure subject is in user's "watching" (`type = 3`) collection before updating episode state
        let _ = self
            .proxy
            .api_client()
            .post(format!(
                "https://api.bgm.tv/v0/users/-/collections/{subject_id}"
            ))
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, BANGUMI_USER_AGENT)
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .json(&serde_json::json!({ "type": 3 }))
            .send()
            .await;

        let eps_resp = self
            .proxy
            .api_client()
            .get(format!(
                "https://api.bgm.tv/v0/episodes?subject_id={subject_id}&type=0&limit=100&offset=0"
            ))
            .header(USER_AGENT, BANGUMI_USER_AGENT)
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .send()
            .await
            .map_err(|e| format!("查询章节失败 ({e})"))?;
        if !eps_resp.status().is_success() {
            return Err(format!("查询章节返回 HTTP {}", eps_resp.status()));
        }
        let eps_val: serde_json::Value = eps_resp.json().await.map_err(|e| e.to_string())?;
        let ep_id = eps_val
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|arr| {
                arr.iter().find_map(|e| {
                    let sort_no = e.get("sort").and_then(|v| v.as_f64()).unwrap_or(-1.0);
                    let ep_no = e.get("ep").and_then(|v| v.as_f64()).unwrap_or(-1.0);
                    if (sort_no - f64::from(ep_num)).abs() < 0.01
                        || (ep_no - f64::from(ep_num)).abs() < 0.01
                    {
                        e.get("id").and_then(|v| v.as_u64())
                    } else {
                        None
                    }
                })
            })
            .ok_or_else(|| format!("未找到第 {ep_num} 话章节 ID"))?;

        let mark_resp = self
            .proxy
            .api_client()
            .put(format!(
                "https://api.bgm.tv/v0/users/-/collections/-/episodes/{ep_id}"
            ))
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, BANGUMI_USER_AGENT)
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .json(&serde_json::json!({ "type": 2 }))
            .send()
            .await
            .map_err(|e| format!("点格子失败 ({e})"))?;
        if !mark_resp.status().is_success() {
            return Err(format!("点格子返回 HTTP {}", mark_resp.status()));
        }
        Ok(())
    }
}

trait StrNonEmptyExt {
    fn non_empty_or<'a>(&'a self, fallback: Option<&'a str>) -> Option<&'a str>;
}

impl StrNonEmptyExt for str {
    fn non_empty_or<'a>(&'a self, fallback: Option<&'a str>) -> Option<&'a str> {
        if !self.trim().is_empty() {
            Some(self.trim())
        } else {
            fallback.map(str::trim).filter(|s| !s.is_empty())
        }
    }
}

pub fn build_trakt_stop_payload(event: &ScrobbleMediaEvent, progress_pct: f64) -> serde_json::Value {
    let mut ids = serde_json::Map::new();
    if let Some(tid) = event.tmdb_id {
        ids.insert("tmdb".to_string(), serde_json::json!(tid));
    }

    if event.media_type.eq_ignore_ascii_case("episode") || event.episode_number.is_some() {
        let mut show = serde_json::Map::new();
        show.insert("title".to_string(), serde_json::json!(event.title));
        if let Some(y) = event.year {
            show.insert("year".to_string(), serde_json::json!(y));
        }
        if !ids.is_empty() {
            show.insert("ids".to_string(), serde_json::Value::Object(ids));
        }
        serde_json::json!({
            "show": show,
            "episode": {
                "season": event.season_number.unwrap_or(1),
                "number": event.episode_number.unwrap_or(1),
            },
            "progress": progress_pct,
        })
    } else {
        let mut movie = serde_json::Map::new();
        movie.insert("title".to_string(), serde_json::json!(event.title));
        if let Some(y) = event.year {
            movie.insert("year".to_string(), serde_json::json!(y));
        }
        if !ids.is_empty() {
            movie.insert("ids".to_string(), serde_json::Value::Object(ids));
        }
        serde_json::json!({
            "movie": movie,
            "progress": progress_pct,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scrobble_completion_threshold_and_trakt_payload() {
        let incomplete = ScrobbleMediaEvent {
            title: "Dune: Part Two".to_string(),
            original_title: None,
            year: Some(2024),
            media_type: "movie".to_string(),
            tmdb_id: Some(693134),
            season_number: None,
            episode_number: None,
            position_sec: 3000.0,
            duration_sec: 9000.0,
            completed_override: false,
        };
        assert!(!ScrobbleService::is_completion_eligible(&incomplete));

        let completed = ScrobbleMediaEvent {
            position_sec: 8100.0,
            ..incomplete
        };
        assert!(ScrobbleService::is_completion_eligible(&completed));

        let movie_payload = build_trakt_stop_payload(&completed, 90.0);
        assert_eq!(movie_payload["movie"]["ids"]["tmdb"], 693134);
        assert_eq!(movie_payload["progress"], 90.0);

        let ep_event = ScrobbleMediaEvent {
            title: "葬送的芙莉莲".to_string(),
            original_title: Some("葬送のフリーレン".to_string()),
            year: Some(2023),
            media_type: "episode".to_string(),
            tmdb_id: Some(209867),
            season_number: Some(1),
            episode_number: Some(12),
            position_sec: 1320.0,
            duration_sec: 1440.0,
            completed_override: false,
        };
        assert!(ScrobbleService::is_completion_eligible(&ep_event));
        let ep_payload = build_trakt_stop_payload(&ep_event, 91.6);
        assert_eq!(ep_payload["episode"]["season"], 1);
        assert_eq!(ep_payload["episode"]["number"], 12);
        assert_eq!(ep_payload["show"]["ids"]["tmdb"], 209867);
    }
}
