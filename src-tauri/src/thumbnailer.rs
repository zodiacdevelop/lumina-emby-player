use crate::mpv::{
    LibMpvApi, MpvRenderParam, MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_NONE,
    MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_SHUTDOWN, MPV_EVENT_START_FILE,
};
use parking_lot::{Condvar, Mutex, RwLock};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

const MPV_RENDER_PARAM_INVALID: c_int = 0;
const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;

const THUMB_WIDTH: usize = 240; // 240 * 4 = 960 bytes stride (exact multiple of 64 bytes for AVX2 SIMD)
const MAX_THUMB_HEIGHT: usize = 160;
const MAX_CACHED_FRAMES: usize = 180;

#[repr(C, align(64))]
struct AlignedPixelScratch([u8; THUMB_WIDTH * MAX_THUMB_HEIGHT * 4]);

#[derive(Clone)]
struct ThumbSource {
    gen: u64,
    stream_url: String,
    user_agent: String,
}

struct ThumbJob {
    gen: u64,
    bucket_sec: u32,
    target_sec: f64,
    height: usize,
    reply: oneshot::Sender<Option<String>>,
}

struct RenderWakeState {
    frame_ready: AtomicBool,
    mpv_ctx: *mut c_void,
    wakeup_fn: unsafe extern "C" fn(*mut c_void),
}

unsafe impl Send for RenderWakeState {}
unsafe impl Sync for RenderWakeState {}

unsafe extern "C" fn on_render_update(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    let st = &*(cb_ctx as *const RenderWakeState);
    st.frame_ready.store(true, Ordering::SeqCst);
    (st.wakeup_fn)(st.mpv_ctx);
}

pub struct MpvThumbnailer {
    current_gen: Arc<AtomicU64>,
    source: Arc<Mutex<Option<ThumbSource>>>,
    pending_job: Arc<Mutex<Option<ThumbJob>>>,
    condvar: Arc<Condvar>,
    bmp_cache: Arc<RwLock<HashMap<String, Vec<u8>>>>,
    cache_order: Arc<Mutex<VecDeque<String>>>,
    shutdown: Arc<AtomicBool>,
}

impl MpvThumbnailer {
    pub(crate) fn new(api: Arc<LibMpvApi>) -> Arc<Self> {
        let current_gen = Arc::new(AtomicU64::new(0));
        let source = Arc::new(Mutex::new(None));
        let pending_job = Arc::new(Mutex::new(None));
        let condvar = Arc::new(Condvar::new());
        let bmp_cache = Arc::new(RwLock::new(HashMap::new()));
        let cache_order = Arc::new(Mutex::new(VecDeque::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let mgr = Arc::new(Self {
            current_gen: current_gen.clone(),
            source: source.clone(),
            pending_job: pending_job.clone(),
            condvar: condvar.clone(),
            bmp_cache: bmp_cache.clone(),
            cache_order: cache_order.clone(),
            shutdown: shutdown.clone(),
        });

        std::thread::Builder::new()
            .name("lumina-mpv-thumbnailer".to_string())
            .spawn(move || {
                run_thumbnail_worker(
                    api,
                    current_gen,
                    source,
                    pending_job,
                    condvar,
                    bmp_cache,
                    cache_order,
                    shutdown,
                );
            })
            .ok();

        mgr
    }

    pub fn set_source(&self, stream_url: String, user_agent: String) {
        let next_gen = self.current_gen.fetch_add(1, Ordering::SeqCst) + 1;
        *self.source.lock() = Some(ThumbSource {
            gen: next_gen,
            stream_url,
            user_agent,
        });
        *self.pending_job.lock() = None;
        self.bmp_cache.write().clear();
        self.cache_order.lock().clear();
        self.condvar.notify_all();
    }

    pub fn clear_source(&self) {
        self.current_gen.fetch_add(1, Ordering::SeqCst);
        *self.source.lock() = None;
        *self.pending_job.lock() = None;
        self.bmp_cache.write().clear();
        self.cache_order.lock().clear();
        self.condvar.notify_all();
    }

    pub fn get_cached_bmp(&self, key: &str) -> Option<Vec<u8>> {
        self.bmp_cache.read().get(key).cloned()
    }

    /// Requests a keyframe thumbnail at `target_sec` using a single-slot latest-wins mailbox
    /// so rapid mouse scrubbing across the timeline never builds up a backlog of stale seeks.
    pub async fn request_thumbnail(
        &self,
        target_sec: f64,
        bucket_step_sec: u32,
        video_width: i64,
        video_height: i64,
    ) -> Option<String> {
        let src = self.source.lock().clone()?;
        let step = bucket_step_sec.max(1);
        let clamped_sec = target_sec.max(0.0);
        let bucket_sec = ((clamped_sec / step as f64).floor() as u32) * step;
        let cache_key = format!("g{}_t{}", src.gen, bucket_sec);

        if self.bmp_cache.read().contains_key(&cache_key) {
            return Some(cache_key);
        }

        let target_h = if video_width > 0 && video_height > 0 {
            let raw_h = ((THUMB_WIDTH as f64 * video_height as f64) / video_width as f64).round()
                as usize;
            raw_h.clamp(92, 148) & !1
        } else {
            136
        };

        let (tx, rx) = oneshot::channel();
        {
            // Overwrite any superseded queued job (its dropped Sender resolves to None immediately)
            let mut slot = self.pending_job.lock();
            *slot = Some(ThumbJob {
                gen: src.gen,
                bucket_sec,
                target_sec: clamped_sec,
                height: target_h,
                reply: tx,
            });
            self.condvar.notify_one();
        }

        rx.await.ok().flatten()
    }
}

impl Drop for MpvThumbnailer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.condvar.notify_all();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_thumbnail_worker(
    api: Arc<LibMpvApi>,
    current_gen: Arc<AtomicU64>,
    source: Arc<Mutex<Option<ThumbSource>>>,
    pending_job: Arc<Mutex<Option<ThumbJob>>>,
    condvar: Arc<Condvar>,
    bmp_cache: Arc<RwLock<HashMap<String, Vec<u8>>>>,
    cache_order: Arc<Mutex<VecDeque<String>>>,
    shutdown: Arc<AtomicBool>,
) {
    let raw_ctx = unsafe { (api.create)() };
    if raw_ctx.is_null() {
        return;
    }

    let set_opt = |k: &str, v: &str| {
        if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
            unsafe {
                let _ = (api.set_option_string)(raw_ctx, ck.as_ptr(), cv.as_ptr());
            }
        }
    };

    // Ultra-lightweight headless single-keyframe decoder profile
    set_opt("vo", "libmpv");
    set_opt("vid", "auto");
    set_opt("aid", "no");
    set_opt("sid", "no");
    set_opt("sub-auto", "no");
    set_opt("audio-file-auto", "no");
    set_opt("pause", "yes");
    set_opt("keep-open", "yes");
    set_opt("hr-seek", "no");
    set_opt("hwdec", "no");
    set_opt("vd-lavc-fast", "yes");
    set_opt("vd-lavc-skiploopfilter", "nonref");
    set_opt("vd-lavc-threads", "2");
    set_opt("sws-fast", "yes");
    set_opt("cache", "yes");
    set_opt("demuxer-max-bytes", "4MiB");
    set_opt("demuxer-max-back-bytes", "512KiB");
    set_opt("demuxer-readahead-secs", "0.25");
    set_opt("video-timing-offset", "0");
    set_opt("osc", "no");
    set_opt("osd-level", "0");
    set_opt("terminal", "no");
    set_opt("msg-level", "all=no");

    if unsafe { (api.initialize)(raw_ctx) } < 0 {
        unsafe { (api.terminate_destroy)(raw_ctx) };
        return;
    }

    let mut render_ctx: *mut c_void = std::ptr::null_mut();
    let mut create_params = [
        MpvRenderParam {
            param_type: MPV_RENDER_PARAM_API_TYPE,
            data: b"sw\0".as_ptr() as *mut c_void,
        },
        MpvRenderParam {
            param_type: MPV_RENDER_PARAM_INVALID,
            data: std::ptr::null_mut(),
        },
    ];

    let rc =
        unsafe { (api.render_context_create)(&mut render_ctx, raw_ctx, create_params.as_mut_ptr()) };
    if rc < 0 || render_ctx.is_null() {
        unsafe { (api.terminate_destroy)(raw_ctx) };
        return;
    }

    let wake_state = Box::into_raw(Box::new(RenderWakeState {
        frame_ready: AtomicBool::new(false),
        mpv_ctx: raw_ctx,
        wakeup_fn: api.wakeup,
    }));

    unsafe {
        (api.render_context_set_update_callback)(
            render_ctx,
            Some(on_render_update),
            wake_state as *mut c_void,
        );
    }

    let mut scratch = Box::new(AlignedPixelScratch([0u8; THUMB_WIDTH * MAX_THUMB_HEIGHT * 4]));
    let mut loaded_gen: Option<u64> = None;

    while !shutdown.load(Ordering::Relaxed) {
        let job_opt = {
            let mut guard = pending_job.lock();
            if guard.is_none() {
                // If active playback stopped, release open file/network handle on idle secondary mpv
                if source.lock().is_none() && loaded_gen.is_some() {
                    let _ = mpv_cmd(&api, raw_ctx, &["stop"]);
                    loaded_gen = None;
                }
                condvar.wait_for(&mut guard, Duration::from_millis(400));
            }
            guard.take()
        };

        let Some(job) = job_opt else {
            // Drain idle events so mpv internal event ring never overflows
            drain_events(&api, raw_ctx);
            continue;
        };

        if current_gen.load(Ordering::SeqCst) != job.gen {
            let _ = job.reply.send(None);
            continue;
        }

        let cache_key = format!("g{}_t{}", job.gen, job.bucket_sec);
        if bmp_cache.read().contains_key(&cache_key) {
            let _ = job.reply.send(Some(cache_key));
            continue;
        }

        let Some(src) = source.lock().clone().filter(|s| s.gen == job.gen) else {
            let _ = job.reply.send(None);
            continue;
        };

        let need_load = loaded_gen != Some(job.gen);
        let ready = if need_load {
            loaded_gen = None;
            drain_events(&api, raw_ctx);
            unsafe { (*wake_state).frame_ready.store(false, Ordering::SeqCst) };
            let _ = unsafe { (api.render_context_update)(render_ctx) };

            set_prop_str(&api, raw_ctx, "user-agent", &src.user_agent);
            set_prop_str(&api, raw_ctx, "pause", "yes");
            if job.target_sec > 0.5 {
                set_prop_str(&api, raw_ctx, "start", &format!("+{:.2}", job.target_sec));
            } else {
                set_prop_str(&api, raw_ctx, "start", "none");
            }

            if mpv_cmd(&api, raw_ctx, &["loadfile", &src.stream_url, "replace"]).is_err() {
                false
            } else {
                let ok = wait_for_frame_ready(
                    &api,
                    raw_ctx,
                    render_ctx,
                    wake_state,
                    &current_gen,
                    job.gen,
                    true,
                    Duration::from_millis(6500),
                );
                if ok {
                    loaded_gen = Some(job.gen);
                    set_prop_str(&api, raw_ctx, "start", "none");
                }
                ok
            }
        } else {
            drain_events(&api, raw_ctx);
            unsafe { (*wake_state).frame_ready.store(false, Ordering::SeqCst) };
            let _ = unsafe { (api.render_context_update)(render_ctx) };

            if mpv_cmd(
                &api,
                raw_ctx,
                &[
                    "seek",
                    &format!("{:.2}", job.target_sec),
                    "absolute",
                    "keyframes",
                ],
            )
            .is_err()
            {
                false
            } else {
                wait_for_frame_ready(
                    &api,
                    raw_ctx,
                    render_ctx,
                    wake_state,
                    &current_gen,
                    job.gen,
                    false,
                    Duration::from_millis(4000),
                )
            }
        };

        if !ready || current_gen.load(Ordering::SeqCst) != job.gen {
            let _ = job.reply.send(None);
            continue;
        }

        // Render scaled SDR-mapped BGR0 thumbnail into 64-byte aligned scratch buffer
        let h = job.height.clamp(92, MAX_THUMB_HEIGHT) & !1;
        let mut dims: [c_int; 2] = [THUMB_WIDTH as c_int, h as c_int];
        let mut stride: usize = THUMB_WIDTH * 4;
        let mut block_for_time: c_int = 0;

        let mut render_params = [
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_SW_SIZE,
                data: dims.as_mut_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_SW_FORMAT,
                data: b"bgr0\0".as_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_SW_STRIDE,
                data: &mut stride as *mut usize as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_SW_POINTER,
                data: scratch.0.as_mut_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: &mut block_for_time as *mut c_int as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];

        let render_rc =
            unsafe { (api.render_context_render)(render_ctx, render_params.as_mut_ptr()) };
        if render_rc < 0 {
            let _ = job.reply.send(None);
            continue;
        }

        let pixel_bytes_len = stride * h;
        let bmp_bytes = encode_top_down_bmp32(THUMB_WIDTH as u32, h as u32, &scratch.0[..pixel_bytes_len]);

        {
            let mut cache_w = bmp_cache.write();
            let mut order_w = cache_order.lock();
            if !cache_w.contains_key(&cache_key) {
                if order_w.len() >= MAX_CACHED_FRAMES {
                    if let Some(evicted) = order_w.pop_front() {
                        cache_w.remove(&evicted);
                    }
                }
                order_w.push_back(cache_key.clone());
            }
            cache_w.insert(cache_key.clone(), bmp_bytes);
        }

        let _ = job.reply.send(Some(cache_key));
    }

    unsafe {
        (api.render_context_set_update_callback)(render_ctx, None, std::ptr::null_mut());
        (api.render_context_free)(render_ctx);
        (api.terminate_destroy)(raw_ctx);
        drop(Box::from_raw(wake_state));
    }
}

#[allow(clippy::too_many_arguments)]
fn wait_for_frame_ready(
    api: &LibMpvApi,
    raw_ctx: *mut c_void,
    render_ctx: *mut c_void,
    wake_state: *mut RenderWakeState,
    current_gen: &AtomicU64,
    expected_gen: u64,
    expect_new_file_start: bool,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    let mut saw_new_start = !expect_new_file_start;
    let mut saw_restart = false;
    let mut saw_render_flag = false;

    while Instant::now() < deadline {
        if current_gen.load(Ordering::Relaxed) != expected_gen {
            return false;
        }

        if unsafe { (*wake_state).frame_ready.swap(false, Ordering::SeqCst) } {
            let flags = unsafe { (api.render_context_update)(render_ctx) };
            if (flags & 1) != 0 && saw_new_start {
                saw_render_flag = true;
            }
        }

        if saw_new_start && saw_restart && saw_render_flag {
            return true;
        }

        let ev_ptr = unsafe { (api.wait_event)(raw_ctx, 0.025) };
        if ev_ptr.is_null() {
            continue;
        }
        let ev = unsafe { &*ev_ptr };
        match ev.event_id {
            MPV_EVENT_NONE => {
                if saw_new_start && saw_restart {
                    let flags = unsafe { (api.render_context_update)(render_ctx) };
                    if (flags & 1) != 0 || saw_render_flag {
                        return true;
                    }
                }
            }
            MPV_EVENT_SHUTDOWN => {
                return false;
            }
            MPV_EVENT_START_FILE => {
                saw_new_start = true;
                saw_restart = false;
                saw_render_flag = false;
            }
            MPV_EVENT_END_FILE => {
                // Ignore END_FILE emitted for the previous file being replaced before START_FILE!
                if saw_new_start {
                    return false;
                }
            }
            MPV_EVENT_FILE_LOADED => {
                saw_new_start = true;
            }
            MPV_EVENT_PLAYBACK_RESTART => {
                if saw_new_start {
                    saw_restart = true;
                    let flags = unsafe { (api.render_context_update)(render_ctx) };
                    if (flags & 1) != 0 || saw_render_flag {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }

    saw_new_start && (saw_render_flag || saw_restart)
}

fn drain_events(api: &LibMpvApi, raw_ctx: *mut c_void) {
    for _ in 0..64 {
        let ev_ptr = unsafe { (api.wait_event)(raw_ctx, 0.0) };
        if ev_ptr.is_null() {
            break;
        }
        let ev = unsafe { &*ev_ptr };
        if ev.event_id == MPV_EVENT_NONE {
            break;
        }
    }
}

fn set_prop_str(api: &LibMpvApi, raw_ctx: *mut c_void, key: &str, val: &str) {
    if let (Ok(ck), Ok(cv)) = (CString::new(key), CString::new(val)) {
        unsafe {
            let _ = (api.set_property_string)(raw_ctx, ck.as_ptr(), cv.as_ptr());
        }
    }
}

fn mpv_cmd(api: &LibMpvApi, raw_ctx: *mut c_void, args: &[&str]) -> Result<(), String> {
    let cstrings: Vec<CString> = args
        .iter()
        .map(|s| CString::new(*s).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|cs| cs.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    let rc = unsafe { (api.command)(raw_ctx, ptrs.as_ptr()) };
    if rc < 0 {
        Err(api.err_msg(rc))
    } else {
        Ok(())
    }
}

/// Wraps raw BGR0 top-down pixels in a 54-byte uncompressed 32-bit Windows BMP header (zero pixel conversion!)
fn encode_top_down_bmp32(width: u32, height: u32, bgr0_pixels: &[u8]) -> Vec<u8> {
    let header_size = 54u32;
    let file_size = header_size + bgr0_pixels.len() as u32;
    let mut out = Vec::with_capacity(file_size as usize);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // Negative height = top-down scanline order!
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes = 1
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount = 32 (BGRX)
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB = 0
    out.extend_from_slice(&(bgr0_pixels.len() as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    out.extend_from_slice(bgr0_pixels);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpv::locate_libmpv_library;

    #[tokio::test]
    async fn test_live_mpv_sw_thumbnailer_renders_real_frames() {
        let Some(dll) = locate_libmpv_library(None) else {
            #[cfg(windows)]
            panic!("resources/libmpv-2.dll must exist for Windows unit test");
            #[cfg(not(windows))]
            {
                eprintln!("Skipping live libmpv thumbnailer test: libmpv dylib not found in test runner");
                return;
            }
        };
        let api = Arc::new(LibMpvApi::load(&dll).expect("load platform libmpv"));
        let thumb = MpvThumbnailer::new(api);

        // Use FFmpeg lavfi synthetic testsrc built directly into libmpv-2.dll!
        thumb.set_source(
            "av://lavfi:testsrc=duration=30:size=1280x720:rate=24".to_string(),
            "LuminaTest/1.0".to_string(),
        );

        let key1 = thumb
            .request_thumbnail(4.0, 2, 1280, 720)
            .await
            .expect("first thumbnail key");
        let bmp1 = thumb.get_cached_bmp(&key1).expect("cached bmp 1");
        assert!(bmp1.starts_with(b"BM"));
        assert_eq!(bmp1.len(), 54 + 240 * 134 * 4);
        // Verify rendered pixels are non-black (testsrc draws colorful bars!)
        let non_zero_pixels = bmp1[54..].iter().filter(|&&b| b > 16).count();
        assert!(
            non_zero_pixels > 5000,
            "Expected colorful testsrc pixels, got non_zero={non_zero_pixels}"
        );

        let key2 = thumb
            .request_thumbnail(14.0, 2, 1280, 720)
            .await
            .expect("second seeked thumbnail key");
        let bmp2 = thumb.get_cached_bmp(&key2).expect("cached bmp 2");
        assert_ne!(bmp1[54..], bmp2[54..], "Seeked frame at 14s should differ from 4s");

        // Test switching to a 2nd video AND 4K 10-bit P010 format via mpv --vf=format=p010!
        thumb.set_source(
            "av://lavfi:testsrc=duration=10:size=1920x1080:rate=24,format=p010le".to_string(),
            "LuminaTest/1.0".to_string(),
        );
        let key_hdr = thumb
            .request_thumbnail(2.0, 2, 3840, 2160)
            .await
            .expect("2nd video 4K thumbnail key");
        let bmp_hdr = thumb.get_cached_bmp(&key_hdr).expect("cached 4K 10-bit bmp");
        let hdr_non_zero = bmp_hdr[54..].iter().filter(|&&b| b > 16).count();
        assert!(
            hdr_non_zero > 5000,
            "Expected valid 4K 10-bit P010 -> BGR0 pixels, got {hdr_non_zero}"
        );
    }
}
