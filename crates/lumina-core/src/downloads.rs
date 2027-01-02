use crate::emby::{EmbyClient, EmbyMediaItem};
use crate::fs_utils::AtomicJsonStore;
use crate::proxy::ProxyManager;
use crate::storage::StorageManager;
use crate::subtitle::SubtitleService;
use crate::traits::{spawn_core, CoreEventSink, CoreSpawner};
use futures_util::StreamExt;
use parking_lot::RwLock;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

const CANCEL_NONE: u8 = 0;
const CANCEL_PAUSE: u8 = 1;
const CANCEL_DELETE: u8 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub id: String,
    pub server_id: String,
    pub item_id: String,
    pub media_source_id: String,
    pub title: String,
    pub subtitle_label: Option<String>,
    pub item_snapshot: EmbyMediaItem,
    pub container: String,
    pub local_file_path: String,
    #[serde(default)]
    pub external_subtitle_paths: Vec<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    #[serde(default)]
    pub speed_bps: u64,
    /// "queued" | "downloading" | "paused" | "completed" | "failed"
    pub status: String,
    pub error_msg: Option<String>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingProgressSync {
    pub server_id: String,
    pub item_id: String,
    pub media_source_id: String,
    pub position_sec: f64,
    pub completed: bool,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PersistedDownloadsState {
    #[serde(default)]
    pub tasks: Vec<DownloadTask>,
    #[serde(default)]
    pub pending_syncs: Vec<PendingProgressSync>,
}

pub struct DownloadManager {
    event_sink: Arc<dyn CoreEventSink>,
    store: AtomicJsonStore,
    pub downloads_dir: PathBuf,
    state: RwLock<PersistedDownloadsState>,
    cancel_flags: RwLock<HashMap<String, Arc<AtomicU8>>>,
    worker_notify: Arc<Notify>,
    storage: Arc<StorageManager>,
    proxy: Arc<ProxyManager>,
    emby: Arc<EmbyClient>,
    subtitle: Arc<SubtitleService>,
}

impl DownloadManager {
    pub fn new(
        event_sink: Arc<dyn CoreEventSink>,
        spawner: Arc<dyn CoreSpawner>,
        storage: Arc<StorageManager>,
        proxy: Arc<ProxyManager>,
        emby: Arc<EmbyClient>,
        subtitle: Arc<SubtitleService>,
    ) -> Arc<Self> {
        let downloads_dir = storage.app_data_dir.join("downloads");
        let _ = fs::create_dir_all(&downloads_dir);
        let state_file = storage.app_data_dir.join("downloads.json");
        let existed = state_file.exists();
        let store = AtomicJsonStore::new(state_file);
        let (mut loaded, had_corrupt): (PersistedDownloadsState, bool) =
            store.load_or_backup_default();

        let mut mutated = false;
        for t in &mut loaded.tasks {
            t.speed_bps = 0;
            if t.status == "downloading" || t.status == "queued" {
                t.status = "paused".to_string();
                mutated = true;
            }
            if t.status == "completed" && !PathBuf::from(&t.local_file_path).exists() {
                t.status = "failed".to_string();
                t.error_msg = Some("本地缓存文件已被移除".to_string());
                mutated = true;
            }
        }

        let mgr = Arc::new(Self {
            event_sink,
            store,
            downloads_dir,
            state: RwLock::new(loaded),
            cancel_flags: RwLock::new(HashMap::new()),
            worker_notify: Arc::new(Notify::new()),
            storage,
            proxy,
            emby,
            subtitle,
        });
        if !existed || mutated || had_corrupt {
            mgr.persist();
        }

        let worker_mgr = mgr.clone();
        spawn_core(&spawner, async move {
            worker_mgr.run_queue_loop().await;
        });

        mgr
    }

    fn persist(&self) {
        let snap = self.state.read().clone();
        let _ = self.store.save_atomic(&snap);
    }

    fn emit_snapshot(&self) {
        let tasks = self.list_tasks();
        if let Ok(val) = serde_json::to_value(&tasks) {
            self.event_sink.emit_json("downloads-updated", val);
        }
    }

    pub fn list_tasks(&self) -> Vec<DownloadTask> {
        let filter = self.storage.config.read().settings.content_filter.clone();
        let tasks = self.state.read().tasks.clone();
        if !filter.enabled {
            return tasks;
        }
        tasks
            .into_iter()
            .filter(|t| {
                !filter.is_emby_item_hidden(&t.item_snapshot)
                    && !filter.is_text_blocked(&t.title)
            })
            .collect()
    }

    pub fn pending_sync_count(&self) -> usize {
        self.state.read().pending_syncs.len()
    }

    pub fn find_completed_download(
        &self,
        server_id: &str,
        item_id: &str,
        media_source_id: Option<&str>,
    ) -> Option<DownloadTask> {
        let filter = self.storage.config.read().settings.content_filter.clone();
        let guard = self.state.read();
        guard
            .tasks
            .iter()
            .find(|t| {
                t.status == "completed"
                    && t.server_id == server_id
                    && t.item_id == item_id
                    && media_source_id
                        .filter(|m| !m.is_empty())
                        .is_none_or(|m| t.media_source_id == m)
                    && (!filter.enabled
                        || (!filter.is_emby_item_hidden(&t.item_snapshot)
                            && !filter.is_text_blocked(&t.title)))
                    && PathBuf::from(&t.local_file_path).exists()
            })
            .cloned()
    }

    pub async fn enqueue_download(
        &self,
        server_id: &str,
        item_id: &str,
        preferred_media_source_id: Option<&str>,
    ) -> Result<DownloadTask, String> {
        let server = self
            .storage
            .get_server(server_id)
            .ok_or_else(|| "未找到当前服务器".to_string())?;
        let device_id = self.storage.device_id();

        let item = self
            .emby
            .get_item_detail(&server, &device_id, item_id)
            .await?;
        let resolved = self
            .emby
            .resolve_direct_playback(
                &server,
                &device_id,
                item_id,
                preferred_media_source_id,
                false,
            )
            .await?;

        let selected_source = resolved
            .media_sources
            .iter()
            .find(|m| m.id == resolved.media_source_id)
            .or_else(|| resolved.media_sources.first());

        let container = crate::emby::normalize_stream_container_ext(
            selected_source.and_then(|s| s.container.as_deref()),
            selected_source.and_then(|s| s.path.as_deref()),
        );

        let task_id = format!("{}_{}_{}", server_id, item_id, resolved.media_source_id);
        let safe_filename = sanitize_file_stem(&task_id);
        let final_path = self
            .downloads_dir
            .join(format!("{safe_filename}.{container}"));

        {
            let mut guard = self.state.write();
            if let Some(existing) = guard.tasks.iter_mut().find(|t| t.id == task_id) {
                if existing.status == "completed"
                    && PathBuf::from(&existing.local_file_path).exists()
                {
                    return Ok(existing.clone());
                }
                existing.status = "queued".to_string();
                existing.error_msg = None;
                let cloned = existing.clone();
                drop(guard);
                self.persist();
                self.emit_snapshot();
                self.worker_notify.notify_one();
                return Ok(cloned);
            }
        }

        let (title, subtitle_label) = if item.item_type == "Episode" {
            let s_num = item.parent_index_number.unwrap_or(1);
            let e_num = item.index_number.unwrap_or(1);
            let main = item
                .series_name
                .clone()
                .unwrap_or_else(|| item.name.clone());
            (main, Some(format!("S{s_num:02}E{e_num:02} · {}", item.name)))
        } else {
            (
                item.name.clone(),
                item.production_year.map(|y| y.to_string()),
            )
        };

        let task = DownloadTask {
            id: task_id,
            server_id: server_id.to_string(),
            item_id: item_id.to_string(),
            media_source_id: resolved.media_source_id.clone(),
            title,
            subtitle_label,
            item_snapshot: item,
            container,
            local_file_path: final_path.display().to_string(),
            external_subtitle_paths: Vec::new(),
            downloaded_bytes: 0,
            total_bytes: resolved.file_size.unwrap_or(0),
            speed_bps: 0,
            status: "queued".to_string(),
            error_msg: None,
            created_at_ms: now_ms(),
        };

        self.state.write().tasks.insert(0, task.clone());
        self.persist();
        self.emit_snapshot();
        self.worker_notify.notify_one();
        Ok(task)
    }

    pub fn pause_task(&self, task_id: &str) -> Vec<DownloadTask> {
        if let Some(flag) = self.cancel_flags.read().get(task_id) {
            let _ = flag.compare_exchange(
                CANCEL_NONE,
                CANCEL_PAUSE,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
        {
            let mut guard = self.state.write();
            if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task_id) {
                if t.status == "downloading" || t.status == "queued" {
                    t.status = "paused".to_string();
                    t.speed_bps = 0;
                }
            }
        }
        self.persist();
        self.emit_snapshot();
        self.list_tasks()
    }

    pub fn resume_task(&self, task_id: &str) -> Vec<DownloadTask> {
        {
            let mut guard = self.state.write();
            if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task_id) {
                if t.status == "paused" || t.status == "failed" {
                    t.status = "queued".to_string();
                    t.error_msg = None;
                }
            }
        }
        self.persist();
        self.emit_snapshot();
        self.worker_notify.notify_one();
        self.list_tasks()
    }

    pub fn delete_task(&self, task_id: &str) -> Vec<DownloadTask> {
        let was_active_worker = if let Some(flag) = self.cancel_flags.read().get(task_id) {
            flag.store(CANCEL_DELETE, Ordering::SeqCst);
            true
        } else {
            false
        };

        let removed_opt = {
            let mut guard = self.state.write();
            let pos = guard.tasks.iter().position(|x| x.id == task_id);
            pos.map(|idx| guard.tasks.remove(idx))
        };

        // If no background worker currently holds an open file handle on `.part`, remove immediately;
        // if an active worker IS running, the worker itself removes `.part` & subtitles right after `drop(file)`!
        if !was_active_worker {
            if let Some(removed) = removed_opt {
                cleanup_task_artifacts(&removed.local_file_path, &removed.external_subtitle_paths);
            }
        }

        self.persist();
        self.emit_snapshot();
        self.list_tasks()
    }

    pub fn record_local_and_queue_sync(
        &self,
        server_id: &str,
        item_id: &str,
        media_source_id: &str,
        position_sec: f64,
        queue_deferred: bool,
    ) {
        let ticks = (position_sec.max(0.0) * 10_000_000.0) as i64;
        let mut changed = false;
        {
            let mut guard = self.state.write();
            for task in &mut guard.tasks {
                if task.server_id == server_id && task.item_id == item_id {
                    task.item_snapshot.user_data.playback_position_ticks = ticks;
                    if let Some(rt) = task.item_snapshot.run_time_ticks {
                        if rt > 0 && ticks >= (rt * 93 / 100) {
                            task.item_snapshot.user_data.played = true;
                        }
                    }
                    changed = true;
                }
            }

            if queue_deferred {
                let completed = guard
                    .tasks
                    .iter()
                    .find(|t| t.server_id == server_id && t.item_id == item_id)
                    .and_then(|t| t.item_snapshot.run_time_ticks)
                    .is_some_and(|rt| rt > 0 && ticks >= (rt * 93 / 100));

                guard
                    .pending_syncs
                    .retain(|p| !(p.server_id == server_id && p.item_id == item_id));
                guard.pending_syncs.push(PendingProgressSync {
                    server_id: server_id.to_string(),
                    item_id: item_id.to_string(),
                    media_source_id: media_source_id.to_string(),
                    position_sec: position_sec.max(0.0),
                    completed,
                    updated_at_ms: now_ms(),
                });
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
    }

    pub async fn flush_pending_syncs(&self) -> usize {
        let pending = self.state.read().pending_syncs.clone();
        if pending.is_empty() {
            return 0;
        }
        let device_id = self.storage.device_id();
        let mut synced_keys: Vec<(String, String)> = Vec::new();

        for item in pending {
            let Some(server) = self.storage.get_server(&item.server_id) else {
                synced_keys.push((item.server_id, item.item_id));
                continue;
            };
            let ok = self
                .emby
                .report_offline_progress_flush(
                    &server,
                    &device_id,
                    &item.item_id,
                    &item.media_source_id,
                    item.position_sec,
                    item.completed,
                )
                .await
                .is_ok();

            if ok {
                synced_keys.push((item.server_id, item.item_id));
            }
        }

        if !synced_keys.is_empty() {
            {
                let mut guard = self.state.write();
                guard.pending_syncs.retain(|p| {
                    !synced_keys
                        .iter()
                        .any(|(s, i)| s == &p.server_id && i == &p.item_id)
                });
            }
            self.persist();
        }
        synced_keys.len()
    }

    async fn run_queue_loop(self: Arc<Self>) {
        loop {
            let next_task = {
                let mut guard = self.state.write();
                if let Some(t) = guard.tasks.iter_mut().find(|t| t.status == "queued") {
                    t.status = "downloading".to_string();
                    t.speed_bps = 0;
                    t.error_msg = None;
                    Some(t.clone())
                } else {
                    None
                }
            };

            let Some(task) = next_task else {
                self.worker_notify.notified().await;
                continue;
            };

            // Register cancel_flag BEFORE disk persist so a concurrent `delete_task` during
            // `persist()` always observes the active worker and cannot leave an orphan download.
            let cancel_flag = Arc::new(AtomicU8::new(CANCEL_NONE));
            self.cancel_flags
                .write()
                .insert(task.id.clone(), cancel_flag.clone());

            // Verify task wasn't removed in the tiny window before `cancel_flags` registration
            if !self.state.read().tasks.iter().any(|t| t.id == task.id) {
                self.cancel_flags.write().remove(&task.id);
                cleanup_task_artifacts(&task.local_file_path, &task.external_subtitle_paths);
                continue;
            }

            self.persist();
            self.emit_snapshot();

            let mut sub_paths_tracker: Vec<String> = task.external_subtitle_paths.clone();
            let result = self
                .execute_single_download(&task, cancel_flag.clone(), &mut sub_paths_tracker)
                .await;
            self.cancel_flags.write().remove(&task.id);

            let cancel_mode = cancel_flag.load(Ordering::SeqCst);
            if cancel_mode == CANCEL_DELETE {
                // File handle is now 100% closed (`drop(file)` completed inside execute_single_download),
                // so Windows allows deleting the multi-GB `.part` file without sharing violation!
                cleanup_task_artifacts(&task.local_file_path, &sub_paths_tracker);
                continue;
            }
            if cancel_mode == CANCEL_PAUSE {
                continue;
            }

            {
                let mut guard = self.state.write();
                if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task.id) {
                    t.speed_bps = 0;
                    t.external_subtitle_paths = sub_paths_tracker;
                    match result {
                        Ok(()) => {
                            t.status = "completed".to_string();
                            if t.total_bytes < t.downloaded_bytes {
                                t.total_bytes = t.downloaded_bytes;
                            }
                            t.error_msg = None;
                        }
                        Err(err) => {
                            t.status = "failed".to_string();
                            t.error_msg = Some(err);
                        }
                    }
                }
            }
            self.persist();
            self.emit_snapshot();
        }
    }

    async fn execute_single_download(
        &self,
        task: &DownloadTask,
        cancel_flag: Arc<AtomicU8>,
        saved_subs_out: &mut Vec<String>,
    ) -> Result<(), String> {
        let server = self
            .storage
            .get_server(&task.server_id)
            .ok_or_else(|| "未找到所属服务器配置".to_string())?;
        let device_id = self.storage.device_id();

        let resolved = self
            .emby
            .resolve_direct_playback(
                &server,
                &device_id,
                &task.item_id,
                Some(&task.media_source_id),
                false,
            )
            .await?;

        // Pre-download external subtitles & immediately persist paths to task record so failures never orphan subtitle files
        saved_subs_out.clear();
        for sub in &resolved.external_subtitles {
            if cancel_flag.load(Ordering::Relaxed) != CANCEL_NONE {
                return Err("已取消".to_string());
            }
            let codec = sub.codec.as_deref().unwrap_or("srt");
            if let Ok(p) = self
                .subtitle
                .fetch_emby_external_subtitle(
                    &server,
                    &task.item_id,
                    &resolved.media_source_id,
                    sub.index,
                    codec,
                    &self.downloads_dir,
                )
                .await
            {
                saved_subs_out.push(p.display().to_string());
            }
        }

        if !saved_subs_out.is_empty() {
            {
                let mut guard = self.state.write();
                if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task.id) {
                    t.external_subtitle_paths = saved_subs_out.clone();
                }
            }
            self.persist();
        }

        let part_path = PathBuf::from(format!("{}.part", task.local_file_path));
        let mut existing_len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let resp = self
            .proxy
            .open_binary_download_stream(
                &resolved.direct_stream_url,
                &resolved.user_agent,
                resolved.stream_auth_header.as_deref(),
                existing_len,
            )
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(format!("下载流请求返回 HTTP {}", status));
        }

        if existing_len > 0 && status.as_u16() == 200 {
            existing_len = 0;
        }

        let total_bytes = extract_total_size(resp.headers(), existing_len)
            .or(resolved.file_size)
            .unwrap_or(task.total_bytes);

        let mut file = if existing_len > 0 {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await
                .map_err(|e| format!("打开断点缓存文件失败: {e}"))?
        } else {
            tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| format!("创建本地下载文件失败: {e}"))?
        };

        let mut downloaded = existing_len;
        let mut window_bytes = 0u64;
        let mut window_start = Instant::now();
        let mut last_emit = Instant::now();

        {
            let mut guard = self.state.write();
            if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task.id) {
                t.downloaded_bytes = downloaded;
                if total_bytes > 0 {
                    t.total_bytes = total_bytes;
                }
            }
        }
        self.emit_snapshot();

        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            if cancel_flag.load(Ordering::Relaxed) != CANCEL_NONE {
                let _ = file.flush().await;
                drop(file);
                return Err("已中断".to_string());
            }

            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    drop(file);
                    return Err(format!("网络传输中断: {e}"));
                }
            };
            if let Err(e) = file.write_all(&chunk).await {
                drop(file);
                return Err(format!("写入磁盘失败: {e}"));
            }

            let n = chunk.len() as u64;
            downloaded += n;
            window_bytes += n;

            if last_emit.elapsed() >= Duration::from_millis(360) {
                let elapsed_sec = window_start.elapsed().as_secs_f64().max(0.05);
                let speed = (window_bytes as f64 / elapsed_sec) as u64;
                window_bytes = 0;
                window_start = Instant::now();
                last_emit = Instant::now();

                {
                    let mut guard = self.state.write();
                    if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task.id) {
                        t.downloaded_bytes = downloaded;
                        if total_bytes > 0 {
                            t.total_bytes = total_bytes;
                        }
                        t.speed_bps = speed;
                    }
                }
                self.emit_snapshot();
            }
        }

        let _ = file.flush().await;
        drop(file);

        if cancel_flag.load(Ordering::Relaxed) != CANCEL_NONE {
            return Err("已中断".to_string());
        }

        let final_path = PathBuf::from(&task.local_file_path);
        if final_path.exists() {
            let _ = tokio::fs::remove_file(&final_path).await;
        }
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|e| format!("完成下载重命名失败: {e}"))?;

        {
            let mut guard = self.state.write();
            if let Some(t) = guard.tasks.iter_mut().find(|x| x.id == task.id) {
                t.downloaded_bytes = downloaded;
                if t.total_bytes < downloaded {
                    t.total_bytes = downloaded;
                }
            }
        }

        Ok(())
    }
}

fn cleanup_task_artifacts(local_file_path: &str, subtitle_paths: &[String]) {
    let final_p = PathBuf::from(local_file_path);
    let part_p = PathBuf::from(format!("{local_file_path}.part"));
    let _ = fs::remove_file(&final_p);
    let _ = fs::remove_file(&part_p);
    for sp in subtitle_paths {
        let _ = fs::remove_file(sp);
    }
}

fn extract_total_size(headers: &reqwest::header::HeaderMap, offset: u64) -> Option<u64> {
    if let Some(cr) = headers.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((_, total_str)) = cr.rsplit_once('/') {
            if let Ok(total) = total_str.trim().parse::<u64>() {
                return Some(total);
            }
        }
    }
    headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .map(|cl| cl + offset)
}

fn sanitize_file_stem(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
