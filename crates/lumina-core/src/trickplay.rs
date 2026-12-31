use crate::emby::EmbyClient;
use crate::proxy::ProxyManager;
use crate::storage::EmbyServerProfile;
use md5::{Digest, Md5};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const BIF_MAGIC: [u8; 8] = [0x89, b'B', b'I', b'F', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, Clone)]
pub struct BifFrameSlice {
    pub timestamp_sec: f64,
    pub start_offset: usize,
    pub end_offset: usize,
}

#[derive(Debug)]
pub struct ParsedBifArchive {
    pub raw_bytes: Vec<u8>,
    pub frames: Vec<BifFrameSlice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrickplayMeta {
    #[serde(rename_all = "camelCase")]
    Bif {
        cache_key: String,
        frame_count: usize,
        timestamps_sec: Vec<f64>,
    },
    #[serde(rename_all = "camelCase")]
    TileGrid {
        server_id: String,
        item_id: String,
        media_source_id: String,
        width: u32,
        height: u32,
        tile_width: u32,
        tile_height: u32,
        thumbnail_count: u32,
        interval_ms: u32,
    },
    None,
}

pub struct TrickplayService {
    proxy: Arc<ProxyManager>,
    cache_dir: PathBuf,
    bif_mem_cache: RwLock<HashMap<String, Arc<ParsedBifArchive>>>,
}

impl TrickplayService {
    pub fn new(proxy: Arc<ProxyManager>, app_cache_dir: &Path) -> Arc<Self> {
        let cache_dir = app_cache_dir.join("trickplay");
        let _ = std::fs::create_dir_all(&cache_dir);
        Arc::new(Self {
            proxy,
            cache_dir,
            bif_mem_cache: RwLock::new(HashMap::new()),
        })
    }

    pub fn cache_size_bytes(&self) -> u64 {
        let Ok(entries) = std::fs::read_dir(&self.cache_dir) else {
            return 0;
        };
        entries
            .flatten()
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
    }

    pub fn clear_cache(&self) {
        self.bif_mem_cache.write().clear();
        if self.cache_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.cache_dir);
        }
        let _ = std::fs::create_dir_all(&self.cache_dir);
    }

    pub async fn resolve_trickplay(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
    ) -> TrickplayMeta {
        let Ok(token) = server.access_token() else {
            return TrickplayMeta::None;
        };
        let headers = EmbyClient::build_auth_headers(device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();

        // 1. Check Jellyfin 10.9+ / Emby item JSON Trickplay tile grid manifest first
        let item_url = format!("{base}{prefix}/Users/{}/Items/{item_id}", server.user_id);
        if let Ok(resp) = self
            .proxy
            .api_client()
            .get(&item_url)
            .headers(headers.clone())
            .send()
            .await
        {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(grid) =
                    extract_tile_grid_from_item(&val, &server.id, item_id, media_source_id)
                {
                    return grid;
                }
            }
        }

        // 2. Check local disk / memory cache for Roku .bif Trickplay archive (Emby 4.7/4.8+)
        let mut hasher = Md5::new();
        hasher.update(format!("{}_{}_{}", server.id, item_id, media_source_id).as_bytes());
        let cache_key = hex::encode(hasher.finalize());

        if let Some(hit) = self.get_or_load_cached_bif(&cache_key).await {
            return TrickplayMeta::Bif {
                cache_key,
                frame_count: hit.frames.len(),
                timestamps_sec: hit.frames.iter().map(|f| f.timestamp_sec).collect(),
            };
        }

        // 3. Probe Emby .bif endpoints (320px width)
        let candidate_urls = [
            format!(
                "{base}{prefix}/Videos/{item_id}/index.bif?width=320&MediaSourceId={media_source_id}&api_key={token}"
            ),
            format!(
                "{base}{prefix}/Videos/{item_id}/Trickplay/320/index.bif?MediaSourceId={media_source_id}&api_key={token}"
            ),
            format!("{base}{prefix}/Videos/{item_id}/index.bif?width=320&api_key={token}"),
        ];

        for url in candidate_urls {
            let Ok(resp) = self
                .proxy
                .api_client()
                .get(&url)
                .headers(headers.clone())
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(bytes) = resp.bytes().await else {
                continue;
            };
            let raw = bytes.to_vec();
            if let Some(parsed) = parse_bif_bytes(raw) {
                let disk_file = self.cache_dir.join(format!("{cache_key}.bif"));
                let _ = tokio::fs::write(&disk_file, &parsed.raw_bytes).await;
                let timestamps_sec: Vec<f64> =
                    parsed.frames.iter().map(|f| f.timestamp_sec).collect();
                let frame_count = timestamps_sec.len();
                let arc = Arc::new(parsed);
                self.insert_mem_bif(cache_key.clone(), arc);
                return TrickplayMeta::Bif {
                    cache_key,
                    frame_count,
                    timestamps_sec,
                };
            }
        }

        TrickplayMeta::None
    }

    pub async fn get_bif_frame_jpeg(&self, cache_key: &str, frame_idx: usize) -> Option<Vec<u8>> {
        let archive = self.get_or_load_cached_bif(cache_key).await?;
        let slice = archive.frames.get(frame_idx)?;
        if slice.end_offset <= archive.raw_bytes.len() && slice.start_offset < slice.end_offset {
            Some(archive.raw_bytes[slice.start_offset..slice.end_offset].to_vec())
        } else {
            None
        }
    }

    pub async fn fetch_jellyfin_tile_jpeg(
        &self,
        server: &EmbyServerProfile,
        device_id: &str,
        item_id: &str,
        media_source_id: &str,
        width: u32,
        tile_idx: u32,
    ) -> Option<Vec<u8>> {
        let mut hasher = Md5::new();
        hasher.update(
            format!(
                "jftile_{}_{}_{}_{}_{}",
                server.id, item_id, media_source_id, width, tile_idx
            )
            .as_bytes(),
        );
        let file_hash = hex::encode(hasher.finalize());
        let disk_path = self.cache_dir.join(format!("{file_hash}.jpg"));

        if disk_path.exists() {
            if let Ok(bytes) = tokio::fs::read(&disk_path).await {
                if !bytes.is_empty() {
                    return Some(bytes);
                }
            }
        }

        let token = server.access_token().ok()?;
        let headers = EmbyClient::build_auth_headers(device_id, &server.identity, Some(&token));
        let base = server.active_url();
        let prefix = server.api_prefix();
        let url = format!(
            "{base}{prefix}/Videos/{item_id}/Trickplay/{width}/{tile_idx}.jpg?mediaSourceId={media_source_id}&api_key={token}"
        );

        let resp = self
            .proxy
            .api_client()
            .get(&url)
            .headers(headers)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?.to_vec();
        if bytes.is_empty() {
            return None;
        }
        let _ = tokio::fs::write(&disk_path, &bytes).await;
        Some(bytes)
    }

    async fn get_or_load_cached_bif(&self, cache_key: &str) -> Option<Arc<ParsedBifArchive>> {
        if let Some(hit) = self.bif_mem_cache.read().get(cache_key).cloned() {
            return Some(hit);
        }
        let disk_file = self.cache_dir.join(format!("{cache_key}.bif"));
        if !disk_file.exists() {
            return None;
        }
        let raw = tokio::fs::read(&disk_file).await.ok()?;
        let parsed = Arc::new(parse_bif_bytes(raw)?);
        self.insert_mem_bif(cache_key.to_string(), parsed.clone());
        Some(parsed)
    }

    fn insert_mem_bif(&self, key: String, val: Arc<ParsedBifArchive>) {
        let mut guard = self.bif_mem_cache.write();
        if guard.len() >= 6 {
            guard.clear();
        }
        guard.insert(key, val);
    }
}

fn parse_bif_bytes(raw: Vec<u8>) -> Option<ParsedBifArchive> {
    if raw.len() < 72 || raw[0..8] != BIF_MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(raw[12..16].try_into().ok()?) as usize;
    if count == 0 || count > 100_000 {
        return None;
    }
    let mut sep_ms = u32::from_le_bytes(raw[16..20].try_into().ok()?);
    if sep_ms == 0 {
        sep_ms = 1000;
    }

    let table_end = 64usize.checked_add((count + 1).checked_mul(8)?)?;
    if raw.len() < table_end {
        return None;
    }

    let mut entries: Vec<(u32, usize)> = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let pos = 64 + i * 8;
        let ts_units = u32::from_le_bytes(raw[pos..pos + 4].try_into().ok()?);
        let offset = u32::from_le_bytes(raw[pos + 4..pos + 8].try_into().ok()?) as usize;
        entries.push((ts_units, offset));
    }

    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let (ts_units, start_offset) = entries[i];
        let (_, end_offset) = entries[i + 1];
        if start_offset < end_offset && end_offset <= raw.len() {
            let timestamp_sec = (ts_units as f64 * sep_ms as f64) / 1000.0;
            frames.push(BifFrameSlice {
                timestamp_sec,
                start_offset,
                end_offset,
            });
        }
    }

    if frames.is_empty() {
        None
    } else {
        Some(ParsedBifArchive {
            raw_bytes: raw,
            frames,
        })
    }
}

fn extract_tile_grid_from_item(
    val: &serde_json::Value,
    server_id: &str,
    item_id: &str,
    media_source_id: &str,
) -> Option<TrickplayMeta> {
    let tp_obj = val.get("Trickplay")?.as_object()?;
    let by_source = tp_obj
        .get(media_source_id)
        .or_else(|| tp_obj.values().next())?
        .as_object()?;

    // Prefer ~320px width thumbnail set if multiple resolutions exist
    let mut best_entry: Option<(u32, &serde_json::Value)> = None;
    for (w_str, info) in by_source {
        if let Ok(w) = w_str.parse::<u32>() {
            match best_entry {
                None => best_entry = Some((w, info)),
                Some((prev_w, _)) => {
                    if (w as i32 - 320).abs() < (prev_w as i32 - 320).abs() {
                        best_entry = Some((w, info));
                    }
                }
            }
        }
    }

    let (key_width, info) = best_entry?;
    let width = info
        .get("Width")
        .and_then(|v| v.as_u64())
        .unwrap_or(key_width as u64) as u32;
    let height = info.get("Height").and_then(|v| v.as_u64())? as u32;
    let tile_width = info.get("TileWidth").and_then(|v| v.as_u64())? as u32;
    let tile_height = info.get("TileHeight").and_then(|v| v.as_u64())? as u32;
    let thumbnail_count = info.get("ThumbnailCount").and_then(|v| v.as_u64())? as u32;
    let interval_ms = info.get("Interval").and_then(|v| v.as_u64())? as u32;

    if width == 0
        || height == 0
        || tile_width == 0
        || tile_height == 0
        || thumbnail_count == 0
        || interval_ms == 0
    {
        return None;
    }

    Some(TrickplayMeta::TileGrid {
        server_id: server_id.to_string(),
        item_id: item_id.to_string(),
        media_source_id: media_source_id.to_string(),
        width,
        height,
        tile_width,
        tile_height,
        thumbnail_count,
        interval_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_bif_archive_header_and_frame_slices() {
        // Construct a valid Roku .bif binary archive with 2 frames at 10s intervals
        let mut buf = Vec::new();
        buf.extend_from_slice(&BIF_MAGIC);
        buf.extend_from_slice(&0u32.to_le_bytes()); // version 0
        buf.extend_from_slice(&2u32.to_le_bytes()); // 2 frames
        buf.extend_from_slice(&10_000u32.to_le_bytes()); // 10,000 ms timestamp multiplier
        buf.resize(64, 0u8); // reserved header bytes up to byte 64

        // Index table: (count + 1) = 3 entries * 8 bytes = 24 bytes -> payload starts at offset 88
        let f0 = [0xFF, 0xD8, 0xFF, 0xE0, 0x01, 0x02];
        let f1 = [0xFF, 0xD8, 0xFF, 0xE0, 0x03, 0x04, 0x05, 0x06];
        let off0 = 88u32;
        let off1 = off0 + f0.len() as u32;
        let off_end = off1 + f1.len() as u32;

        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&off0.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&off1.to_le_bytes());
        buf.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
        buf.extend_from_slice(&off_end.to_le_bytes());

        buf.extend_from_slice(&f0);
        buf.extend_from_slice(&f1);

        let parsed = parse_bif_bytes(buf).expect("synthetic BIF must parse");
        assert_eq!(parsed.frames.len(), 2);
        assert!((parsed.frames[0].timestamp_sec - 0.0).abs() < 1e-6);
        assert!((parsed.frames[1].timestamp_sec - 10.0).abs() < 1e-6);
        assert_eq!(
            &parsed.raw_bytes[parsed.frames[0].start_offset..parsed.frames[0].end_offset],
            &f0
        );
        assert_eq!(
            &parsed.raw_bytes[parsed.frames[1].start_offset..parsed.frames[1].end_offset],
            &f1
        );
    }
}
