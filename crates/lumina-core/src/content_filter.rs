use crate::emby::EmbyMediaItem;
use crate::sources::ScrapedMediaGroup;
use serde::{Deserialize, Serialize};

fn default_true_flag() -> bool {
    true
}

/// Family & Parent Content Filter ("家庭与长辈分类过滤"):
/// Hides selected Emby/Jellyfin libraries, IPTV channel groups, external storage sources,
/// custom genres/categories (e.g. "恐怖", "动漫", "购物"), and optional 18+/Adult ratings & tags
/// across Home Hero, Continue Watching, Next Up, Library Browser, Live TV, and Global Search.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentFilterConfig {
    /// Master switch on THIS device (kept independent per device unless `default_enabled_on_sync` activates on first pull)
    #[serde(default)]
    pub enabled: bool,
    /// When true, pulling this synced profile onto a device that has no local filter rules automatically enables `enabled`
    #[serde(default)]
    pub default_enabled_on_sync: bool,
    /// One-click shield against 18+ / Adult / NSFW / NC-17 / XXX / Erotica ratings, genres, libraries & IPTV groups
    #[serde(default = "default_true_flag")]
    pub hide_adult_content: bool,
    /// Explicit Emby / Jellyfin library View IDs to hide
    #[serde(default)]
    pub hidden_library_ids: Vec<String>,
    /// Explicit IPTV Live TV group names to hide
    #[serde(default)]
    pub hidden_iptv_groups: Vec<String>,
    /// Explicit External Storage (WebDAV / Local / SMB) source IDs to hide
    #[serde(default)]
    pub hidden_source_ids: Vec<String>,
    /// Custom category / genre / library / IPTV group keywords to filter out (case-insensitive)
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    /// Optional 4-8 digit management PIN decrypted at runtime; persisted exclusively inside `EncryptedSettingsSecrets`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_code: Option<String>,
}

impl Default for ContentFilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            default_enabled_on_sync: false,
            hide_adult_content: true,
            hidden_library_ids: Vec::new(),
            hidden_iptv_groups: Vec::new(),
            hidden_source_ids: Vec::new(),
            blocked_categories: Vec::new(),
            pin_code: None,
        }
    }
}

const ADULT_EXACT_RATINGS: &[&str] = &[
    "nc-17",
    "xxx",
    "x",
    "r18",
    "r18+",
    "r-18",
    "18+",
    "ao",
    "adult",
    "adults only",
    "三级",
    "限制级18+",
];

const ADULT_CATEGORY_KEYWORDS: &[&str] = &[
    "成人",
    "情色",
    "色情",
    "伦理",
    "三级",
    "里番",
    "无码",
    "有码",
    "福利",
    "18+",
    "r18",
    "nsfw",
    "hentai",
    "erotica",
    "erotic",
    "porn",
    "xxx",
    "adult",
    "jav",
];

impl ContentFilterConfig {
    pub fn has_pin(&self) -> bool {
        self.pin_code
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
    }

    pub fn verify_pin(&self, candidate: &str) -> bool {
        match self.pin_code.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(expected) => constant_time_str_eq(expected, candidate.trim()),
            None => true,
        }
    }

    pub fn is_library_hidden(&self, lib: &EmbyMediaItem) -> bool {
        if !self.enabled {
            return false;
        }
        if self.hidden_library_ids.iter().any(|id| id == &lib.id) {
            return true;
        }
        self.matches_category_or_keyword(&lib.name)
    }

    pub fn is_library_id_hidden(&self, library_id: &str) -> bool {
        self.enabled && self.hidden_library_ids.iter().any(|id| id == library_id)
    }

    pub fn is_emby_item_hidden(&self, item: &EmbyMediaItem) -> bool {
        if !self.enabled {
            return false;
        }
        if matches!(item.item_type.as_str(), "CollectionFolder" | "UserView")
            && self.is_library_hidden(item)
        {
            return true;
        }
        if let Some(pid) = item.parent_id.as_deref() {
            if self.is_library_id_hidden(pid) {
                return true;
            }
        }
        if self.hide_adult_content {
            if let Some(rating) = item.official_rating.as_deref() {
                if is_adult_official_rating(rating) {
                    return true;
                }
            }
        }
        if let Some(genres) = &item.genres {
            if genres.iter().any(|g| self.matches_category_or_keyword(g)) {
                return true;
            }
        }
        if self.matches_category_or_keyword(&item.name) {
            return true;
        }
        if let Some(sn) = item.series_name.as_deref() {
            if self.matches_category_or_keyword(sn) {
                return true;
            }
        }
        false
    }

    pub fn is_iptv_group_hidden(&self, group_name: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let g_trim = group_name.trim();
        if self
            .hidden_iptv_groups
            .iter()
            .any(|g| g.trim().eq_ignore_ascii_case(g_trim))
        {
            return true;
        }
        self.matches_category_or_keyword(g_trim)
    }

    pub fn is_iptv_channel_hidden(&self, channel_name: &str, group_name: &str) -> bool {
        if !self.enabled {
            return false;
        }
        self.is_iptv_group_hidden(group_name) || self.matches_category_or_keyword(channel_name)
    }

    pub fn is_external_source_hidden(&self, source_id: &str, source_name: &str) -> bool {
        if !self.enabled {
            return false;
        }
        self.hidden_source_ids.iter().any(|id| id == source_id)
            || self.matches_category_or_keyword(source_name)
    }

    pub fn is_scraped_group_hidden(&self, group: &ScrapedMediaGroup) -> bool {
        if !self.enabled {
            return false;
        }
        self.is_external_source_hidden(&group.source_id, &group.source_name)
            || self.matches_category_or_keyword(&group.title)
    }

    pub fn is_text_blocked(&self, raw_text: &str) -> bool {
        self.enabled && self.matches_category_or_keyword(raw_text)
    }

    fn matches_category_or_keyword(&self, raw_text: &str) -> bool {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_lowercase();

        for cat in &self.blocked_categories {
            let pat = cat.trim().to_lowercase();
            if !pat.is_empty() && contains_category_token(&lower, &pat) {
                return true;
            }
        }

        if self.hide_adult_content {
            for &kw in ADULT_CATEGORY_KEYWORDS {
                if contains_category_token(&lower, kw) {
                    return true;
                }
            }
        }

        false
    }
}

fn is_adult_official_rating(raw: &str) -> bool {
    let norm = raw.trim().to_ascii_lowercase();
    ADULT_EXACT_RATINGS.contains(&norm.as_str())
}

/// Matches CJK keywords by substring and ASCII word tokens (like "adult", "jav", "xxx", "nsfw")
/// on non-alphanumeric word boundaries so normal English words like "Java" or "Adulting" don't false-positive.
fn contains_category_token(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.is_ascii()
        && needle_lower
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c.is_ascii_digit())
    {
        for (idx, _) in haystack_lower.match_indices(needle_lower) {
            let before_ok = haystack_lower[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let after_idx = idx + needle_lower.len();
            let after_ok = haystack_lower[after_idx..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if before_ok && after_ok {
                return true;
            }
        }
        false
    } else {
        haystack_lower.contains(needle_lower)
    }
}

fn constant_time_str_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_family_content_filter_libraries_genres_ratings_iptv_and_word_boundaries() {
        let mut filter = ContentFilterConfig {
            enabled: true,
            default_enabled_on_sync: true,
            hide_adult_content: true,
            hidden_library_ids: vec!["lib_anime_private".to_string()],
            hidden_iptv_groups: vec!["购物频道".to_string()],
            hidden_source_ids: vec!["src_private_dav".to_string()],
            blocked_categories: vec!["恐怖".to_string(), "惊悚".to_string()],
            pin_code: Some("2580".to_string()),
        };

        assert!(filter.has_pin());
        assert!(filter.verify_pin("2580"));
        assert!(!filter.verify_pin("0000"));

        // 1. Explicit hidden library ID
        let hidden_lib = EmbyMediaItem {
            id: "lib_anime_private".to_string(),
            name: "深夜番剧".to_string(),
            item_type: "CollectionFolder".to_string(),
            ..Default::default()
        };
        assert!(filter.is_library_hidden(&hidden_lib));

        // 2. Normal family movie (even with "Java" in title or "TV-MA"/"PG-13" rating) must NOT false-positive!
        let family_movie = EmbyMediaItem {
            id: "m1".to_string(),
            name: "流浪地球 2 (Java Edition Documentary)".to_string(),
            item_type: "Movie".to_string(),
            official_rating: Some("PG-13".to_string()),
            genres: Some(vec!["科幻".to_string(), "冒险".to_string()]),
            ..Default::default()
        };
        assert!(!filter.is_emby_item_hidden(&family_movie));

        // 3. Blocked custom genre ("恐怖") must be hidden
        let horror_movie = EmbyMediaItem {
            id: "m2".to_string(),
            name: "招魂".to_string(),
            item_type: "Movie".to_string(),
            genres: Some(vec!["悬疑".to_string(), "恐怖".to_string()]),
            ..Default::default()
        };
        assert!(filter.is_emby_item_hidden(&horror_movie));

        // 4. Adult rating ("NC-17" / "R18+") or adult library name ("NSFW 福利库") must be hidden
        let adult_item = EmbyMediaItem {
            id: "m3".to_string(),
            name: "Restricted".to_string(),
            item_type: "Movie".to_string(),
            official_rating: Some("NC-17".to_string()),
            ..Default::default()
        };
        assert!(filter.is_emby_item_hidden(&adult_item));

        let nsfw_lib = EmbyMediaItem {
            id: "lib_99".to_string(),
            name: "NSFW 专区".to_string(),
            item_type: "CollectionFolder".to_string(),
            ..Default::default()
        };
        assert!(filter.is_library_hidden(&nsfw_lib));

        // 5. IPTV group & channel filtering + plain text / parentId checks
        assert!(filter.is_iptv_channel_hidden("电视购物1台", "购物频道"));
        assert!(filter.is_iptv_channel_hidden("午夜18+剧场", "综合频道"));
        assert!(!filter.is_iptv_channel_hidden("CCTV-1 综合", "央视频道"));
        assert!(filter.is_text_blocked("招魂 2 - 恐怖合集.mkv"));
        assert!(!filter.is_text_blocked("流浪地球2.2023.2160p.mkv"));

        let child_of_hidden_lib = EmbyMediaItem {
            id: "m_child".to_string(),
            parent_id: Some("lib_anime_private".to_string()),
            name: "普通标题".to_string(),
            item_type: "Movie".to_string(),
            ..Default::default()
        };
        assert!(filter.is_emby_item_hidden(&child_of_hidden_lib));

        // 6. Disabling master switch immediately reveals everything without losing saved rules
        filter.enabled = false;
        assert!(!filter.is_library_hidden(&hidden_lib));
        assert!(!filter.is_emby_item_hidden(&horror_movie));
        assert!(!filter.is_emby_item_hidden(&child_of_hidden_lib));
        assert!(!filter.is_text_blocked("招魂 2 - 恐怖合集.mkv"));
        assert!(!filter.is_iptv_channel_hidden("电视购物1台", "购物频道"));
    }
}
