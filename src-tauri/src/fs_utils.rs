use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Thread-safe atomic JSON file store that:
/// 1. Serializes concurrent writers via an internal `Mutex<()>`
/// 2. Writes to a unique `*.<uuid>.tmp` file + `sync_all()` before atomic `rename`
/// 3. Backs up corrupt/unparseable JSON files as `*.corrupt.<ts>.bak` instead of silently clobbering user data
pub struct AtomicJsonStore {
    path: PathBuf,
    write_lock: Mutex<()>,
}

impl AtomicJsonStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            write_lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads `T` from disk if the file exists.
    /// Returns `(value, had_corruption)`. If the file exists but fails JSON parsing,
    /// preserves a `.corrupt.<epoch_sec>.bak` copy before returning `T::default()`.
    pub fn load_or_backup_default<T>(&self) -> (T, bool)
    where
        T: DeserializeOwned + Default,
    {
        if !self.path.exists() {
            return (T::default(), false);
        }

        match fs::read_to_string(&self.path) {
            Ok(raw) if !raw.trim().is_empty() => match serde_json::from_str::<T>(&raw) {
                Ok(parsed) => (parsed, false),
                Err(err) => {
                    self.backup_corrupt_file(&format!("JSON parse error: {err}"));
                    (T::default(), true)
                }
            },
            Ok(_) => {
                // Empty 0-byte file from an interrupted external edit
                self.backup_corrupt_file("empty JSON file");
                (T::default(), true)
            }
            Err(err) => {
                eprintln!(
                    "[Lumina] Warning: failed reading {}: {err}",
                    self.path.display()
                );
                (T::default(), true)
            }
        }
    }

    fn backup_corrupt_file(&self, reason: &str) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("state.json");
        let bak_name = format!("{file_name}.corrupt.{ts}.bak");
        let bak_path = self.path.with_file_name(bak_name);
        if fs::copy(&self.path, &bak_path).is_ok() {
            eprintln!(
                "[Lumina] Backed up corrupt config ({reason}) to {}",
                bak_path.display()
            );
        }
    }

    pub fn save_atomic<T: Serialize>(&self, value: &T) -> Result<(), String> {
        let _guard = self.write_lock.lock();
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let json = serde_json::to_vec_pretty(value)
            .map_err(|e| format!("Serialize JSON failed ({}): {e}", self.path.display()))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("data.json");
        let unique_tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4().simple());
        let tmp_path = self.path.with_file_name(unique_tmp_name);

        {
            let mut file = File::create(&tmp_path)
                .map_err(|e| format!("Create temp JSON failed ({}): {e}", tmp_path.display()))?;
            file.write_all(&json)
                .map_err(|e| format!("Write temp JSON failed: {e}"))?;
            let _ = file.sync_all();
        }

        match fs::rename(&tmp_path, &self.path) {
            Ok(()) => Ok(()),
            Err(_) => {
                // Fallback on Windows if destination briefly held by antivirus scanner
                std::thread::sleep(std::time::Duration::from_millis(25));
                let res = fs::rename(&tmp_path, &self.path);
                if res.is_err() {
                    let _ = fs::remove_file(&tmp_path);
                }
                res.map_err(|e| format!("Atomic rename failed ({}): {e}", self.path.display()))
            }
        }
    }
}

/// Enforces an mtime-based LRU total disk budget across cache directories (e.g., images + trickplay + subtitles).
/// When total size exceeds `max_total_bytes`, evicts oldest modified files down to 85% of the cap.
pub fn enforce_dirs_lru_budget(dirs: &[&Path], max_total_bytes: u64) -> u64 {
    let mut entries_list: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_bytes = 0u64;

    for dir in dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            total_bytes = total_bytes.saturating_add(len);
            entries_list.push((entry.path(), len, mtime));
        }
    }

    if total_bytes <= max_total_bytes {
        return total_bytes;
    }

    // Sort oldest modified first
    entries_list.sort_by_key(|(_, _, mtime)| *mtime);
    let target_bytes = (max_total_bytes * 85) / 100;

    for (path, len, _) in entries_list {
        if total_bytes <= target_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
        }
    }

    total_bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::sync::Arc;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    struct SampleCfg {
        count: usize,
        label: String,
    }

    #[test]
    fn test_corrupt_json_is_backed_up_not_clobbered_silently() {
        let dir = std::env::temp_dir().join(format!("lumina_fs_test_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        fs::write(&cfg_path, b"{ invalid json !!! ").unwrap();

        let store = AtomicJsonStore::new(cfg_path.clone());
        let (loaded, had_corrupt): (SampleCfg, bool) = store.load_or_backup_default();
        assert!(had_corrupt);
        assert_eq!(loaded, SampleCfg::default());

        // Verify a .corrupt.*.bak file was created with the original content preserved!
        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt."))
            .collect();
        assert_eq!(backups.len(), 1);
        let bak_text = fs::read_to_string(backups[0].path()).unwrap();
        assert_eq!(bak_text, "{ invalid json !!! ");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_concurrent_atomic_saves_never_race_or_corrupt() {
        let dir = std::env::temp_dir().join(format!("lumina_race_test_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(AtomicJsonStore::new(dir.join("state.json")));

        let mut handles = Vec::new();
        for i in 0..16 {
            let st = store.clone();
            handles.push(std::thread::spawn(move || {
                st.save_atomic(&SampleCfg {
                    count: i,
                    label: format!("worker_{i}"),
                })
                .expect("concurrent atomic save must succeed");
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let (final_val, had_corrupt): (SampleCfg, bool) = store.load_or_backup_default();
        assert!(!had_corrupt);
        assert!(final_val.label.starts_with("worker_"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_lru_cache_budget_evicts_oldest_files() {
        let dir = std::env::temp_dir().join(format!("lumina_lru_test_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();

        let f1 = dir.join("old.img");
        let f2 = dir.join("mid.img");
        let f3 = dir.join("new.img");
        fs::write(&f1, vec![1u8; 4000]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f2, vec![2u8; 4000]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f3, vec![3u8; 4000]).unwrap();

        let remaining = enforce_dirs_lru_budget(&[dir.as_path()], 9000);
        assert!(remaining <= 9000);
        assert!(!f1.exists(), "Oldest file should be evicted first");
        assert!(f3.exists(), "Newest file must be retained");

        let _ = fs::remove_dir_all(&dir);
    }
}
