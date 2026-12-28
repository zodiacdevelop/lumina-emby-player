use libloading::Library;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, GetStockObject, MonitorFromWindow, BLACK_BRUSH, HBRUSH, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnumChildWindows, GetClassNameW, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, GWL_STYLE, HCURSOR, HICON, NCCALCSIZE_PARAMS,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_MAXIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, WINDOWPLACEMENT, WM_ACTIVATE, WM_APP, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_KEYDOWN, WM_MOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCPAINT, WM_SHOWWINDOW,
    WM_SIZE, WM_WINDOWPOSCHANGED, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME, WS_VISIBLE,
};

#[repr(C)]
struct Win32Point {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn SetFocus(hWnd: isize) -> isize;
    fn GetClientRect(hWnd: isize, lpRect: *mut RECT) -> i32;
    fn ClientToScreen(hWnd: isize, lpPoint: *mut Win32Point) -> i32;
}

const WM_APP_SET_FULLSCREEN: u32 = WM_APP + 0x42;
const WM_APP_SET_VIDEO_VISIBLE: u32 = WM_APP + 0x43;
const WM_STYLECHANGING_MSG: u32 = 0x007C;
const VK_ESCAPE_CODE: usize = 0x1B;
const VK_F11_CODE: usize = 0x7A;

// Windows 10 / 11 DWM Window Attributes (suppresses native 1px DWM border & pop-in transition box!)
const DWMWA_NCRENDERING_POLICY: u32 = 2;
const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;

const DWMNCRP_DISABLED: u32 = 1;
const DWMWCP_DONOTROUND: u32 = 1;
const DWMWCP_ROUND: u32 = 2;
const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

type DwmSetWindowAttributeFn =
    unsafe extern "system" fn(hwnd: isize, dw_attribute: u32, pv_attribute: *const c_void, cb_attribute: u32) -> i32;

struct DwmApiHandle {
    _lib: Library,
    set_attr: DwmSetWindowAttributeFn,
}

unsafe impl Send for DwmApiHandle {}
unsafe impl Sync for DwmApiHandle {}

fn dwm_api() -> Option<&'static DwmApiHandle> {
    static DWM: OnceLock<Option<DwmApiHandle>> = OnceLock::new();
    DWM.get_or_init(|| unsafe {
        let lib = Library::new("dwmapi.dll").ok()?;
        let set_attr = *lib
            .get::<DwmSetWindowAttributeFn>(b"DwmSetWindowAttribute\0")
            .ok()?;
        Some(DwmApiHandle { _lib: lib, set_attr })
    })
    .as_ref()
}

unsafe fn set_dwm_u32(hwnd: HWND, attr: u32, val: u32) {
    if let Some(dwm) = dwm_api() {
        let _ = (dwm.set_attr)(
            hwnd.0 as isize,
            attr,
            &val as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Permanently strips Windows 11 DWM native 1px window border & syncs rounded/square corners
/// so clicking Play or going fullscreen NEVER flashes a native Windows border box.
unsafe fn apply_borderless_dwm_attributes(hwnd: HWND, square_corners: bool, disable_transitions: bool) {
    if disable_transitions {
        set_dwm_u32(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
        set_dwm_u32(hwnd, DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED);
    }
    set_dwm_u32(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    set_dwm_u32(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        if square_corners {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        },
    );
}

#[repr(C)]
struct Win32StyleStruct {
    style_old: u32,
    style_new: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorHdrInfo {
    pub hdr_active: bool,
    pub max_luminance_nits: f32,
    pub min_luminance_nits: f32,
    pub max_full_frame_nits: f32,
    pub monitor_name: String,
    pub color_space_label: String,
}

impl Default for MonitorHdrInfo {
    fn default() -> Self {
        Self {
            hdr_active: false,
            max_luminance_nits: 250.0,
            min_luminance_nits: 0.1,
            max_full_frame_nits: 250.0,
            monitor_name: "Primary Display".to_string(),
            color_space_label: "SDR (sRGB / BT.709)".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
struct SavedFullscreenState {
    saved_rect: RECT,
    saved_style: isize,
    was_maximized: bool,
}

impl Default for SavedFullscreenState {
    fn default() -> Self {
        Self {
            saved_rect: RECT {
                left: 120,
                top: 90,
                right: 1500,
                bottom: 950,
            },
            saved_style: 0,
            was_maximized: false,
        }
    }
}

pub struct WindowCompositor {
    pub main_hwnd_raw: AtomicIsize,
    pub video_hwnd_raw: AtomicIsize,
    pub video_visible: AtomicBool,
    pub is_fullscreen: AtomicBool,
    pub display_changed_flag: AtomicBool,
    pub win32_fs_changed_flag: AtomicBool,
    fs_state: Mutex<SavedFullscreenState>,
}

impl WindowCompositor {
    pub fn new(main_hwnd_isize: isize) -> Result<Arc<Self>, String> {
        let video_hwnd = unsafe { create_video_host_hwnd(main_hwnd_isize)? };

        let comp = Arc::new(Self {
            main_hwnd_raw: AtomicIsize::new(main_hwnd_isize),
            video_hwnd_raw: AtomicIsize::new(video_hwnd.0 as isize),
            video_visible: AtomicBool::new(false),
            is_fullscreen: AtomicBool::new(false),
            display_changed_flag: AtomicBool::new(false),
            win32_fs_changed_flag: AtomicBool::new(false),
            fs_state: Mutex::new(SavedFullscreenState::default()),
        });

        let ref_ptr = Arc::into_raw(comp.clone()) as usize;
        unsafe {
            let main_hwnd = HWND(main_hwnd_isize as *mut c_void);
            apply_borderless_dwm_attributes(main_hwnd, IsZoomed(main_hwnd).as_bool(), false);

            let ok = SetWindowSubclass(
                main_hwnd,
                Some(main_window_subclass_proc),
                0x4C55_4D49,
                ref_ptr,
            );
            if !ok.as_bool() {
                return Err("SetWindowSubclass failed on main Tauri window".to_string());
            }
            // Force initial WM_NCCALCSIZE pass so non-client caption/frame is permanently 0px
            let _ = SetWindowPos(
                main_hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED
                    | SWP_NOACTIVATE
                    | SWP_NOOWNERZORDER
                    | SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
            );
        }

        Ok(comp)
    }

    pub fn video_hwnd_i64(&self) -> i64 {
        self.video_hwnd_raw.load(Ordering::SeqCst) as i64
    }

    /// Dispatches video surface show/hide synchronously onto the Win32 UI thread so cross-thread
    /// Tokio playback launches never race with DWM or flash a native popup border.
    pub fn set_video_layer_visible(&self, visible: bool) {
        self.video_visible.store(visible, Ordering::SeqCst);
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        if main_raw == 0 {
            return;
        }
        unsafe {
            let main_hwnd = HWND(main_raw as *mut c_void);
            let _ = SendMessageW(
                main_hwnd,
                WM_APP_SET_VIDEO_VISIBLE,
                WPARAM(if visible { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }

    unsafe fn apply_video_visible_on_ui_thread(&self, main_hwnd: HWND, visible: bool) {
        let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
        if video_raw == 0 {
            return;
        }
        let video_hwnd = HWND(video_raw as *mut c_void);
        let is_fs = self.is_fullscreen.load(Ordering::SeqCst);
        let square = is_fs || IsZoomed(main_hwnd).as_bool();

        apply_borderless_dwm_attributes(main_hwnd, square, false);
        apply_borderless_dwm_attributes(video_hwnd, square, true);

        if visible && !IsIconic(main_hwnd).as_bool() && IsWindowVisible(main_hwnd).as_bool() {
            // Position and clip video_hwnd to exact client viewport BEFORE showing it!
            sync_video_bounds(main_hwnd, video_hwnd, is_fs);
            let _ = ShowWindow(video_hwnd, SW_SHOWNOACTIVATE);
            sync_video_bounds(main_hwnd, video_hwnd, is_fs);
        } else {
            let _ = ShowWindow(video_hwnd, SW_HIDE);
        }
    }

    pub fn force_sync(&self) {
        if !self.video_visible.load(Ordering::SeqCst) {
            return;
        }
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        if main_raw != 0 {
            unsafe {
                let main_hwnd = HWND(main_raw as *mut c_void);
                let _ = SendMessageW(
                    main_hwnd,
                    WM_APP_SET_VIDEO_VISIBLE,
                    WPARAM(1),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn probe_hdr_status(&self) -> MonitorHdrInfo {
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        if main_raw == 0 {
            return MonitorHdrInfo::default();
        }
        unsafe { query_dxgi_hdr_for_hwnd(HWND(main_raw as *mut c_void)) }
    }

    pub fn is_borderless_fullscreen(&self) -> bool {
        self.is_fullscreen.load(Ordering::SeqCst)
    }

    pub fn set_borderless_fullscreen(&self, target_fs: bool) -> bool {
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        if main_raw == 0 {
            return false;
        }
        unsafe {
            let main_hwnd = HWND(main_raw as *mut c_void);
            let _ = SendMessageW(
                main_hwnd,
                WM_APP_SET_FULLSCREEN,
                WPARAM(if target_fs { 1 } else { 0 }),
                LPARAM(0),
            );
        }
        self.is_fullscreen.load(Ordering::SeqCst)
    }

    unsafe fn apply_fullscreen_on_ui_thread(&self, main_hwnd: HWND, target_fs: bool) {
        let curr_fs = self.is_fullscreen.load(Ordering::SeqCst);
        if curr_fs == target_fs {
            restore_webview_focus(main_hwnd);
            return;
        }

        let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
        let video_hwnd = HWND(video_raw as *mut c_void);

        let hmon = MonitorFromWindow(main_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return;
        }

        let mon_w = (mi.rcMonitor.right - mi.rcMonitor.left).max(640);
        let mon_h = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(360);

        if target_fs {
            {
                let mut st = self.fs_state.lock();
                st.was_maximized = IsZoomed(main_hwnd).as_bool();
                st.saved_style = GetWindowLongPtrW(main_hwnd, GWL_STYLE);

                let mut normal_rect = RECT::default();
                let mut got_normal = false;
                if st.was_maximized {
                    let mut wp = WINDOWPLACEMENT {
                        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    if GetWindowPlacement(main_hwnd, &mut wp).is_ok() {
                        let rw = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                        let rh = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
                        if rw >= 640 && rh >= 400 && (rw < mon_w - 16 || rh < mon_h - 16) {
                            normal_rect = wp.rcNormalPosition;
                            got_normal = true;
                        }
                    }
                }
                if !got_normal {
                    let _ = GetWindowRect(main_hwnd, &mut normal_rect);
                }

                let rw = normal_rect.right - normal_rect.left;
                let rh = normal_rect.bottom - normal_rect.top;
                if rw < 640 || rh < 400 || (rw >= mon_w - 12 && rh >= mon_h - 12) {
                    normal_rect = centered_work_rect(&mi.rcWork, 1380, 860);
                }
                st.saved_rect = normal_rect;
            }

            self.is_fullscreen.store(true, Ordering::SeqCst);

            if IsZoomed(main_hwnd).as_bool() {
                let _ = ShowWindow(main_hwnd, SW_RESTORE);
            }

            apply_borderless_dwm_attributes(main_hwnd, true, false);
            if video_raw != 0 {
                apply_borderless_dwm_attributes(video_hwnd, true, true);
            }

            let chrome_bits = (WS_CAPTION
                | WS_THICKFRAME
                | WS_BORDER
                | WS_DLGFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_MAXIMIZE)
                .0 as isize;
            let curr_style = GetWindowLongPtrW(main_hwnd, GWL_STYLE);
            let fs_style = (curr_style & !chrome_bits)
                | ((WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize);
            SetWindowLongPtrW(main_hwnd, GWL_STYLE, fs_style);

            let _ = SetWindowPos(
                main_hwnd,
                HWND::default(),
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mon_w,
                mon_h,
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
        } else {
            self.is_fullscreen.store(false, Ordering::SeqCst);

            let (saved_rect, saved_style, was_maximized) = {
                let st = self.fs_state.lock();
                (st.saved_rect, st.saved_style, st.was_maximized)
            };

            let base_style = if saved_style != 0 {
                (saved_style & !((WS_POPUP | WS_MAXIMIZE).0 as isize))
                    | ((WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_VISIBLE)
                        .0 as isize)
            } else {
                (WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize
            };
            SetWindowLongPtrW(main_hwnd, GWL_STYLE, base_style);

            let mut target_rect = saved_rect;
            let rw = target_rect.right - target_rect.left;
            let rh = target_rect.bottom - target_rect.top;
            if rw < 640 || rh < 400 || (rw >= mon_w - 12 && rh >= mon_h - 12) {
                target_rect = centered_work_rect(&mi.rcWork, 1380, 860);
            }

            let _ = ShowWindow(main_hwnd, SW_RESTORE);
            let _ = SetWindowPos(
                main_hwnd,
                HWND::default(),
                target_rect.left,
                target_rect.top,
                (target_rect.right - target_rect.left).max(1024),
                (target_rect.bottom - target_rect.top).max(640),
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );

            if was_maximized {
                let _ = ShowWindow(main_hwnd, SW_MAXIMIZE);
            }

            let square = IsZoomed(main_hwnd).as_bool();
            apply_borderless_dwm_attributes(main_hwnd, square, false);
            if video_raw != 0 {
                apply_borderless_dwm_attributes(video_hwnd, square, true);
            }
        }

        if self.video_visible.load(Ordering::SeqCst) && video_raw != 0 {
            sync_video_bounds(main_hwnd, video_hwnd, target_fs);
        }
        restore_webview_focus(main_hwnd);
    }
}

fn centered_work_rect(work: &RECT, pref_w: i32, pref_h: i32) -> RECT {
    let avail_w = (work.right - work.left).max(800);
    let avail_h = (work.bottom - work.top).max(600);
    let w = pref_w.min((avail_w * 88) / 100).max(1024.min(avail_w));
    let h = pref_h.min((avail_h * 86) / 100).max(640.min(avail_h));
    let left = work.left + (avail_w - w) / 2;
    let top = work.top + (avail_h - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

unsafe fn restore_webview_focus(main_hwnd: HWND) {
    let _ = SetForegroundWindow(main_hwnd);
    let mut best_child: isize = 0;

    unsafe extern "system" fn find_webview_cb(child: HWND, lparam: LPARAM) -> BOOL {
        let out_ptr = lparam.0 as *mut isize;
        let mut buf = [0u16; 128];
        let len = GetClassNameW(child, &mut buf) as usize;
        if len > 0 {
            let cls = String::from_utf16_lossy(&buf[..len]);
            if cls.starts_with("Chrome_WidgetWin") || cls.contains("WebView") {
                *out_ptr = child.0 as isize;
                return BOOL(0);
            }
            if *out_ptr == 0 {
                *out_ptr = child.0 as isize;
            }
        }
        BOOL(1)
    }

    let _ = EnumChildWindows(
        main_hwnd,
        Some(find_webview_cb),
        LPARAM(&mut best_child as *mut isize as isize),
    );

    if best_child != 0 {
        let _ = SetFocus(best_child);
    } else {
        let _ = SetFocus(main_hwnd.0 as isize);
    }
}

/// Aligns `video_hwnd` strictly to the exact client-area screen coordinates of `main_hwnd`
/// (using `GetClientRect` + `ClientToScreen` so invisible `WS_THICKFRAME` borders never protrude).
unsafe fn sync_video_bounds(main_hwnd: HWND, video_hwnd: HWND, is_fs: bool) {
    if IsIconic(main_hwnd).as_bool() || !IsWindowVisible(main_hwnd).as_bool() {
        let _ = ShowWindow(video_hwnd, SW_HIDE);
        return;
    }

    let square = is_fs || IsZoomed(main_hwnd).as_bool();
    apply_borderless_dwm_attributes(video_hwnd, square, true);

    let mut client = RECT::default();
    let mut origin = Win32Point { x: 0, y: 0 };
    if GetClientRect(main_hwnd.0 as isize, &mut client) != 0
        && ClientToScreen(main_hwnd.0 as isize, &mut origin) != 0
        && (client.right - client.left) > 0
        && (client.bottom - client.top) > 0
    {
        let w = (client.right - client.left).max(1);
        let h = (client.bottom - client.top).max(1);
        let _ = SetWindowPos(
            video_hwnd,
            main_hwnd,
            origin.x,
            origin.y,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    } else {
        let mut rect = RECT::default();
        if GetWindowRect(main_hwnd, &mut rect).is_ok() {
            let w = (rect.right - rect.left).max(1);
            let h = (rect.bottom - rect.top).max(1);
            let _ = SetWindowPos(
                video_hwnd,
                main_hwnd,
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
}

unsafe extern "system" fn main_window_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    dw_ref_data: usize,
) -> LRESULT {
    if dw_ref_data != 0 {
        let comp = &*(dw_ref_data as *const WindowCompositor);

        match msg {
            WM_APP_SET_FULLSCREEN => {
                comp.apply_fullscreen_on_ui_thread(hwnd, wparam.0 != 0);
                return LRESULT(0);
            }
            WM_APP_SET_VIDEO_VISIBLE => {
                let vis = wparam.0 != 0;
                comp.apply_video_visible_on_ui_thread(hwnd, vis);
                return LRESULT(0);
            }
            WM_STYLECHANGING_MSG => {
                if (wparam.0 as i32) == GWL_STYLE.0 && lparam.0 != 0 {
                    let ss = &mut *(lparam.0 as *mut Win32StyleStruct);
                    if comp.is_fullscreen.load(Ordering::SeqCst) {
                        let forbidden =
                            (WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME | WS_SYSMENU).0;
                        ss.style_new = (ss.style_new & !forbidden) | WS_POPUP.0;
                        return LRESULT(0);
                    }
                }
            }
            // Permanently 0px native non-client caption/border in ALL states (windowed, maximized & fullscreen)!
            WM_NCCALCSIZE => {
                if lparam.0 != 0 {
                    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    let has_mon = GetMonitorInfoW(hmon, &mut mi).as_bool();
                    let target_opt = if comp.is_fullscreen.load(Ordering::SeqCst) && has_mon {
                        Some(mi.rcMonitor)
                    } else if IsZoomed(hwnd).as_bool() && has_mon {
                        Some(mi.rcWork)
                    } else {
                        None
                    };

                    if let Some(rc) = target_opt {
                        if wparam.0 != 0 {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            params.rgrc[0] = rc;
                        } else {
                            let rect_ptr = &mut *(lparam.0 as *mut RECT);
                            *rect_ptr = rc;
                        }
                    }
                }
                return LRESULT(0);
            }
            // Suppress classic Win32 titlebar/border painting in ALL states (including windowed playback!)
            WM_NCACTIVATE => {
                if comp.is_fullscreen.load(Ordering::SeqCst)
                    || comp.video_visible.load(Ordering::Relaxed)
                {
                    return LRESULT(1);
                }
                return DefWindowProcW(hwnd, msg, wparam, LPARAM(-1));
            }
            WM_NCPAINT => {
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wparam.0;
                if comp.is_fullscreen.load(Ordering::SeqCst)
                    && (vk == VK_ESCAPE_CODE || vk == VK_F11_CODE)
                {
                    comp.apply_fullscreen_on_ui_thread(hwnd, false);
                    comp.win32_fs_changed_flag.store(true, Ordering::SeqCst);
                    return LRESULT(0);
                }
            }
            WM_WINDOWPOSCHANGED | WM_MOVE | WM_SIZE | WM_ACTIVATE | WM_SHOWWINDOW => {
                let is_fs = comp.is_fullscreen.load(Ordering::Relaxed);
                let square = is_fs || IsZoomed(hwnd).as_bool();
                apply_borderless_dwm_attributes(hwnd, square, false);

                let video_hwnd = HWND(comp.video_hwnd_raw.load(Ordering::Relaxed) as *mut c_void);
                if comp.video_visible.load(Ordering::Relaxed) {
                    if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                        let _ = ShowWindow(video_hwnd, SW_HIDE);
                    } else {
                        sync_video_bounds(hwnd, video_hwnd, is_fs);
                        let _ = ShowWindow(video_hwnd, SW_SHOWNOACTIVATE);
                    }
                } else if video_hwnd.0 != std::ptr::null_mut() {
                    let _ = ShowWindow(video_hwnd, SW_HIDE);
                }
            }
            WM_DISPLAYCHANGE => {
                comp.display_changed_flag.store(true, Ordering::SeqCst);
            }
            WM_DESTROY => {
                let video_hwnd = HWND(comp.video_hwnd_raw.load(Ordering::Relaxed) as *mut c_void);
                let _ = ShowWindow(video_hwnd, SW_HIDE);
            }
            _ => {}
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn video_host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE | WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return LRESULT(1),
        WM_KEYDOWN if wparam.0 == VK_ESCAPE_CODE || wparam.0 == VK_F11_CODE => {
            let owner_raw = GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            );
            if owner_raw != 0 {
                let _ = PostMessageW(
                    HWND(owner_raw as *mut c_void),
                    WM_KEYDOWN,
                    wparam,
                    lparam,
                );
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn create_video_host_hwnd(main_hwnd_isize: isize) -> Result<HWND, String> {
    let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let class_name: Vec<u16> = "LuminaMpvVideoHost\0".encode_utf16().collect();
    let title: Vec<u16> = "\0".encode_utf16().collect();

    let black_brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(video_host_wnd_proc),
        hInstance: hinstance.into(),
        hIcon: HICON::default(),
        hCursor: HCURSOR::default(),
        hbrBackground: black_brush,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    let _ = RegisterClassExW(&wc);

    let main_hwnd = HWND(main_hwnd_isize as *mut c_void);
    let mut rect = RECT {
        left: 100,
        top: 100,
        right: 1380,
        bottom: 820,
    };
    let _ = GetWindowRect(main_hwnd, &mut rect);

    let video_hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
        PCWSTR(class_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        rect.left,
        rect.top,
        (rect.right - rect.left).max(640),
        (rect.bottom - rect.top).max(360),
        None,
        None,
        hinstance,
        None,
    )
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    SetWindowLongPtrW(
        video_hwnd,
        windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
        main_hwnd_isize,
    );

    apply_borderless_dwm_attributes(video_hwnd, IsZoomed(main_hwnd).as_bool(), true);

    let _ = ShowWindow(video_hwnd, SW_HIDE);
    Ok(video_hwnd)
}

unsafe fn query_dxgi_hdr_for_hwnd(hwnd: HWND) -> MonitorHdrInfo {
    let target_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
        return MonitorHdrInfo::default();
    };

    let mut fallback: Option<MonitorHdrInfo> = None;
    let mut adapter_idx = 0u32;
    while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
        adapter_idx += 1;
        let mut output_idx = 0u32;
        while let Ok(output) = adapter.EnumOutputs(output_idx) {
            output_idx += 1;
            if let Ok(output6) = output.cast::<IDXGIOutput6>() {
                if let Ok(desc1) = output6.GetDesc1() {
                    let name_len = desc1
                        .DeviceName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc1.DeviceName.len());
                    let monitor_name = String::from_utf16_lossy(&desc1.DeviceName[..name_len]);
                    let hdr_active =
                        desc1.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                    let info = MonitorHdrInfo {
                        hdr_active,
                        max_luminance_nits: desc1.MaxLuminance,
                        min_luminance_nits: desc1.MinLuminance,
                        max_full_frame_nits: desc1.MaxFullFrameLuminance,
                        monitor_name,
                        color_space_label: if hdr_active {
                            format!("HDR10 PQ (BT.2020 · {:.0} nits)", desc1.MaxLuminance)
                        } else {
                            "SDR (sRGB / BT.709)".to_string()
                        },
                    };
                    if desc1.Monitor == target_monitor {
                        return info;
                    }
                    if fallback.is_none() {
                        fallback = Some(info);
                    }
                }
            }
        }
    }

    fallback.unwrap_or_default()
}
