use crate::compositor::{MonitorHdrInfo, WindowCompositor};
use crate::storage::PlayerSettings;
use crate::thumbnailer::MpvThumbnailer;
use libloading::Library;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
pub const LIBMPV_FILENAME: &str = "libmpv-2.dll";
#[cfg(target_os = "macos")]
pub const LIBMPV_FILENAME: &str = "libmpv.2.dylib";
#[cfg(not(any(windows, target_os = "macos")))]
pub const LIBMPV_FILENAME: &str = "libmpv.so.2";

pub fn normalize_platform_hwdec(raw_mode: &str) -> &'static str {
    let m = raw_mode.trim().to_ascii_lowercase();
    #[cfg(target_os = "macos")]
    {
        match m.as_str() {
            "no" | "none" | "sw" => "no",
            "auto-safe" => "auto-safe",
            "auto" => "auto",
            // Automatically migrate Windows-default d3d11va/nvdec to Apple Silicon/Intel VideoToolbox!
            _ => "videotoolbox",
        }
    }
    #[cfg(windows)]
    {
        match m.as_str() {
            "no" | "none" | "sw" => "no",
            "nvdec" => "nvdec",
            "auto-safe" => "auto-safe",
            "auto" => "auto",
            // Automatically migrate macOS videotoolbox to Windows D3D11VA!
            _ => "d3d11va",
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        match m.as_str() {
            "no" | "none" | "sw" => "no",
            _ => "auto-safe",
        }
    }
}

const MPV_FORMAT_NONE: c_int = 0;
const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

pub(crate) const MPV_EVENT_NONE: c_int = 0;
pub(crate) const MPV_EVENT_SHUTDOWN: c_int = 1;
pub(crate) const MPV_EVENT_START_FILE: c_int = 6;
pub(crate) const MPV_EVENT_END_FILE: c_int = 7;
pub(crate) const MPV_EVENT_FILE_LOADED: c_int = 8;
pub(crate) const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

#[repr(C)]
pub(crate) struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub(crate) struct MpvRenderParam {
    pub param_type: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_items: c_int,
}

pub(crate) struct LibMpvApi {
    _lib: Library,
    pub create: unsafe extern "C" fn() -> *mut c_void,
    pub initialize: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(*mut c_void),
    pub command: unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int,
    pub set_option: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int,
    pub set_option_string: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub set_property_string:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub set_property:
        unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int,
    pub get_property_string: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char,
    #[allow(dead_code)]
    pub get_property:
        unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int,
    pub observe_property: unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int,
    pub wait_event: unsafe extern "C" fn(*mut c_void, c_double) -> *mut MpvEvent,
    pub wakeup: unsafe extern "C" fn(*mut c_void),
    pub free: unsafe extern "C" fn(*mut c_void),
    pub error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    pub render_context_create:
        unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut MpvRenderParam) -> c_int,
    pub render_context_set_update_callback:
        unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    pub render_context_update: unsafe extern "C" fn(*mut c_void) -> u64,
    pub render_context_render: unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int,
    pub render_context_free: unsafe extern "C" fn(*mut c_void),
}

unsafe impl Send for LibMpvApi {}
unsafe impl Sync for LibMpvApi {}

impl LibMpvApi {
    pub(crate) fn load(dll_path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        if let Some(parent) = dll_path.parent() {
            use windows::core::PCWSTR;
            use windows::Win32::System::LibraryLoader::SetDllDirectoryW;
            let wide: Vec<u16> = format!("{}\0", parent.display()).encode_utf16().collect();
            unsafe {
                let _ = SetDllDirectoryW(PCWSTR(wide.as_ptr()));
            }
        }

        unsafe {
            let lib = Library::new(dll_path).map_err(|e| {
                format!(
                    "无法加载 {LIBMPV_FILENAME} ({}): {e}",
                    dll_path.display()
                )
            })?;

            let create = *lib.get(b"mpv_create\0").map_err(|e| e.to_string())?;
            let initialize = *lib.get(b"mpv_initialize\0").map_err(|e| e.to_string())?;
            let terminate_destroy = *lib
                .get(b"mpv_terminate_destroy\0")
                .map_err(|e| e.to_string())?;
            let command = *lib.get(b"mpv_command\0").map_err(|e| e.to_string())?;
            let set_option = *lib.get(b"mpv_set_option\0").map_err(|e| e.to_string())?;
            let set_option_string = *lib
                .get(b"mpv_set_option_string\0")
                .map_err(|e| e.to_string())?;
            let set_property_string = *lib
                .get(b"mpv_set_property_string\0")
                .map_err(|e| e.to_string())?;
            let set_property = *lib.get(b"mpv_set_property\0").map_err(|e| e.to_string())?;
            let get_property_string = *lib
                .get(b"mpv_get_property_string\0")
                .map_err(|e| e.to_string())?;
            let get_property = *lib.get(b"mpv_get_property\0").map_err(|e| e.to_string())?;
            let observe_property = *lib
                .get(b"mpv_observe_property\0")
                .map_err(|e| e.to_string())?;
            let wait_event = *lib.get(b"mpv_wait_event\0").map_err(|e| e.to_string())?;
            let wakeup = *lib.get(b"mpv_wakeup\0").map_err(|e| e.to_string())?;
            let free = *lib.get(b"mpv_free\0").map_err(|e| e.to_string())?;
            let error_string = *lib.get(b"mpv_error_string\0").map_err(|e| e.to_string())?;
            let render_context_create = *lib
                .get(b"mpv_render_context_create\0")
                .map_err(|e| e.to_string())?;
            let render_context_set_update_callback = *lib
                .get(b"mpv_render_context_set_update_callback\0")
                .map_err(|e| e.to_string())?;
            let render_context_update = *lib
                .get(b"mpv_render_context_update\0")
                .map_err(|e| e.to_string())?;
            let render_context_render = *lib
                .get(b"mpv_render_context_render\0")
                .map_err(|e| e.to_string())?;
            let render_context_free = *lib
                .get(b"mpv_render_context_free\0")
                .map_err(|e| e.to_string())?;

            Ok(Self {
                _lib: lib,
                create,
                initialize,
                terminate_destroy,
                command,
                set_option,
                set_option_string,
                set_property_string,
                set_property,
                get_property_string,
                get_property,
                observe_property,
                wait_event,
                wakeup,
                free,
                error_string,
                render_context_create,
                render_context_set_update_callback,
                render_context_update,
                render_context_render,
                render_context_free,
            })
        }
    }

    pub(crate) fn err_msg(&self, code: c_int) -> String {
        unsafe {
            let ptr = (self.error_string)(code);
            if ptr.is_null() {
                format!("mpv error {code}")
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MpvTrackItem {
    pub id: i64,
    pub track_type: String,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub selected: bool,
    pub external: bool,
    pub default: bool,
    pub channels: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvTelemetryState {
    pub available: bool,
    pub dll_path: Option<String>,
    pub playing: bool,
    pub paused: bool,
    pub buffering: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub sub_delay: f64,
    pub secondary_sid: Option<i64>,
    pub secondary_sub_delay: f64,
    pub audio_delay: f64,
    pub brightness: i64,
    pub contrast: i64,
    pub saturation: i64,
    pub gamma: i64,
    pub sharpen: f64,
    pub active_shader_preset: String,
    pub active_render_backend: String,
    pub cache_duration_sec: f64,
    pub cache_speed_bps: i64,
    pub video_codec: String,
    pub audio_codec: String,
    pub hwdec_current: String,
    pub video_width: i64,
    pub video_height: i64,
    pub fps: f64,
    pub dropped_frames: i64,
    pub color_primaries: String,
    pub color_gamma: String,
    pub hdr_pipeline_label: String,
    pub monitor_hdr: MonitorHdrInfo,
    pub tracks: Vec<MpvTrackItem>,
}

impl Default for MpvTelemetryState {
    fn default() -> Self {
        Self {
            available: false,
            dll_path: None,
            playing: false,
            paused: false,
            buffering: false,
            time_pos: 0.0,
            duration: 0.0,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            sub_delay: 0.0,
            secondary_sid: None,
            secondary_sub_delay: 0.0,
            audio_delay: 0.0,
            brightness: 0,
            contrast: 0,
            saturation: 0,
            gamma: 0,
            sharpen: 0.0,
            active_shader_preset: "off".to_string(),
            active_render_backend: "待命".to_string(),
            cache_duration_sec: 0.0,
            cache_speed_bps: 0,
            video_codec: String::new(),
            audio_codec: String::new(),
            hwdec_current: String::new(),
            video_width: 0,
            video_height: 0,
            fps: 0.0,
            dropped_frames: 0,
            color_primaries: String::new(),
            color_gamma: String::new(),
            hdr_pipeline_label: "待命".to_string(),
            monitor_hdr: MonitorHdrInfo::default(),
            tracks: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
struct RawMpvTrack {
    id: i64,
    #[serde(rename = "type")]
    track_type: String,
    title: Option<String>,
    lang: Option<String>,
    codec: Option<String>,
    #[serde(default)]
    selected: bool,
    #[serde(default)]
    external: bool,
    #[serde(default)]
    default: bool,
    #[serde(rename = "demux-channel-count")]
    channels: Option<i64>,
    #[serde(rename = "demux-w")]
    width: Option<i64>,
    #[serde(rename = "demux-h")]
    height: Option<i64>,
}

struct MpvHandlePtr(*mut c_void);
unsafe impl Send for MpvHandlePtr {}
unsafe impl Sync for MpvHandlePtr {}

struct HdrRuntimePrefs {
    hdr_mode: RwLock<String>,
    hdr_subtitle_peak_nits: AtomicU32,
    pgs_hdr_gray_dimming: AtomicBool,
}

impl HdrRuntimePrefs {
    fn from_settings(s: &PlayerSettings) -> Self {
        Self {
            hdr_mode: RwLock::new(s.hdr_mode.clone()),
            hdr_subtitle_peak_nits: AtomicU32::new(s.hdr_subtitle_peak_nits.clamp(60, 400)),
            pgs_hdr_gray_dimming: AtomicBool::new(s.pgs_hdr_gray_dimming),
        }
    }

    fn update(&self, s: &PlayerSettings) {
        *self.hdr_mode.write() = s.hdr_mode.clone();
        self.hdr_subtitle_peak_nits
            .store(s.hdr_subtitle_peak_nits.clamp(60, 400), Ordering::SeqCst);
        self.pgs_hdr_gray_dimming
            .store(s.pgs_hdr_gray_dimming, Ordering::SeqCst);
    }
}

pub struct MpvEngine {
    api: Option<Arc<LibMpvApi>>,
    ctx: Option<MpvHandlePtr>,
    pub state: Arc<Mutex<MpvTelemetryState>>,
    pub thumbnailer: Option<Arc<MpvThumbnailer>>,
    hdr_prefs: Arc<HdrRuntimePrefs>,
    app_data_dir: PathBuf,
    compositor: Arc<WindowCompositor>,
    shutdown: Arc<AtomicBool>,
}

impl MpvEngine {
    pub fn new(
        app: AppHandle,
        compositor: Arc<WindowCompositor>,
        initial_settings: &PlayerSettings,
        app_data_dir: PathBuf,
    ) -> Result<Arc<Self>, String> {
        let state = Arc::new(Mutex::new(MpvTelemetryState::default()));
        let monitor_hdr = compositor.probe_hdr_status();
        state.lock().monitor_hdr = monitor_hdr.clone();

        let dll_path = locate_libmpv_library(Some(&app));
        let Some(dll) = dll_path else {
            return Ok(Arc::new(Self {
                api: None,
                ctx: None,
                state,
                thumbnailer: None,
                hdr_prefs: Arc::new(HdrRuntimePrefs::from_settings(initial_settings)),
                app_data_dir,
                compositor,
                shutdown: Arc::new(AtomicBool::new(false)),
            }));
        };

        #[cfg(target_os = "macos")]
        {
            // Point bundled Khronos Vulkan Loader at Contents/Resources/vulkan/icd.d/MoltenVK_icd.json
            // when running as a standalone .app without Homebrew installed.
            if std::env::var_os("VK_ICD_FILENAMES").is_none() {
                if let Ok(exe) = std::env::current_exe() {
                    if let Some(contents) = exe.parent().and_then(|p| p.parent()) {
                        let icd = contents
                            .join("Resources")
                            .join("vulkan")
                            .join("icd.d")
                            .join("MoltenVK_icd.json");
                        if icd.exists() {
                            std::env::set_var("VK_ICD_FILENAMES", &icd);
                        }
                    }
                }
            }
        }

        let api = Arc::new(LibMpvApi::load(&dll)?);

        let configure_common_mpv_opts = |target_ctx: *mut c_void| {
            let set_opt = |k: &str, v: &str| {
                if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
                    unsafe {
                        let _ = (api.set_option_string)(target_ctx, ck.as_ptr(), cv.as_ptr());
                    }
                }
            };

            set_opt("hwdec", normalize_platform_hwdec(&initial_settings.hwdec_mode));
            set_opt("border", "no");
            set_opt("title-bar", "no");
            set_opt("window-dragging", "no");
            set_opt("osc", "no");
            set_opt("osd-level", "0");
            set_opt("input-default-bindings", "no");
            set_opt("input-vo-keyboard", "no");
            set_opt("cursor-autohide", "no");
            set_opt("keep-open", "yes");

            // High-precision libass subtitle rendering
            set_opt("sub-ass", "yes");
            set_opt("sub-auto", "fuzzy");
            set_opt("blend-subtitles", "no");

            // 302 Cloud Drive / Blu-ray Remux generous ring buffer
            set_opt("cache", "yes");
            set_opt(
                "demuxer-max-bytes",
                &format!("{}MiB", initial_settings.buffer_size_mb.max(64)),
            );
            set_opt("demuxer-max-back-bytes", "64MiB");
            set_opt("network-timeout", "25");

            // Low-latency audio buffer for glitch-free 1.0x <-> 2.5x speed transitions
            set_opt("audio-buffer", "0.08");
            set_opt("audio-pitch-correction", "yes");

            // Lossless PNG screenshots compatible across OS viewers
            set_opt("screenshot-format", "png");
            set_opt("screenshot-high-bit-depth", "no");

            // Expert mode custom mpv.conf overrides (strictly filtered against compositor/security blocklist)
            for (k, v) in parse_custom_mpv_conf(&initial_settings.custom_mpv_conf) {
                set_opt(&k, &v);
            }
        };

        // Optional macOS Metal / MoltenVK (`CAMetalLayer` + `vo=gpu-next`) probe with zero-regression
        // automatic fallback to in-window 64-bit Float Apple EDR (`vo=libmpv`) when bundled libmpv
        // does not expose embedded MoltenVK `wid` support.
        #[cfg(target_os = "macos")]
        let (metal_probe_ctx, using_macos_metal_gpu_next, active_render_backend): (
            Option<*mut c_void>,
            bool,
            String,
        ) = if initial_settings
            .macos_render_backend
            .eq_ignore_ascii_case("metal_gpu_next")
            && !compositor.macos_metal_layer_ptr().is_null()
        {
            let probe = unsafe { (api.create)() };
            if !probe.is_null() {
                let mut layer_wid: i64 = compositor.macos_metal_layer_ptr() as i64;
                unsafe {
                    let c_wid = CString::new("wid").unwrap();
                    let _ = (api.set_option)(
                        probe,
                        c_wid.as_ptr(),
                        MPV_FORMAT_INT64,
                        &mut layer_wid as *mut i64 as *mut c_void,
                    );
                }
                let set_probe_opt = |k: &str, v: &str| {
                    if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
                        unsafe {
                            let _ = (api.set_option_string)(probe, ck.as_ptr(), cv.as_ptr());
                        }
                    }
                };
                set_probe_opt("vo", "gpu-next");
                set_probe_opt("gpu-api", "vulkan");
                set_probe_opt("gpu-context", "moltenvk");
                set_probe_opt("ao", "coreaudio");
                configure_common_mpv_opts(probe);
                let rc = unsafe { (api.initialize)(probe) };
                if rc >= 0 {
                    compositor.activate_macos_metal_surface(true);
                    (
                        Some(probe),
                        true,
                        "Metal / MoltenVK gpu-next (CAMetalLayer EDR)".to_string(),
                    )
                } else {
                    eprintln!(
                        "macOS Metal/MoltenVK wid probe unavailable ({}), falling back to OpenGL EDR",
                        api.err_msg(rc)
                    );
                    unsafe { (api.terminate_destroy)(probe) };
                    (
                        None,
                        false,
                        "OpenGL 64-bit Float EDR + VideoToolbox".to_string(),
                    )
                }
            } else {
                (
                    None,
                    false,
                    "OpenGL 64-bit Float EDR + VideoToolbox".to_string(),
                )
            }
        } else {
            (
                None,
                false,
                "OpenGL 64-bit Float EDR + VideoToolbox".to_string(),
            )
        };

        #[cfg(not(target_os = "macos"))]
        let (metal_probe_ctx, using_macos_metal_gpu_next, active_render_backend): (
            Option<*mut c_void>,
            bool,
            String,
        ) = (
            None,
            false,
            if cfg!(windows) {
                "Direct3D 11 gpu-next (10-bit RGB10_A2)".to_string()
            } else {
                "gpu-next".to_string()
            },
        );

        let raw_ctx = if let Some(mctx) = metal_probe_ctx {
            mctx
        } else {
            let ctx_ptr = unsafe { (api.create)() };
            if ctx_ptr.is_null() {
                return Err("mpv_create 返回空句柄".to_string());
            }

            // Bind native D3D11 swapchain directly to bottom VideoHost HWND on Windows
            let mut wid: i64 = compositor.video_hwnd_i64();
            if wid != 0 {
                unsafe {
                    let c_wid = CString::new("wid").unwrap();
                    let _ = (api.set_option)(
                        ctx_ptr,
                        c_wid.as_ptr(),
                        MPV_FORMAT_INT64,
                        &mut wid as *mut i64 as *mut c_void,
                    );
                }
            }

            let set_opt = |k: &str, v: &str| {
                if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
                    unsafe {
                        let _ = (api.set_option_string)(ctx_ptr, ck.as_ptr(), cv.as_ptr());
                    }
                }
            };

            #[cfg(windows)]
            {
                // Windows 10/11 Direct3D 11 10-bit RGB10_A2 HDR10 / DoVi pipeline + WASAPI low-latency audio
                set_opt("vo", "gpu-next");
                set_opt("gpu-api", "d3d11");
                set_opt("gpu-context", "d3d11");
                set_opt("d3d11-output-format", "rgb10_a2");
                set_opt("ao", "wasapi");
            }

            #[cfg(target_os = "macos")]
            {
                // macOS default: libmpv Render API (`vo=libmpv`) driving our in-window Retina 2x + 64-bit Float
                // Apple EDR `LuminaMpvGlVideoView` (`CGLContextObj` + zero-copy VideoToolbox IOSurface interop).
                compositor.activate_macos_metal_surface(false);
                set_opt("vo", "libmpv");
                set_opt("gpu-hwdec-interop", "videotoolbox");
                set_opt("ao", "coreaudio");
            }

            #[cfg(not(any(windows, target_os = "macos")))]
            {
                set_opt("vo", "gpu-next,gpu");
            }

            configure_common_mpv_opts(ctx_ptr);

            let init_rc = unsafe { (api.initialize)(ctx_ptr) };
            if init_rc < 0 {
                unsafe { (api.terminate_destroy)(ctx_ptr) };
                return Err(format!("mpv_initialize 失败: {}", api.err_msg(init_rc)));
            }
            ctx_ptr
        };

        {
            let mut st = state.lock();
            st.available = true;
            st.dll_path = Some(dll.display().to_string());
            st.active_render_backend = active_render_backend;
        }

        let shutdown = Arc::new(AtomicBool::new(false));
        let gl_render_done = Arc::new(AtomicBool::new(
            !cfg!(target_os = "macos") || using_macos_metal_gpu_next,
        ));
        #[cfg(target_os = "macos")]
        if !using_macos_metal_gpu_next {
            spawn_macos_cgl_render_loop(
                api.clone(),
                MpvHandlePtr(raw_ctx),
                compositor.clone(),
                shutdown.clone(),
                gl_render_done.clone(),
            );
        }

        let thumbnailer = Some(MpvThumbnailer::new(api.clone()));
        let hdr_prefs = Arc::new(HdrRuntimePrefs::from_settings(initial_settings));
        let engine = Arc::new(Self {
            api: Some(api.clone()),
            ctx: Some(MpvHandlePtr(raw_ctx)),
            state: state.clone(),
            thumbnailer,
            hdr_prefs: hdr_prefs.clone(),
            app_data_dir,
            compositor: compositor.clone(),
            shutdown: shutdown.clone(),
        });

        engine.apply_hdr_and_audio_settings(initial_settings);
        spawn_mpv_event_loop(
            app,
            api,
            MpvHandlePtr(raw_ctx),
            state,
            compositor,
            shutdown,
            gl_render_done,
            hdr_prefs,
        );

        Ok(engine)
    }

    pub fn is_available(&self) -> bool {
        self.api.is_some() && self.ctx.is_some()
    }

    pub fn set_prop_str(&self, key: &str, val: &str) -> Result<(), String> {
        let (Some(api), Some(ctx)) = (&self.api, &self.ctx) else {
            return Err(format!("未检测到 {LIBMPV_FILENAME} 播放内核"));
        };
        let ck = CString::new(key).map_err(|e| e.to_string())?;
        let cv = CString::new(val).map_err(|e| e.to_string())?;
        let rc = unsafe { (api.set_property_string)(ctx.0, ck.as_ptr(), cv.as_ptr()) };
        if rc < 0 {
            Err(format!("设置 {key}={val} 失败: {}", api.err_msg(rc)))
        } else {
            Ok(())
        }
    }

    pub fn set_prop_double(&self, key: &str, mut val: f64) -> Result<(), String> {
        let (Some(api), Some(ctx)) = (&self.api, &self.ctx) else {
            return Err(format!("未检测到 {LIBMPV_FILENAME} 播放内核"));
        };
        let ck = CString::new(key).map_err(|e| e.to_string())?;
        let rc = unsafe {
            (api.set_property)(
                ctx.0,
                ck.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut val as *mut f64 as *mut c_void,
            )
        };
        if rc < 0 {
            Err(format!("设置 {key}={val} 失败: {}", api.err_msg(rc)))
        } else {
            Ok(())
        }
    }

    pub fn set_prop_flag(&self, key: &str, flag: bool) -> Result<(), String> {
        let (Some(api), Some(ctx)) = (&self.api, &self.ctx) else {
            return Err(format!("未检测到 {LIBMPV_FILENAME} 播放内核"));
        };
        let ck = CString::new(key).map_err(|e| e.to_string())?;
        let mut v: c_int = if flag { 1 } else { 0 };
        let rc = unsafe {
            (api.set_property)(
                ctx.0,
                ck.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut v as *mut c_int as *mut c_void,
            )
        };
        if rc < 0 {
            Err(format!("设置 {key}={flag} 失败: {}", api.err_msg(rc)))
        } else {
            Ok(())
        }
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let (Some(api), Some(ctx)) = (&self.api, &self.ctx) else {
            return Err(format!("未检测到 {LIBMPV_FILENAME} 播放内核"));
        };
        let cstrings: Vec<CString> = args
            .iter()
            .map(|s| CString::new(*s).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|cs| cs.as_ptr()).collect();
        ptrs.push(std::ptr::null());

        let rc = unsafe { (api.command)(ctx.0, ptrs.as_ptr()) };
        if rc < 0 {
            Err(format!("mpv 指令 {:?} 失败: {}", args.first(), api.err_msg(rc)))
        } else {
            Ok(())
        }
    }

    pub fn apply_hdr_and_audio_settings(&self, settings: &PlayerSettings) {
        self.hdr_prefs.update(settings);
        if !self.is_available() {
            return;
        }
        let monitor_hdr = self.compositor.probe_hdr_status();
        let enable_passthrough = resolve_hdr_passthrough(&settings.hdr_mode, monitor_hdr.hdr_active);

        let peak_nits = settings.hdr_subtitle_peak_nits.clamp(60, 400);
        if enable_passthrough {
            let _ = self.set_prop_str("target-colorspace-hint", "yes");
            let _ = self.set_prop_str("tone-mapping", "auto");
            let _ = self.set_prop_str("sub-hdr-peak", &peak_nits.to_string());
            let _ = self.set_prop_str(
                "sub-gray",
                if settings.pgs_hdr_gray_dimming {
                    "yes"
                } else {
                    "no"
                },
            );
        } else {
            let _ = self.set_prop_str("target-colorspace-hint", "no");
            let _ = self.set_prop_str("tone-mapping", "spline");
            let _ = self.set_prop_str("hdr-compute-peak", "yes");
            let _ = self.set_prop_str("gamut-mapping-mode", "perceptual");
            let _ = self.set_prop_str("sub-gray", "no");
        }

        let sub_scale = settings.subtitle_scale.clamp(0.65, 1.50);
        let _ = self.set_prop_double("sub-scale", sub_scale);
        let _ = self.set_prop_str("image-subs-video-resolution", "no");
        let _ = self.set_prop_str(
            "secondary-sub-pos",
            &settings.secondary_sub_pos.clamp(0, 100).to_string(),
        );
        let _ = self.set_prop_str(
            "secondary-sub-ass-override",
            if settings.secondary_sub_ass_override {
                "force"
            } else {
                "no"
            },
        );

        // Apply built-in or user-imported GLSL upscaling/sharpening shaders + native deband
        let shader_plan = crate::shaders::resolve_shader_plan(
            &self.app_data_dir,
            &settings.shader_preset,
            &settings.custom_shader_paths,
        );
        let _ = self.command(&["change-list", "glsl-shaders", "clr", ""]);
        for sp in &shader_plan.glsl_paths {
            let sp_str = sp.display().to_string();
            let _ = self.command(&["change-list", "glsl-shaders", "append", &sp_str]);
        }
        let _ = self.set_prop_str(
            "deband",
            if shader_plan.enable_deband { "yes" } else { "no" },
        );

        let _ = self.set_prop_str("hwdec", normalize_platform_hwdec(&settings.hwdec_mode));
        let _ = self.set_prop_str(
            "demuxer-max-bytes",
            &format!("{}MiB", settings.buffer_size_mb.max(64)),
        );

        if settings.audio_exclusive_passthrough {
            let _ = self.set_prop_str("audio-exclusive", "yes");
            #[cfg(target_os = "macos")]
            let _ = self.set_prop_str("audio-spdif", "ac3,eac3");
            #[cfg(not(target_os = "macos"))]
            let _ = self.set_prop_str("audio-spdif", "ac3,eac3,dts-hd,truehd");
            let _ = self.set_prop_str("af", "");
        } else {
            let _ = self.set_prop_str("audio-exclusive", "no");
            let _ = self.set_prop_str("audio-spdif", "");
            // Pre-mount lightweight WSOLA scaletempo permanently in the filter chain so
            // switching between 1.0x and 2.5x updates tempo in-place without rebuilding
            // the audio filter graph or flushing WASAPI (eliminating the 1-frame freeze!)
            if settings.audio_night_mode {
                let _ = self.set_prop_str(
                    "af",
                    "scaletempo=stride=25:overlap=0.20:search=12,acompressor=ratio=4:makeup=2",
                );
            } else {
                let _ = self.set_prop_str("af", "scaletempo=stride=25:overlap=0.20:search=12");
            }
        }

        // Hot-apply any runtime-mutable options from expert custom mpv.conf
        for (k, v) in parse_custom_mpv_conf(&settings.custom_mpv_conf) {
            let _ = self.set_prop_str(&k, &v);
        }

        let mut st = self.state.lock();
        st.active_shader_preset = settings.shader_preset.clone();
        st.monitor_hdr = monitor_hdr;
        st.hdr_pipeline_label = compute_hdr_pipeline_label(
            &st.color_gamma,
            enable_passthrough,
        );
    }

    pub fn load_stream(
        &self,
        stream_url: &str,
        user_agent: &str,
        start_sec: f64,
        known_duration_sec: f64,
        settings: &PlayerSettings,
    ) -> Result<(), String> {
        if !self.is_available() {
            return Err(missing_libmpv_hint());
        }
        self.apply_hdr_and_audio_settings(settings);
        let _ = self.set_prop_str("keep-open", "yes");
        let _ = self.set_prop_str("demuxer-max-back-bytes", "64MiB");
        let _ = self.set_prop_str("video-aspect-override", "-1");
        let _ = self.set_prop_double("panscan", 0.0);
        let _ = self.set_prop_str("http-proxy", "");
        let _ = self.set_prop_str("referrer", "");
        let _ = self.set_prop_str("user-agent", user_agent);
        let _ = self.set_prop_double("speed", 1.0);
        let _ = self.set_prop_double("sub-delay", 0.0);
        let _ = self.set_prop_str("secondary-sid", "no");
        let _ = self.set_prop_double("secondary-sub-delay", 0.0);
        let _ = self.set_prop_double("audio-delay", 0.0);
        if start_sec > 1.0 {
            let _ = self.set_prop_str("start", &format!("{start_sec:.2}"));
        } else {
            let _ = self.set_prop_str("start", "none");
        }
        let _ = self.set_prop_flag("pause", false);

        {
            let mut st = self.state.lock();
            st.playing = true;
            st.paused = false;
            st.buffering = true;
            st.speed = 1.0;
            st.time_pos = start_sec.max(0.0);
            st.duration = known_duration_sec.max(0.0);
            st.sub_delay = 0.0;
            st.secondary_sid = None;
            st.secondary_sub_delay = 0.0;
            st.audio_delay = 0.0;
            st.cache_duration_sec = 0.0;
            st.cache_speed_bps = 0;
            st.dropped_frames = 0;
            st.tracks.clear();
        }

        self.compositor.set_video_layer_visible(true);
        self.command(&["loadfile", stream_url, "replace"])?;
        if let Some(th) = &self.thumbnailer {
            th.set_source(stream_url.to_string(), user_agent.to_string());
        }
        Ok(())
    }

    pub fn load_live_stream(
        &self,
        stream_url: &str,
        user_agent: Option<&str>,
        referrer: Option<&str>,
        http_proxy: Option<&str>,
        settings: &PlayerSettings,
    ) -> Result<(), String> {
        if !self.is_available() {
            return Err(missing_libmpv_hint());
        }
        self.apply_hdr_and_audio_settings(settings);
        // Low-latency live stream buffer tuning (fast channel zapping & anti-drift)
        let _ = self.set_prop_str("keep-open", "no");
        let _ = self.set_prop_str("demuxer-max-bytes", "32MiB");
        let _ = self.set_prop_str("demuxer-max-back-bytes", "8MiB");
        let _ = self.set_prop_str("video-aspect-override", "-1");
        let _ = self.set_prop_double("panscan", 0.0);
        let _ = self.set_prop_str("rtsp-transport", "tcp");
        let _ = self.set_prop_str("http-proxy", http_proxy.unwrap_or(""));
        let _ = self.set_prop_str(
            "user-agent",
            user_agent
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Mozilla/5.0 (Windows NT 10.0; Win64; x64) LuminaIPTV/1.0"),
        );
        let _ = self.set_prop_str("referrer", referrer.unwrap_or(""));
        let _ = self.set_prop_str("start", "none");
        let _ = self.set_prop_double("speed", 1.0);
        let _ = self.set_prop_double("sub-delay", 0.0);
        let _ = self.set_prop_str("secondary-sid", "no");
        let _ = self.set_prop_double("secondary-sub-delay", 0.0);
        let _ = self.set_prop_double("audio-delay", 0.0);
        let _ = self.set_prop_flag("pause", false);

        {
            let mut st = self.state.lock();
            st.playing = true;
            st.paused = false;
            st.buffering = true;
            st.time_pos = 0.0;
            st.duration = 0.0;
            st.speed = 1.0;
            st.sub_delay = 0.0;
            st.secondary_sid = None;
            st.secondary_sub_delay = 0.0;
            st.audio_delay = 0.0;
            st.cache_duration_sec = 0.0;
            st.cache_speed_bps = 0;
            st.dropped_frames = 0;
            st.tracks.clear();
        }

        if let Some(th) = &self.thumbnailer {
            th.clear_source();
        }
        self.compositor.set_video_layer_visible(true);
        self.command(&["loadfile", stream_url, "replace"])?;
        Ok(())
    }

    pub fn stop_playback(&self) {
        if let Some(th) = &self.thumbnailer {
            th.clear_source();
        }
        if self.is_available() {
            let _ = self.command(&["stop"]);
            let _ = self.set_prop_str("brightness", "0");
            let _ = self.set_prop_str("contrast", "0");
            let _ = self.set_prop_str("saturation", "0");
            let _ = self.set_prop_str("gamma", "0");
            let _ = self.set_prop_double("sharpen", 0.0);
            let _ = self.set_prop_str("secondary-sid", "no");
        }
        self.compositor.set_video_layer_visible(false);
        let mut st = self.state.lock();
        st.playing = false;
        st.paused = false;
        st.buffering = false;
        st.time_pos = 0.0;
        st.duration = 0.0;
        st.secondary_sid = None;
        st.secondary_sub_delay = 0.0;
        st.audio_delay = 0.0;
        st.brightness = 0;
        st.contrast = 0;
        st.saturation = 0;
        st.gamma = 0;
        st.sharpen = 0.0;
        st.cache_duration_sec = 0.0;
        st.cache_speed_bps = 0;
        st.tracks.clear();
    }

    pub fn add_external_subtitle(&self, path_or_url: &str, select: bool) -> Result<(), String> {
        let flag = if select { "select" } else { "auto" };
        self.command(&["sub-add", path_or_url, flag])
    }

    pub fn set_aspect_and_panscan(&self, aspect: &str, panscan: f64) -> Result<(), String> {
        let clean_aspect = match aspect.trim() {
            "" | "auto" | "-1" => "-1",
            other => other,
        };
        self.set_prop_str("video-aspect-override", clean_aspect)?;
        self.set_prop_double("panscan", panscan.clamp(0.0, 1.0))
    }

    pub fn set_video_eq(
        &self,
        brightness: i64,
        contrast: i64,
        saturation: i64,
        gamma: i64,
        sharpen: f64,
    ) -> Result<(), String> {
        let b = brightness.clamp(-100, 100);
        let c = contrast.clamp(-100, 100);
        let s = saturation.clamp(-100, 100);
        let g = gamma.clamp(-100, 100);
        let sh = sharpen.clamp(-1.0, 2.0);
        self.set_prop_str("brightness", &b.to_string())?;
        self.set_prop_str("contrast", &c.to_string())?;
        self.set_prop_str("saturation", &s.to_string())?;
        self.set_prop_str("gamma", &g.to_string())?;
        self.set_prop_double("sharpen", sh)?;
        let mut st = self.state.lock();
        st.brightness = b;
        st.contrast = c;
        st.saturation = s;
        st.gamma = g;
        st.sharpen = sh;
        Ok(())
    }

    pub fn set_audio_delay(&self, delay_sec: f64) -> Result<(), String> {
        let clamped = delay_sec.clamp(-10.0, 10.0);
        self.set_prop_double("audio-delay", clamped)?;
        self.state.lock().audio_delay = clamped;
        Ok(())
    }

    pub fn set_secondary_sub_delay(&self, delay_sec: f64) -> Result<(), String> {
        let clamped = delay_sec.clamp(-30.0, 30.0);
        self.set_prop_double("secondary-sub-delay", clamped)?;
        self.state.lock().secondary_sub_delay = clamped;
        Ok(())
    }

    pub fn take_screenshot(&self, dest_path: &Path, include_subtitles: bool) -> Result<(), String> {
        let flags = if include_subtitles {
            "subtitles"
        } else {
            "video"
        };
        let dest = dest_path.display().to_string();
        self.command(&["screenshot-to-file", &dest, flags])
    }
}

impl Drop for MpvEngine {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let (Some(api), Some(ctx)) = (&self.api, &self.ctx) {
            unsafe {
                (api.wakeup)(ctx.0);
            }
        }
    }
}

fn missing_libmpv_hint() -> String {
    #[cfg(target_os = "macos")]
    {
        "未找到 libmpv.2.dylib，请使用内置 Frameworks 打包版本或通过 Homebrew 执行 `brew install mpv`".to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("未找到 {LIBMPV_FILENAME}，请确认动态库已放置在应用目录或 resources 中")
    }
}

fn resolve_hdr_passthrough(hdr_mode: &str, monitor_hdr_active: bool) -> bool {
    match hdr_mode {
        "passthrough" => true,
        "tonemap_sdr" => false,
        _ => monitor_hdr_active,
    }
}

fn compute_hdr_pipeline_label(gamma: &str, passthrough_enabled: bool) -> String {
    let is_hdr_source = matches!(gamma, "pq" | "hlg" | "dolbyvision");
    if !is_hdr_source {
        if cfg!(target_os = "macos") {
            return "SDR 原生直出 (Display P3)".to_string();
        }
        return "SDR 原生直出 (BT.709)".to_string();
    }
    if gamma == "dolbyvision" {
        if passthrough_enabled {
            if cfg!(target_os = "macos") {
                "DoVi RPU 重塑 -> Apple EDR XDR 直通".to_string()
            } else {
                "DoVi RPU 重塑 -> HDR10 D3D11 直通".to_string()
            }
        } else {
            "DoVi RPU 重塑 -> SDR Spline 动态映射".to_string()
        }
    } else if passthrough_enabled {
        if cfg!(target_os = "macos") {
            "HDR10 Apple EDR / Metal XDR 直通".to_string()
        } else {
            "HDR10 10-bit PQ 原生硬件直通".to_string()
        }
    } else {
        "HDR -> SDR libplacebo 动态峰值映射".to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_mpv_event_loop(
    app: AppHandle,
    api: Arc<LibMpvApi>,
    ctx: MpvHandlePtr,
    state: Arc<Mutex<MpvTelemetryState>>,
    compositor: Arc<WindowCompositor>,
    shutdown: Arc<AtomicBool>,
    gl_render_done: Arc<AtomicBool>,
    hdr_prefs: Arc<HdrRuntimePrefs>,
) {
    std::thread::spawn(move || {
        let ctx = ctx;
        let observe = |name: &str, fmt: c_int| {
            if let Ok(cname) = CString::new(name) {
                unsafe {
                    let _ = (api.observe_property)(ctx.0, 0, cname.as_ptr(), fmt);
                }
            }
        };

        observe("time-pos", MPV_FORMAT_DOUBLE);
        observe("duration", MPV_FORMAT_DOUBLE);
        observe("pause", MPV_FORMAT_FLAG);
        observe("mute", MPV_FORMAT_FLAG);
        observe("volume", MPV_FORMAT_DOUBLE);
        observe("speed", MPV_FORMAT_DOUBLE);
        observe("sub-delay", MPV_FORMAT_DOUBLE);
        observe("secondary-sid", MPV_FORMAT_STRING);
        observe("secondary-sub-delay", MPV_FORMAT_DOUBLE);
        observe("audio-delay", MPV_FORMAT_DOUBLE);
        observe("brightness", MPV_FORMAT_INT64);
        observe("contrast", MPV_FORMAT_INT64);
        observe("saturation", MPV_FORMAT_INT64);
        observe("gamma", MPV_FORMAT_INT64);
        observe("sharpen", MPV_FORMAT_DOUBLE);
        observe("core-idle", MPV_FORMAT_FLAG);
        observe("demuxer-cache-duration", MPV_FORMAT_DOUBLE);
        observe("cache-speed", MPV_FORMAT_INT64);
        observe("video-codec", MPV_FORMAT_STRING);
        observe("audio-codec-name", MPV_FORMAT_STRING);
        observe("hwdec-current", MPV_FORMAT_STRING);
        observe("width", MPV_FORMAT_INT64);
        observe("height", MPV_FORMAT_INT64);
        observe("estimated-vf-fps", MPV_FORMAT_DOUBLE);
        observe("frame-drop-count", MPV_FORMAT_INT64);
        observe("video-params/primaries", MPV_FORMAT_STRING);
        observe("video-params/gamma", MPV_FORMAT_STRING);
        observe("track-list", MPV_FORMAT_NONE);

        let mut last_emit = Instant::now();

        while !shutdown.load(Ordering::Relaxed) {
            if compositor.win32_fs_changed_flag.swap(false, Ordering::SeqCst) {
                let fs_now = compositor.is_borderless_fullscreen();
                let _ = app.emit("fullscreen-changed", fs_now);
            }

            // Check if user toggled Windows HDR (Win + Alt + B) or moved to HDR monitor
            if compositor.display_changed_flag.swap(false, Ordering::SeqCst) {
                let hdr_info = compositor.probe_hdr_status();
                let mode_now = hdr_prefs.hdr_mode.read().clone();
                let passthrough = resolve_hdr_passthrough(&mode_now, hdr_info.hdr_active);
                let peak_nits = hdr_prefs.hdr_subtitle_peak_nits.load(Ordering::SeqCst);
                let pgs_gray = hdr_prefs.pgs_hdr_gray_dimming.load(Ordering::SeqCst);

                let set_raw_prop = |k: &str, v: &str| {
                    if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
                        unsafe {
                            let _ = (api.set_property_string)(ctx.0, ck.as_ptr(), cv.as_ptr());
                        }
                    }
                };
                if passthrough {
                    set_raw_prop("target-colorspace-hint", "yes");
                    set_raw_prop("tone-mapping", "auto");
                    set_raw_prop("sub-hdr-peak", &peak_nits.to_string());
                    set_raw_prop("sub-gray", if pgs_gray { "yes" } else { "no" });
                } else {
                    set_raw_prop("target-colorspace-hint", "no");
                    set_raw_prop("tone-mapping", "spline");
                    set_raw_prop("hdr-compute-peak", "yes");
                    set_raw_prop("gamut-mapping-mode", "perceptual");
                    set_raw_prop("sub-gray", "no");
                }

                let mut st = state.lock();
                st.monitor_hdr = hdr_info.clone();
                st.hdr_pipeline_label = compute_hdr_pipeline_label(&st.color_gamma, passthrough);
                let _ = app.emit("hdr-state-changed", &hdr_info);
            }

            let ev_ptr = unsafe { (api.wait_event)(ctx.0, 0.05) };
            if ev_ptr.is_null() {
                continue;
            }
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_NONE {
                continue;
            }
            if ev.event_id == MPV_EVENT_SHUTDOWN {
                break;
            }

            let mut force_emit = false;

            match ev.event_id {
                MPV_EVENT_FILE_LOADED => {
                    refresh_tracks(&api, ctx.0, &state);
                    let mut st = state.lock();
                    st.buffering = false;
                    st.playing = true;
                    force_emit = true;
                    let _ = app.emit("mpv-file-loaded", ());
                }
                MPV_EVENT_END_FILE => {
                    let mut reason = 0;
                    let mut err_code = 0;
                    if !ev.data.is_null() {
                        let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                        reason = end.reason;
                        err_code = end.error;
                    }
                    // reason 0 == natural EOF, reason 4 == MPV_END_FILE_REASON_ERROR
                    if reason == 0 {
                        let _ = app.emit("mpv-eof", ());
                    } else if reason == 4 || err_code < 0 {
                        let _ = app.emit("mpv-load-error", api.err_msg(err_code));
                    }
                    force_emit = true;
                }
                MPV_EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                    let prop = unsafe { &*(ev.data as *const MpvEventProperty) };
                    if !prop.name.is_null() {
                        let name = unsafe { CStr::from_ptr(prop.name).to_string_lossy() };
                        if name == "track-list" {
                            refresh_tracks(&api, ctx.0, &state);
                            force_emit = true;
                        } else {
                            let mode_now = hdr_prefs.hdr_mode.read().clone();
                            let (playing_now, paused_now) = {
                                let mut guard = state.lock();
                                update_property_state(&mut guard, &name, prop, &mode_now);
                                (guard.playing, guard.paused)
                            };
                            if name == "pause" {
                                compositor.set_playback_prevent_sleep(playing_now && !paused_now);
                            }
                            if matches!(
                                name.as_ref(),
                                "pause"
                                    | "speed"
                                    | "volume"
                                    | "mute"
                                    | "secondary-sid"
                                    | "secondary-sub-delay"
                                    | "audio-delay"
                                    | "video-params/gamma"
                            ) {
                                force_emit = true;
                            }
                        }
                    }
                }
                _ => {}
            }

            if force_emit || last_emit.elapsed() >= Duration::from_millis(65) {
                let snapshot = state.lock().clone();
                let _ = app.emit("mpv-state", &snapshot);
                if let Some(app_st) = app.try_state::<crate::AppState>() {
                    app_st.media_controls.sync_playback_progress(
                        snapshot.playing,
                        snapshot.paused,
                        snapshot.time_pos,
                        snapshot.duration,
                    );
                }
                last_emit = Instant::now();
            }
        }

        // Ensure any bound libmpv render context (macOS CGL render loop) frees before mpv_terminate_destroy
        let wait_start = Instant::now();
        while !gl_render_done.load(Ordering::SeqCst)
            && wait_start.elapsed() < Duration::from_millis(600)
        {
            std::thread::sleep(Duration::from_millis(10));
        }

        unsafe {
            (api.terminate_destroy)(ctx.0);
        }
    });
}

#[cfg(target_os = "macos")]
fn spawn_macos_cgl_render_loop(
    api: Arc<LibMpvApi>,
    ctx: MpvHandlePtr,
    compositor: Arc<WindowCompositor>,
    shutdown: Arc<AtomicBool>,
    gl_render_done: Arc<AtomicBool>,
) {
    use parking_lot::Condvar;

    #[repr(C)]
    struct MpvOpenGlInitParams {
        get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        get_proc_address_ctx: *mut c_void,
    }

    #[repr(C)]
    struct MpvOpenGlFbo {
        fbo: c_int,
        w: c_int,
        h: c_int,
        internal_format: c_int,
    }

    #[link(name = "OpenGL", kind = "framework")]
    extern "C" {
        fn CGLSetCurrentContext(ctx: *mut c_void) -> i32;
        fn CGLLockContext(ctx: *mut c_void) -> i32;
        fn CGLUnlockContext(ctx: *mut c_void) -> i32;
        fn CGLFlushDrawable(ctx: *mut c_void) -> i32;
        fn glClearColor(red: f32, green: f32, blue: f32, alpha: f32);
        fn glClear(mask: u32);
    }

    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    struct GlWakeSignal {
        dirty: Mutex<bool>,
        cv: Condvar,
    }

    unsafe extern "C" fn macos_gl_get_proc_address(
        _ctx: *mut c_void,
        name: *const c_char,
    ) -> *mut c_void {
        if name.is_null() {
            return std::ptr::null_mut();
        }
        static GL_FW: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let fw_handle = *GL_FW.get_or_init(|| {
            // RTLD_LAZY (0x1) | RTLD_LOCAL (0x4) on Darwin
            dlopen(
                c"/System/Library/Frameworks/OpenGL.framework/Versions/Current/OpenGL".as_ptr(),
                0x5,
            ) as usize
        }) as *mut c_void;
        if !fw_handle.is_null() {
            let sym = dlsym(fw_handle, name);
            if !sym.is_null() {
                return sym;
            }
        }
        // Fallback to Darwin `<dlfcn.h>` RTLD_DEFAULT `((void *) -2)`
        dlsym((-2isize) as *mut c_void, name)
    }

    unsafe extern "C" fn on_mpv_gl_update(cb_ctx: *mut c_void) {
        if cb_ctx.is_null() {
            return;
        }
        let sig = &*(cb_ctx as *const GlWakeSignal);
        *sig.dirty.lock() = true;
        sig.cv.notify_one();
    }

    let cgl_raw = compositor.macos_cgl_context_ptr() as usize;
    if cgl_raw == 0 {
        gl_render_done.store(true, Ordering::SeqCst);
        return;
    }

    let done_in_thread = gl_render_done.clone();
    let builder = std::thread::Builder::new().name("lumina-macos-cgl-render".to_string());
    let spawned = builder.spawn(move || {
        let ctx = ctx;
        let cgl_ctx = cgl_raw as *mut c_void;
        let wake = Arc::new(GlWakeSignal {
            dirty: Mutex::new(false),
            cv: Condvar::new(),
        });

        let mut render_ctx: *mut c_void = std::ptr::null_mut();
        let mut init_params = MpvOpenGlInitParams {
            get_proc_address: macos_gl_get_proc_address,
            get_proc_address_ctx: std::ptr::null_mut(),
        };
        let mut create_params = [
            MpvRenderParam {
                param_type: 1, // MPV_RENDER_PARAM_API_TYPE
                data: c"opengl".as_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: 2, // MPV_RENDER_PARAM_OPENGL_INIT_PARAMS
                data: &mut init_params as *mut MpvOpenGlInitParams as *mut c_void,
            },
            MpvRenderParam {
                param_type: 0, // MPV_RENDER_PARAM_INVALID
                data: std::ptr::null_mut(),
            },
        ];

        unsafe {
            let _ = CGLLockContext(cgl_ctx);
            let _ = CGLSetCurrentContext(cgl_ctx);
            let rc = (api.render_context_create)(&mut render_ctx, ctx.0, create_params.as_mut_ptr());
            let _ = CGLUnlockContext(cgl_ctx);
            if rc < 0 || render_ctx.is_null() {
                eprintln!("macOS mpv_render_context_create failed: {}", api.err_msg(rc));
                let _ = CGLSetCurrentContext(std::ptr::null_mut());
                done_in_thread.store(true, Ordering::SeqCst);
                return;
            }
            (api.render_context_set_update_callback)(
                render_ctx,
                Some(on_mpv_gl_update),
                Arc::as_ptr(&wake) as *mut c_void,
            );
        }

        const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;
        let mut was_visible = false;

        while !shutdown.load(Ordering::Relaxed) {
            let mut should_draw = {
                let mut guard = wake.dirty.lock();
                let resized = compositor.take_backing_resized_flag();
                if !*guard && !resized {
                    // Use a longer idle sleep while browsing posters (video hidden) to save MacBook battery
                    let wait_ms = if compositor.is_video_visible() || was_visible {
                        32
                    } else {
                        250
                    };
                    wake.cv.wait_for(&mut guard, Duration::from_millis(wait_ms));
                }
                let d = *guard;
                *guard = false;
                d || resized
            };

            if shutdown.load(Ordering::Relaxed) {
                break;
            }

            if compositor.take_backing_resized_flag() {
                should_draw = true;
            }

            let flags = unsafe { (api.render_context_update)(render_ctx) };
            if (flags & 1) != 0 {
                should_draw = true;
            }

            let is_visible = compositor.is_video_visible();
            if !is_visible {
                if was_visible {
                    // Scrub double-buffered FBO 0 to solid black on playback exit so the next
                    // session never flashes a residual frame from the previous movie.
                    unsafe {
                        let _ = CGLLockContext(cgl_ctx);
                        let _ = CGLSetCurrentContext(cgl_ctx);
                        glClearColor(0.0, 0.0, 0.0, 1.0);
                        glClear(GL_COLOR_BUFFER_BIT);
                        let _ = CGLFlushDrawable(cgl_ctx);
                        glClear(GL_COLOR_BUFFER_BIT);
                        let _ = CGLFlushDrawable(cgl_ctx);
                        let _ = CGLUnlockContext(cgl_ctx);
                    }
                    was_visible = false;
                }
                continue;
            }
            was_visible = true;

            if should_draw {
                let (pw, ph) = compositor.backing_pixel_size();
                let mut fbo = MpvOpenGlFbo {
                    fbo: 0,
                    w: pw,
                    h: ph,
                    internal_format: 0,
                };
                let mut flip_y: c_int = 1;
                let mut render_params = [
                    MpvRenderParam {
                        param_type: 3, // MPV_RENDER_PARAM_OPENGL_FBO
                        data: &mut fbo as *mut MpvOpenGlFbo as *mut c_void,
                    },
                    MpvRenderParam {
                        param_type: 4, // MPV_RENDER_PARAM_FLIP_Y
                        data: &mut flip_y as *mut c_int as *mut c_void,
                    },
                    MpvRenderParam {
                        param_type: 0, // MPV_RENDER_PARAM_INVALID
                        data: std::ptr::null_mut(),
                    },
                ];

                unsafe {
                    let _ = CGLLockContext(cgl_ctx);
                    let _ = CGLSetCurrentContext(cgl_ctx);
                    let _ = (api.render_context_render)(render_ctx, render_params.as_mut_ptr());
                    let _ = CGLFlushDrawable(cgl_ctx);
                    let _ = CGLUnlockContext(cgl_ctx);
                }
            }
        }

        unsafe {
            let _ = CGLLockContext(cgl_ctx);
            let _ = CGLSetCurrentContext(cgl_ctx);
            (api.render_context_set_update_callback)(render_ctx, None, std::ptr::null_mut());
            (api.render_context_free)(render_ctx);
            let _ = CGLSetCurrentContext(std::ptr::null_mut());
            let _ = CGLUnlockContext(cgl_ctx);
        }
        done_in_thread.store(true, Ordering::SeqCst);
    });

    if spawned.is_err() {
        gl_render_done.store(true, Ordering::SeqCst);
    }
}

fn refresh_tracks(api: &LibMpvApi, ctx: *mut c_void, state: &Mutex<MpvTelemetryState>) {
    let Ok(ck) = CString::new("track-list") else {
        return;
    };
    unsafe {
        let raw_ptr = (api.get_property_string)(ctx, ck.as_ptr());
        if raw_ptr.is_null() {
            return;
        }
        let json_str = CStr::from_ptr(raw_ptr).to_string_lossy().into_owned();
        (api.free)(raw_ptr as *mut c_void);

        if let Ok(parsed) = serde_json::from_str::<Vec<RawMpvTrack>>(&json_str) {
            let mapped = parsed
                .into_iter()
                .map(|t| MpvTrackItem {
                    id: t.id,
                    track_type: t.track_type,
                    title: t.title,
                    lang: t.lang,
                    codec: t.codec,
                    selected: t.selected,
                    external: t.external,
                    default: t.default,
                    channels: t.channels,
                    width: t.width,
                    height: t.height,
                })
                .collect();
            state.lock().tracks = mapped;
        }
    }
}

fn update_property_state(
    st: &mut MpvTelemetryState,
    name: &str,
    prop: &MpvEventProperty,
    current_hdr_mode: &str,
) {
    if prop.data.is_null() {
        return;
    }
    unsafe {
        match (name, prop.format) {
            ("time-pos", MPV_FORMAT_DOUBLE) => st.time_pos = *(prop.data as *const f64),
            ("duration", MPV_FORMAT_DOUBLE) => {
                let d = *(prop.data as *const f64);
                if d.is_finite() && d > 0.5 {
                    st.duration = d;
                }
            }
            ("volume", MPV_FORMAT_DOUBLE) => st.volume = *(prop.data as *const f64),
            ("speed", MPV_FORMAT_DOUBLE) => st.speed = *(prop.data as *const f64),
            ("sub-delay", MPV_FORMAT_DOUBLE) => st.sub_delay = *(prop.data as *const f64),
            ("secondary-sub-delay", MPV_FORMAT_DOUBLE) => {
                st.secondary_sub_delay = *(prop.data as *const f64)
            }
            ("audio-delay", MPV_FORMAT_DOUBLE) => st.audio_delay = *(prop.data as *const f64),
            ("sharpen", MPV_FORMAT_DOUBLE) => st.sharpen = *(prop.data as *const f64),
            ("demuxer-cache-duration", MPV_FORMAT_DOUBLE) => {
                st.cache_duration_sec = *(prop.data as *const f64)
            }
            ("estimated-vf-fps", MPV_FORMAT_DOUBLE) => st.fps = *(prop.data as *const f64),
            ("pause", MPV_FORMAT_FLAG) => st.paused = *(prop.data as *const c_int) != 0,
            ("mute", MPV_FORMAT_FLAG) => st.muted = *(prop.data as *const c_int) != 0,
            ("core-idle", MPV_FORMAT_FLAG) => {
                let idle = *(prop.data as *const c_int) != 0;
                st.buffering = st.playing && !st.paused && idle;
            }
            ("cache-speed", MPV_FORMAT_INT64) => st.cache_speed_bps = *(prop.data as *const i64),
            ("width", MPV_FORMAT_INT64) => st.video_width = *(prop.data as *const i64),
            ("height", MPV_FORMAT_INT64) => st.video_height = *(prop.data as *const i64),
            ("brightness", MPV_FORMAT_INT64) => st.brightness = *(prop.data as *const i64),
            ("contrast", MPV_FORMAT_INT64) => st.contrast = *(prop.data as *const i64),
            ("saturation", MPV_FORMAT_INT64) => st.saturation = *(prop.data as *const i64),
            ("gamma", MPV_FORMAT_INT64) => st.gamma = *(prop.data as *const i64),
            ("frame-drop-count", MPV_FORMAT_INT64) => {
                st.dropped_frames = *(prop.data as *const i64)
            }
            (k, MPV_FORMAT_STRING) => {
                let cstr_ptr = *(prop.data as *const *const c_char);
                if !cstr_ptr.is_null() {
                    let s = CStr::from_ptr(cstr_ptr).to_string_lossy().into_owned();
                    match k {
                        "secondary-sid" => {
                            st.secondary_sid =
                                s.trim().parse::<i64>().ok().filter(|&id| id > 0);
                        }
                        "video-codec" => st.video_codec = s,
                        "audio-codec-name" => st.audio_codec = s,
                        "hwdec-current" => st.hwdec_current = s,
                        "video-params/primaries" => st.color_primaries = s,
                        "video-params/gamma" => {
                            st.color_gamma = s;
                            let passthrough =
                                resolve_hdr_passthrough(current_hdr_mode, st.monitor_hdr.hdr_active);
                            st.hdr_pipeline_label =
                                compute_hdr_pipeline_label(&st.color_gamma, passthrough);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn locate_libmpv_library(app: Option<&AppHandle>) -> Option<PathBuf> {
    #[cfg(windows)]
    const NAMES: &[&str] = &["libmpv-2.dll", "mpv-2.dll"];
    #[cfg(target_os = "macos")]
    const NAMES: &[&str] = &["libmpv.2.dylib", "libmpv.dylib"];
    #[cfg(not(any(windows, target_os = "macos")))]
    const NAMES: &[&str] = &["libmpv.so.2", "libmpv.so"];

    let mut search_dirs: Vec<PathBuf> = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(target_os = "macos")]
            if let Some(contents_dir) = dir.parent() {
                // Standard macOS .app bundle layout: Lumina.app/Contents/{Frameworks,Resources}
                search_dirs.push(contents_dir.join("Frameworks"));
                search_dirs.push(contents_dir.join("Resources"));
                search_dirs.push(contents_dir.join("Resources").join("resources"));
            }
            search_dirs.push(dir.to_path_buf());
            search_dirs.push(dir.join("resources"));
        }
    }

    if let Some(app_handle) = app {
        if let Ok(res_dir) = app_handle.path().resource_dir() {
            search_dirs.push(res_dir.clone());
            search_dirs.push(res_dir.join("resources"));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        search_dirs.push(cwd.clone());
        search_dirs.push(cwd.join("resources"));
        search_dirs.push(cwd.join("src-tauri").join("resources"));
    }

    #[cfg(target_os = "macos")]
    {
        // Apple Silicon Homebrew, Intel Homebrew, and MacPorts standard locations
        search_dirs.push(PathBuf::from("/opt/homebrew/lib"));
        search_dirs.push(PathBuf::from("/opt/homebrew/opt/mpv/lib"));
        search_dirs.push(PathBuf::from("/usr/local/lib"));
        search_dirs.push(PathBuf::from("/usr/local/opt/mpv/lib"));
        search_dirs.push(PathBuf::from("/opt/local/lib"));
    }

    for dir in search_dirs {
        for name in NAMES {
            let candidate = dir.join(name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    let env_key = if cfg!(windows) {
        "PATH"
    } else if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    };

    std::env::var_os(env_key).and_then(|paths| {
        std::env::split_paths(&paths).find_map(|dir| {
            NAMES
                .iter()
                .map(|n| dir.join(n))
                .find(|candidate| candidate.exists())
        })
    })
}

/// Keys disallowed from user-supplied expert `mpv.conf` because they either
/// break Lumina's native HWND / NSView compositor or execute external scripts/IPC.
const BLOCKED_MPV_CONF_KEYS: &[&str] = &[
    "vo",
    "wid",
    "gpu-api",
    "gpu-context",
    "border",
    "title-bar",
    "window-dragging",
    "osc",
    "input-default-bindings",
    "input-vo-keyboard",
    "load-scripts",
    "script",
    "scripts",
    "script-opts",
    "script-opts-append",
    "script-opts-add",
    "glsl-shaders",
    "glsl-shaders-append",
    "input-ipc-server",
    "include",
    "config",
    "config-dir",
    "log-file",
    "dump-stats",
    "screenshot-directory",
    "vo-image-outdir",
    "ytdl",
    "ytdl-raw-options",
    "terminal",
];

/// Parses expert-mode `mpv.conf` text into validated `(key, value)` option pairs.
pub fn parse_custom_mpv_conf(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        // Strip inline `# comment` outside quotes
        let mut in_quotes = false;
        let mut quote_char = '"';
        let mut cleaned = String::with_capacity(trimmed.len());
        for ch in trimmed.chars() {
            if !in_quotes && (ch == '"' || ch == '\'') {
                in_quotes = true;
                quote_char = ch;
                cleaned.push(ch);
            } else if in_quotes && ch == quote_char {
                in_quotes = false;
                cleaned.push(ch);
            } else if !in_quotes && ch == '#' {
                break;
            } else {
                cleaned.push(ch);
            }
        }
        let body = cleaned.trim();
        if body.is_empty() {
            continue;
        }
        let (raw_key, raw_val) = match body.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim()),
            None => (body, "yes"),
        };
        let key = raw_key
            .trim_start_matches("--")
            .to_ascii_lowercase();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            continue;
        }
        if BLOCKED_MPV_CONF_KEYS.contains(&key.as_str()) {
            continue;
        }
        let val = raw_val
            .trim_matches('"')
            .trim_matches('\'')
            .trim()
            .to_string();
        if val.contains('\0') {
            continue;
        }
        out.push((key, val));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_custom_mpv_conf_filters_dangerous_keys_and_comments() {
        let raw = r#"
            # High quality scaling
            scale=ewa_lanczossharp # comment
            dither-depth = "auto"
            deband
            --cscale=mitchell
            # Compositor / security blocked keys
            vo=gpu
            wid=12345
            script=/tmp/evil.lua
            input-ipc-server=/tmp/sock
            include=/etc/passwd
            [profile]
            video-sync=display-resample
        "#;
        let parsed = parse_custom_mpv_conf(raw);
        assert_eq!(
            parsed,
            vec![
                ("scale".to_string(), "ewa_lanczossharp".to_string()),
                ("dither-depth".to_string(), "auto".to_string()),
                ("deband".to_string(), "yes".to_string()),
                ("cscale".to_string(), "mitchell".to_string()),
                ("video-sync".to_string(), "display-resample".to_string()),
            ]
        );
    }
}
