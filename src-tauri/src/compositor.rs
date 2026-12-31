use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, WebviewWindow};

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
            color_space_label: if cfg!(target_os = "macos") {
                "SDR (Display P3 / sRGB)".to_string()
            } else {
                "SDR (sRGB / BT.709)".to_string()
            },
        }
    }
}

// ============================================================================
// WINDOWS 10 / 11 NATIVE DUAL-HWND DIRECT3D 11 + BORDERLESS DWM COMPOSITOR
// ============================================================================
#[cfg(windows)]
mod imp {
    use super::*;
    use libloading::Library;
    use parking_lot::Mutex;
    use std::sync::OnceLock;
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
        ShowWindow, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, GWL_STYLE, HCURSOR, HICON,
        NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MAXIMIZE, SW_RESTORE,
        SW_SHOWNOACTIVATE, WINDOWPLACEMENT, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_DISPLAYCHANGE,
        WM_KEYDOWN, WM_MOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCPAINT, WM_SHOWWINDOW, WM_SIZE,
        WM_WINDOWPOSCHANGED, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
        WS_DLGFRAME, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_STATICEDGE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
        WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Win32Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Win32MinMaxInfo {
        pt_reserved: Win32Point,
        pt_max_size: Win32Point,
        pt_max_position: Win32Point,
        pt_min_track_size: Win32Point,
        pt_max_track_size: Win32Point,
    }

    #[repr(C)]
    struct Win32WindowPos {
        hwnd: isize,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetFocus(hWnd: isize) -> isize;
        fn GetClientRect(hWnd: isize, lpRect: *mut RECT) -> i32;
        fn ClientToScreen(hWnd: isize, lpPoint: *mut Win32Point) -> i32;
        fn GetWindowDC(hWnd: isize) -> isize;
        fn ReleaseDC(hWnd: isize, hDC: isize) -> i32;
        fn SetWindowRgn(hWnd: isize, hRgn: isize, bRedraw: i32) -> i32;
        fn GetWindowRgn(hWnd: isize, hRgn: isize) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn PatBlt(hdc: isize, x: i32, y: i32, w: i32, h: i32, rop: u32) -> i32;
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn DeleteObject(ho: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(esFlags: u32) -> u32;
    }

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

    const WM_APP_SET_FULLSCREEN: u32 = WM_APP + 0x42;
    const WM_APP_SET_VIDEO_VISIBLE: u32 = WM_APP + 0x43;
    const WM_APP_SET_PREVENT_SLEEP: u32 = WM_APP + 0x44;
    const WM_SETTEXT_MSG: u32 = 0x000C;
    const WM_ERASEBKGND_MSG: u32 = 0x0014;
    const WM_GETMINMAXINFO_MSG: u32 = 0x0024;
    const WM_WINDOWPOSCHANGING_MSG: u32 = 0x0046;
    const WM_STYLECHANGING_MSG: u32 = 0x007C;
    const WM_STYLECHANGED_MSG: u32 = 0x007D;
    const WM_SETICON_MSG: u32 = 0x0080;
    const WM_NCUAHDRAWCAPTION_MSG: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME_MSG: u32 = 0x00AF;
    const ROP_BLACKNESS: u32 = 0x0000_0042;
    const VK_ESCAPE_CODE: usize = 0x1B;
    const VK_F11_CODE: usize = 0x7A;

    const DWMWA_NCRENDERING_POLICY: u32 = 2;
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;

    const DWMNCRP_DISABLED: u32 = 1;
    const DWMNCRP_ENABLED: u32 = 2;
    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

    type DwmSetWindowAttributeFn = unsafe extern "system" fn(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;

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

    unsafe fn apply_borderless_dwm_attributes(
        hwnd: HWND,
        square_corners: bool,
        disable_transitions: bool,
    ) {
        if disable_transitions {
            set_dwm_u32(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
        }
        set_dwm_u32(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            if square_corners {
                DWMNCRP_DISABLED
            } else {
                DWMNCRP_ENABLED
            },
        );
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

    #[inline]
    fn forbidden_chrome_styles() -> u32 {
        (WS_CAPTION | WS_BORDER | WS_DLGFRAME).0
    }

    #[inline]
    fn forbidden_chrome_exstyles() -> u32 {
        // Note: win32kfull automatically forces WS_EX_WINDOWEDGE whenever WS_THICKFRAME is set,
        // so stripping WS_EX_WINDOWEDGE would cause redundant SetWindowLongPtrW calls on WM_MOVE.
        // With WS_CAPTION stripped + DWMNCRP_ENABLED + DWMWA_COLOR_NONE, zero border is drawn.
        (WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE).0
    }

    unsafe fn clear_uxtheme_window_region(hwnd: HWND) {
        let probe = CreateRectRgn(0, 0, 0, 0);
        if probe != 0 {
            let rgn_type = GetWindowRgn(hwnd.0 as isize, probe);
            let _ = DeleteObject(probe);
            if rgn_type != 0 {
                let _ = SetWindowRgn(hwnd.0 as isize, 0, 0);
            }
        }
    }

    /// Zeroes `main_hwnd`'s 32bpp DWM GDI Redirection Bitmap to `ARGB(0, 0, 0, 0)`.
    /// Because `tao` enables `DwmEnableBlurBehindWindow` with an empty region on
    /// transparent windows, `ROP_BLACKNESS` (`0x00000000`) produces 100% alpha-transparent
    /// pixels, wiping out any classic/Vista non-client frame painted by `user32`/`uxtheme`.
    unsafe fn scrub_transparent_gdi_surface(hwnd: HWND) {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = (rect.right - rect.left).max(1);
            let h = (rect.bottom - rect.top).max(1);
            let hdc = GetWindowDC(hwnd.0 as isize);
            if hdc != 0 {
                let _ = PatBlt(hdc, 0, 0, w, h, ROP_BLACKNESS);
                let _ = ReleaseDC(hwnd.0 as isize, hdc);
            }
        }
    }

    /// Permanently strips `WS_CAPTION | WS_BORDER | WS_DLGFRAME` and 3D border extended
    /// styles from `main_hwnd` while keeping `WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX
    /// | WS_MAXIMIZEBOX` in windowed/maximized mode so 8-edge resize, Aero Snap, drag,
    /// and taskbar minimize/maximize continue to work natively.
    unsafe fn sanitize_main_window_styles(hwnd: HWND, is_fullscreen: bool) {
        let curr_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let desired_style = if is_fullscreen {
            let strip = (WS_CAPTION
                | WS_BORDER
                | WS_DLGFRAME
                | WS_THICKFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_MAXIMIZE)
                .0 as isize;
            let add = (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize;
            (curr_style & !strip) | add
        } else {
            let strip = (WS_CAPTION | WS_BORDER | WS_DLGFRAME | WS_POPUP).0 as isize;
            let add = (WS_THICKFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_CLIPCHILDREN
                | WS_CLIPSIBLINGS)
                .0 as isize;
            (curr_style & !strip) | add
        };
        if desired_style != curr_style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, desired_style);
        }

        let curr_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let desired_ex = curr_ex & !(forbidden_chrome_exstyles() as isize);
        if desired_ex != curr_ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired_ex);
        }

        clear_uxtheme_window_region(hwnd);
    }

    #[repr(C)]
    struct Win32StyleStruct {
        style_old: u32,
        style_new: u32,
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
        pub fn new(_app: AppHandle, main_win: &WebviewWindow) -> Result<Arc<Self>, String> {
            let main_hwnd_isize = main_win.hwnd().map(|h| h.0 as isize).unwrap_or(0);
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
                let ok = SetWindowSubclass(
                    main_hwnd,
                    Some(main_window_subclass_proc),
                    0x4C55_4D49,
                    ref_ptr,
                );
                if !ok.as_bool() {
                    return Err("SetWindowSubclass failed on main Tauri window".to_string());
                }

                sanitize_main_window_styles(main_hwnd, false);
                apply_borderless_dwm_attributes(main_hwnd, IsZoomed(main_hwnd).as_bool(), false);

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
                        | SWP_NOMOVE
                        | SWP_NOSIZE,
                );
                clear_uxtheme_window_region(main_hwnd);
                scrub_transparent_gdi_surface(main_hwnd);
            }

            Ok(comp)
        }

        pub fn main_window_handle_isize(&self) -> isize {
            self.main_hwnd_raw.load(Ordering::SeqCst)
        }

        pub fn video_hwnd_i64(&self) -> i64 {
            self.video_hwnd_raw.load(Ordering::SeqCst) as i64
        }

        pub fn macos_cgl_context_ptr(&self) -> *mut c_void {
            std::ptr::null_mut()
        }

        pub fn macos_metal_layer_ptr(&self) -> *mut c_void {
            std::ptr::null_mut()
        }

        pub fn activate_macos_metal_surface(&self, _active: bool) {}

        pub fn set_macos_pip_space_behavior(&self, _enabled: bool) {}

        pub fn backing_pixel_size(&self) -> (i32, i32) {
            (0, 0)
        }

        pub fn take_backing_resized_flag(&self) -> bool {
            false
        }

        pub fn set_playback_prevent_sleep(&self, prevent: bool) {
            let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
            if main_raw == 0 {
                return;
            }
            unsafe {
                let main_hwnd = HWND(main_raw as *mut c_void);
                let _ = PostMessageW(
                    main_hwnd,
                    WM_APP_SET_PREVENT_SLEEP,
                    WPARAM(if prevent { 1 } else { 0 }),
                    LPARAM(0),
                );
            }
        }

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

        pub fn set_window_controls_visible(&self, _visible: bool) {}

        pub fn notify_window_geometry_or_screen_changed(&self) {}

        unsafe fn apply_video_visible_on_ui_thread(&self, main_hwnd: HWND, visible: bool) {
            if visible {
                let _ = SetThreadExecutionState(
                    ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                );
            } else {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }

            let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
            if video_raw == 0 {
                return;
            }
            let video_hwnd = HWND(video_raw as *mut c_void);
            let is_fs = self.is_fullscreen.load(Ordering::SeqCst);
            let square = is_fs || IsZoomed(main_hwnd).as_bool();

            sanitize_main_window_styles(main_hwnd, is_fs);
            apply_borderless_dwm_attributes(main_hwnd, square, false);
            apply_borderless_dwm_attributes(video_hwnd, square, true);
            if visible {
                scrub_transparent_gdi_surface(main_hwnd);
            }

            if visible && !IsIconic(main_hwnd).as_bool() && IsWindowVisible(main_hwnd).as_bool() {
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
                    let _ = SendMessageW(main_hwnd, WM_APP_SET_VIDEO_VISIBLE, WPARAM(1), LPARAM(0));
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

                sanitize_main_window_styles(main_hwnd, true);

                let _ = SetWindowPos(
                    main_hwnd,
                    HWND::default(),
                    mi.rcMonitor.left,
                    mi.rcMonitor.top,
                    mon_w,
                    mon_h,
                    SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
                clear_uxtheme_window_region(main_hwnd);
                scrub_transparent_gdi_surface(main_hwnd);
            } else {
                self.is_fullscreen.store(false, Ordering::SeqCst);

                let (saved_rect, saved_style, was_maximized) = {
                    let st = self.fs_state.lock();
                    (st.saved_rect, st.saved_style, st.was_maximized)
                };

                let strip_bits =
                    (WS_CAPTION | WS_BORDER | WS_DLGFRAME | WS_POPUP | WS_MAXIMIZE).0 as isize;
                let keep_bits = (WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_SYSMENU
                    | WS_CLIPCHILDREN
                    | WS_CLIPSIBLINGS
                    | WS_VISIBLE)
                    .0 as isize;
                let base_style = if saved_style != 0 {
                    (saved_style & !strip_bits) | keep_bits
                } else {
                    keep_bits
                };
                SetWindowLongPtrW(main_hwnd, GWL_STYLE, base_style);
                sanitize_main_window_styles(main_hwnd, false);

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
                clear_uxtheme_window_region(main_hwnd);
                scrub_transparent_gdi_surface(main_hwnd);
            }

            if self.video_visible.load(Ordering::SeqCst) && video_raw != 0 {
                sync_video_bounds(main_hwnd, video_hwnd, target_fs);
            }
            restore_webview_focus(main_hwnd);
        }
    }

    /// Computes the exact maximized work-area rectangle for a borderless window without
    /// `WS_CAPTION`. Without explicit `WM_GETMINMAXINFO` / `WM_WINDOWPOSCHANGING` bounds,
    /// `win32kfull` maximizes a captionless `WS_THICKFRAME` window across the entire
    /// `rcMonitor` (plus padded frame overhang), causing Windows Shell (`CRudeAppLauncher`)
    /// to treat the window as fullscreen, demote `Shell_TrayWnd` behind `main_hwnd`, and let
    /// `main_hwnd`'s transparent overhang swallow all clicks on the Windows Taskbar.
    fn maximized_work_rect(mi: &MONITORINFO) -> RECT {
        let mut rc = mi.rcWork;
        if rc.left <= mi.rcMonitor.left
            && rc.top <= mi.rcMonitor.top
            && rc.right >= mi.rcMonitor.right
            && rc.bottom >= mi.rcMonitor.bottom
        {
            // Auto-hide taskbar (`rcWork == rcMonitor`): keep 1px clear so Windows Shell
            // never classifies maximized mode as exclusive fullscreen.
            rc.bottom = (rc.bottom - 1).max(rc.top + 1);
        }
        rc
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
                WM_APP_SET_PREVENT_SLEEP => {
                    if wparam.0 != 0 && comp.video_visible.load(Ordering::Relaxed) {
                        let _ = SetThreadExecutionState(
                            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                        );
                    } else {
                        let _ = SetThreadExecutionState(ES_CONTINUOUS);
                    }
                    return LRESULT(0);
                }
                WM_STYLECHANGING_MSG if lparam.0 != 0 => {
                    let which = wparam.0 as i32;
                    let ss = &mut *(lparam.0 as *mut Win32StyleStruct);
                    if which == GWL_STYLE.0 {
                        if comp.is_fullscreen.load(Ordering::SeqCst) {
                            let forbidden = (WS_CAPTION
                                | WS_THICKFRAME
                                | WS_BORDER
                                | WS_DLGFRAME
                                | WS_SYSMENU
                                | WS_MINIMIZEBOX
                                | WS_MAXIMIZEBOX)
                                .0;
                            ss.style_new = (ss.style_new & !forbidden)
                                | (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0;
                        } else {
                            ss.style_new = (ss.style_new & !forbidden_chrome_styles())
                                | (WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0;
                        }
                        return LRESULT(0);
                    } else if which == GWL_EXSTYLE.0 {
                        ss.style_new &= !forbidden_chrome_exstyles();
                        return LRESULT(0);
                    }
                }
                WM_STYLECHANGED_MSG => {
                    clear_uxtheme_window_region(hwnd);
                    scrub_transparent_gdi_surface(hwnd);
                    return LRESULT(0);
                }
                WM_ERASEBKGND_MSG => {
                    if wparam.0 != 0 {
                        let mut rect = RECT::default();
                        let (w, h) = if GetWindowRect(hwnd, &mut rect).is_ok() {
                            (
                                (rect.right - rect.left).max(1),
                                (rect.bottom - rect.top).max(1),
                            )
                        } else {
                            (4096, 4096)
                        };
                        let _ = PatBlt(wparam.0 as isize, 0, 0, w, h, ROP_BLACKNESS);
                    }
                    return LRESULT(1);
                }
                WM_GETMINMAXINFO_MSG => {
                    let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                    if !comp.is_fullscreen.load(Ordering::SeqCst) && lparam.0 != 0 {
                        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                            let work = maximized_work_rect(&mi);
                            let work_w = (work.right - work.left).max(1);
                            let work_h = (work.bottom - work.top).max(1);
                            let mmi = &mut *(lparam.0 as *mut Win32MinMaxInfo);
                            mmi.pt_max_position.x = work.left - mi.rcMonitor.left;
                            mmi.pt_max_position.y = work.top - mi.rcMonitor.top;
                            mmi.pt_max_size.x = work_w;
                            mmi.pt_max_size.y = work_h;
                            mmi.pt_max_track_size.x = mmi.pt_max_track_size.x.max(work_w);
                            mmi.pt_max_track_size.y = mmi.pt_max_track_size.y.max(work_h);
                        }
                    }
                    return res;
                }
                WM_WINDOWPOSCHANGING_MSG
                    if !comp.is_fullscreen.load(Ordering::SeqCst)
                        && IsZoomed(hwnd).as_bool()
                        && lparam.0 != 0 =>
                {
                    let wp = &mut *(lparam.0 as *mut Win32WindowPos);
                    let moving = (wp.flags & SWP_NOMOVE.0) == 0;
                    let sizing = (wp.flags & SWP_NOSIZE.0) == 0;
                    if moving || sizing {
                        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                            let work = maximized_work_rect(&mi);
                            if moving {
                                wp.x = work.left;
                                wp.y = work.top;
                            }
                            if sizing {
                                wp.cx = (work.right - work.left).max(1);
                                wp.cy = (work.bottom - work.top).max(1);
                            }
                        }
                    }
                }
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
                            Some(maximized_work_rect(&mi))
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
                WM_NCACTIVATE => {
                    let is_fs = comp.is_fullscreen.load(Ordering::Relaxed);
                    sanitize_main_window_styles(hwnd, is_fs);
                    let res = DefSubclassProc(hwnd, msg, wparam, LPARAM(-1));
                    scrub_transparent_gdi_surface(hwnd);
                    return res;
                }
                WM_SETTEXT_MSG | WM_SETICON_MSG => {
                    let is_fs = comp.is_fullscreen.load(Ordering::Relaxed);
                    sanitize_main_window_styles(hwnd, is_fs);
                    let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                    scrub_transparent_gdi_surface(hwnd);
                    return res;
                }
                WM_NCPAINT | WM_NCUAHDRAWCAPTION_MSG | WM_NCUAHDRAWFRAME_MSG => {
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
                    sanitize_main_window_styles(hwnd, is_fs);
                    apply_borderless_dwm_attributes(hwnd, square, false);
                    if msg == WM_SIZE || msg == WM_SHOWWINDOW {
                        scrub_transparent_gdi_surface(hwnd);
                    }

                    let video_hwnd =
                        HWND(comp.video_hwnd_raw.load(Ordering::Relaxed) as *mut c_void);
                    if comp.video_visible.load(Ordering::Relaxed) {
                        if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                            let _ = ShowWindow(video_hwnd, SW_HIDE);
                        } else {
                            if !IsWindowVisible(video_hwnd).as_bool() {
                                let _ = ShowWindow(video_hwnd, SW_SHOWNOACTIVATE);
                            }
                            sync_video_bounds(hwnd, video_hwnd, is_fs);
                        }
                    } else if !video_hwnd.0.is_null() {
                        let _ = ShowWindow(video_hwnd, SW_HIDE);
                    }
                }
                WM_DISPLAYCHANGE => {
                    comp.display_changed_flag.store(true, Ordering::SeqCst);
                    scrub_transparent_gdi_surface(hwnd);
                }
                WM_DESTROY => {
                    let _ = SetThreadExecutionState(ES_CONTINUOUS);
                    let video_hwnd =
                        HWND(comp.video_hwnd_raw.load(Ordering::Relaxed) as *mut c_void);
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
            WM_NCCALCSIZE | WM_NCPAINT | WM_NCUAHDRAWCAPTION_MSG | WM_NCUAHDRAWFRAME_MSG => {
                return LRESULT(0)
            }
            WM_NCACTIVATE => return LRESULT(1),
            WM_KEYDOWN if wparam.0 == VK_ESCAPE_CODE || wparam.0 == VK_F11_CODE => {
                let owner_raw = GetWindowLongPtrW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                );
                if owner_raw != 0 {
                    let _ =
                        PostMessageW(HWND(owner_raw as *mut c_void), WM_KEYDOWN, wparam, lparam);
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
}

// ============================================================================
// MACOS NATIVE NSOPENGLVIEW (RETINA 2X + 64-BIT FLOAT APPLE EDR XDR) COMPOSITOR
// ============================================================================
#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use parking_lot::Mutex;
    use std::ffi::{c_char, c_int, CStr};
    use std::sync::atomic::AtomicI32;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use tauri::{Emitter, Manager};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NSPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NSSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }

    type ObjcMsgSendRaw = unsafe extern "C" fn();

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_allocateClassPair(
            superclass: *mut c_void,
            name: *const c_char,
            extra_bytes: usize,
        ) -> *mut c_void;
        fn class_addMethod(
            cls: *mut c_void,
            name: *mut c_void,
            imp: *const c_void,
            types: *const c_char,
        ) -> i8;
        fn objc_registerClassPair(cls: *mut c_void);
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
        fn objc_msgSend();
    }

    #[cfg(target_arch = "x86_64")]
    #[link(name = "objc")]
    extern "C" {
        fn objc_msgSend_stret();
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    #[link(name = "Foundation", kind = "framework")]
    extern "C" {}
    #[link(name = "QuartzCore", kind = "framework")]
    extern "C" {}
    #[link(name = "OpenGL", kind = "framework")]
    extern "C" {
        fn CGLLockContext(ctx: *mut c_void) -> i32;
        fn CGLUnlockContext(ctx: *mut c_void) -> i32;
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: *const c_void,
            assertion_level: u32,
            assertion_name: *const c_void,
            assertion_id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    extern "C" {
        fn pthread_main_np() -> c_int;
    }

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;
    const NS_VIEW_WIDTH_HEIGHT_SIZABLE: usize = 2 | 16; // NSViewWidthSizable | NSViewHeightSizable
    const NS_WINDOW_BELOW: isize = -1; // NSWindowOrderingMode::NSWindowBelow
    const NS_OPENGL_CTX_SWAP_INTERVAL: isize = 222; // NSOpenGLContextParameterSwapInterval
    const NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES: usize = 1 << 0;
    const NS_WINDOW_COLLECTION_FULLSCREEN_AUXILIARY: usize = 1 << 8;
    const MTL_PIXEL_FORMAT_RGBA16_FLOAT: usize = 115;

    #[cfg(target_arch = "aarch64")]
    const BOOL_METHOD_ENCODING: &CStr = c"B@:";
    #[cfg(not(target_arch = "aarch64"))]
    const BOOL_METHOD_ENCODING: &CStr = c"c@:";

    struct AutoreleasePool(*mut c_void);

    impl AutoreleasePool {
        fn new() -> Self {
            Self(unsafe { objc_autoreleasePoolPush() })
        }
    }

    impl Drop for AutoreleasePool {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    objc_autoreleasePoolPop(self.0);
                }
            }
        }
    }

    unsafe fn cls(name: &CStr) -> *mut c_void {
        objc_getClass(name.as_ptr())
    }

    unsafe fn sel(name: &CStr) -> *mut c_void {
        sel_registerName(name.as_ptr())
    }

    unsafe fn msg_void0(obj: *mut c_void, s: *mut c_void) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s);
    }

    unsafe fn msg_ptr0(obj: *mut c_void, s: *mut c_void) -> *mut c_void {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s)
    }

    unsafe fn msg_ptr_usize(obj: *mut c_void, s: *mut c_void, a: usize) -> *mut c_void {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a)
    }

    unsafe fn msg_ptr_u32ptr(obj: *mut c_void, s: *mut c_void, a: *const u32) -> *mut c_void {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, *const u32) -> *mut c_void;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a)
    }

    unsafe fn msg_bool_ptr(obj: *mut c_void, s: *mut c_void, a: *mut c_void) -> bool {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i8;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a) != 0
    }

    unsafe fn msg_f64_0(obj: *mut c_void, s: *mut c_void) -> f64 {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s)
    }

    unsafe fn msg_usize_0(obj: *mut c_void, s: *mut c_void) -> usize {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s)
    }

    unsafe fn msg_void_i8(obj: *mut c_void, s: *mut c_void, a: i8) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, i8);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a);
    }

    unsafe fn msg_void_f64(obj: *mut c_void, s: *mut c_void, a: f64) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, f64);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a);
    }

    unsafe fn msg_void_usize(obj: *mut c_void, s: *mut c_void, a: usize) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, usize);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a);
    }

    unsafe fn msg_void_ptr(obj: *mut c_void, s: *mut c_void, a: *mut c_void) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, a);
    }

    unsafe fn msg_set_gl_ctx_param(gl_ctx: *mut c_void, val: *const i32, param: isize) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, *const i32, isize);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(gl_ctx, sel(c"setValues:forParameter:"), val, param);
    }

    unsafe fn msg_add_subview_ordered(
        parent: *mut c_void,
        child: *mut c_void,
        positioned: isize,
        rel: *mut c_void,
    ) {
        type F =
            unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, isize, *mut c_void);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(
            parent,
            sel(c"addSubview:positioned:relativeTo:"),
            child,
            positioned,
            rel,
        );
    }

    unsafe fn msg_init_gl_view(
        obj: *mut c_void,
        rect: NSRect,
        pixel_format: *mut c_void,
    ) -> *mut c_void {
        type F =
            unsafe extern "C" fn(*mut c_void, *mut c_void, NSRect, *mut c_void) -> *mut c_void;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, sel(c"initWithFrame:pixelFormat:"), rect, pixel_format)
    }

    unsafe fn msg_set_frame(obj: *mut c_void, rect: NSRect) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, NSRect);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, sel(c"setFrame:"), rect);
    }

    unsafe fn msg_init_with_frame(obj: *mut c_void, rect: NSRect) -> *mut c_void {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, NSRect) -> *mut c_void;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, sel(c"initWithFrame:"), rect)
    }

    unsafe fn msg_void_size(obj: *mut c_void, s: *mut c_void, size: NSSize) {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, NSSize);
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(obj, s, size);
    }

    #[cfg(target_arch = "aarch64")]
    unsafe fn msg_get_bounds(view: *mut c_void) -> NSRect {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void) -> NSRect;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(view, sel(c"bounds"))
    }

    #[cfg(target_arch = "x86_64")]
    unsafe fn msg_get_bounds(view: *mut c_void) -> NSRect {
        type F = unsafe extern "C" fn(*mut NSRect, *mut c_void, *mut c_void);
        let mut out = NSRect::default();
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend_stret);
        f(&mut out, view, sel(c"bounds"));
        out
    }

    #[cfg(target_arch = "aarch64")]
    unsafe fn msg_convert_rect_to_backing(view: *mut c_void, rect: NSRect) -> NSRect {
        type F = unsafe extern "C" fn(*mut c_void, *mut c_void, NSRect) -> NSRect;
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend);
        f(view, sel(c"convertRectToBacking:"), rect)
    }

    #[cfg(target_arch = "x86_64")]
    unsafe fn msg_convert_rect_to_backing(view: *mut c_void, rect: NSRect) -> NSRect {
        type F = unsafe extern "C" fn(*mut NSRect, *mut c_void, *mut c_void, NSRect);
        let mut out = NSRect::default();
        let f = std::mem::transmute::<ObjcMsgSendRaw, F>(objc_msgSend_stret);
        f(&mut out, view, sel(c"convertRectToBacking:"), rect);
        out
    }

    unsafe fn locked_gl_ctx_update(gl_ctx: *mut c_void, bind_view: Option<*mut c_void>) {
        if gl_ctx.is_null() {
            return;
        }
        let cgl_ctx = msg_ptr0(gl_ctx, sel(c"CGLContextObj"));
        if !cgl_ctx.is_null() {
            let _ = CGLLockContext(cgl_ctx);
        }
        if let Some(v) = bind_view {
            if !v.is_null() {
                msg_void_ptr(gl_ctx, sel(c"setView:"), v);
            }
        }
        msg_void0(gl_ctx, sel(c"update"));
        if !cgl_ctx.is_null() {
            let _ = CGLUnlockContext(cgl_ctx);
        }
    }

    unsafe fn sync_gl_view_corner_mask(gl_view: *mut c_void, is_fullscreen: bool) {
        if gl_view.is_null() {
            return;
        }
        msg_void_i8(gl_view, sel(c"setWantsLayer:"), 1);
        let layer = msg_ptr0(gl_view, sel(c"layer"));
        if !layer.is_null() {
            let radius = if is_fullscreen { 0.0 } else { 10.0 };
            let mask: i8 = if is_fullscreen { 0 } else { 1 };
            if msg_bool_ptr(layer, sel(c"respondsToSelector:"), sel(c"setCornerRadius:")) {
                msg_void_f64(layer, sel(c"setCornerRadius:"), radius);
            }
            if msg_bool_ptr(layer, sel(c"respondsToSelector:"), sel(c"setMasksToBounds:")) {
                msg_void_i8(layer, sel(c"setMasksToBounds:"), mask);
            }
            let edr_layer_sel = sel(c"setWantsExtendedDynamicRangeContent:");
            if msg_bool_ptr(layer, sel(c"respondsToSelector:"), edr_layer_sel) {
                msg_void_i8(layer, edr_layer_sel, 1);
            }
        }
    }

    unsafe extern "C" fn metal_view_make_backing_layer(
        _this: *mut c_void,
        _cmd: *mut c_void,
    ) -> *mut c_void {
        let metal_cls = cls(c"CAMetalLayer");
        if metal_cls.is_null() {
            let ca_cls = cls(c"CALayer");
            return if ca_cls.is_null() {
                std::ptr::null_mut()
            } else {
                msg_ptr0(ca_cls, sel(c"layer"))
            };
        }
        msg_ptr0(metal_cls, sel(c"layer"))
    }

    fn ensure_metal_video_view_class() -> *mut c_void {
        static METAL_CLS: OnceLock<usize> = OnceLock::new();
        *METAL_CLS.get_or_init(|| unsafe {
            let existing = cls(c"LuminaMpvMetalVideoView");
            if !existing.is_null() {
                return existing as usize;
            }
            let super_cls = cls(c"NSView");
            if super_cls.is_null() {
                return 0;
            }
            let pair = objc_allocateClassPair(super_cls, c"LuminaMpvMetalVideoView".as_ptr(), 0);
            if pair.is_null() {
                return super_cls as usize;
            }
            let _ = class_addMethod(
                pair,
                sel(c"makeBackingLayer"),
                metal_view_make_backing_layer as *const c_void,
                c"@@:".as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"hitTest:"),
                video_view_hit_test as *const c_void,
                c"@@:{CGPoint=dd}".as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"acceptsFirstResponder"),
                video_view_no as *const c_void,
                BOOL_METHOD_ENCODING.as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"mouseDownCanMoveWindow"),
                video_view_no as *const c_void,
                BOOL_METHOD_ENCODING.as_ptr(),
            );
            objc_registerClassPair(pair);
            pair as usize
        }) as *mut c_void
    }

    unsafe fn sync_metal_layer_metrics(
        ns_window: *mut c_void,
        metal_view: *mut c_void,
        metal_layer: *mut c_void,
        is_fullscreen: bool,
    ) {
        if metal_view.is_null() || metal_layer.is_null() {
            return;
        }
        let scale_sel = sel(c"backingScaleFactor");
        let scale = if !ns_window.is_null()
            && msg_bool_ptr(ns_window, sel(c"respondsToSelector:"), scale_sel)
        {
            msg_f64_0(ns_window, scale_sel).max(1.0)
        } else {
            2.0
        };
        if msg_bool_ptr(metal_layer, sel(c"respondsToSelector:"), sel(c"setContentsScale:")) {
            msg_void_f64(metal_layer, sel(c"setContentsScale:"), scale);
        }
        let (pw, ph) = compute_backing_pixel_dims(ns_window, metal_view);
        if msg_bool_ptr(metal_layer, sel(c"respondsToSelector:"), sel(c"setDrawableSize:")) {
            msg_void_size(
                metal_layer,
                sel(c"setDrawableSize:"),
                NSSize {
                    width: pw as f64,
                    height: ph as f64,
                },
            );
        }
        sync_gl_view_corner_mask(metal_view, is_fullscreen);
    }

    unsafe fn create_macos_metal_video_subview(
        ns_window: *mut c_void,
    ) -> Option<(*mut c_void, *mut c_void)> {
        let _pool = AutoreleasePool::new();
        if ns_window.is_null() {
            return None;
        }
        let content_view = msg_ptr0(ns_window, sel(c"contentView"));
        if content_view.is_null() {
            return None;
        }
        let view_cls = ensure_metal_video_view_class();
        if view_cls.is_null() {
            return None;
        }
        let bounds = msg_get_bounds(content_view);
        let allocated = msg_ptr0(view_cls, sel(c"alloc"));
        if allocated.is_null() {
            return None;
        }
        let metal_view = msg_init_with_frame(allocated, bounds);
        if metal_view.is_null() {
            return None;
        }
        msg_void_i8(metal_view, sel(c"setWantsLayer:"), 1);
        msg_void_usize(
            metal_view,
            sel(c"setAutoresizingMask:"),
            NS_VIEW_WIDTH_HEIGHT_SIZABLE,
        );

        let layer = msg_ptr0(metal_view, sel(c"layer"));
        if layer.is_null() {
            msg_void0(metal_view, sel(c"release"));
            return None;
        }
        if msg_bool_ptr(layer, sel(c"respondsToSelector:"), sel(c"setPixelFormat:")) {
            msg_void_usize(layer, sel(c"setPixelFormat:"), MTL_PIXEL_FORMAT_RGBA16_FLOAT);
        }
        if msg_bool_ptr(
            layer,
            sel(c"respondsToSelector:"),
            sel(c"setWantsExtendedDynamicRangeContent:"),
        ) {
            msg_void_i8(layer, sel(c"setWantsExtendedDynamicRangeContent:"), 1);
        }
        if msg_bool_ptr(layer, sel(c"respondsToSelector:"), sel(c"setOpaque:")) {
            msg_void_i8(layer, sel(c"setOpaque:"), 1);
        }

        msg_add_subview_ordered(
            content_view,
            metal_view,
            NS_WINDOW_BELOW,
            std::ptr::null_mut(),
        );
        msg_void0(metal_view, sel(c"release"));

        sync_metal_layer_metrics(ns_window, metal_view, layer, false);
        msg_void_i8(metal_view, sel(c"setHidden:"), 1);
        Some((metal_view, layer))
    }

    unsafe extern "C" fn video_view_locked_update(this: *mut c_void, _cmd: *mut c_void) {
        if this.is_null() {
            return;
        }
        let gl_ctx = msg_ptr0(this, sel(c"openGLContext"));
        locked_gl_ctx_update(gl_ctx, None);
    }

    unsafe extern "C" fn video_view_hit_test(
        _this: *mut c_void,
        _cmd: *mut c_void,
        _point: NSPoint,
    ) -> *mut c_void {
        // Transparent to hit-testing so 100% of clicks, right-clicks, drags, and trackpad
        // gestures pass cleanly to WKWebView rendered above this OpenGL video surface!
        std::ptr::null_mut()
    }

    unsafe extern "C" fn video_view_no(_this: *mut c_void, _cmd: *mut c_void) -> i8 {
        0
    }

    fn ensure_gl_video_view_class() -> *mut c_void {
        static VIDEO_CLS: OnceLock<usize> = OnceLock::new();
        *VIDEO_CLS.get_or_init(|| unsafe {
            let existing = cls(c"LuminaMpvGlVideoView");
            if !existing.is_null() {
                return existing as usize;
            }
            let super_cls = cls(c"NSOpenGLView");
            if super_cls.is_null() {
                return 0;
            }
            let pair = objc_allocateClassPair(super_cls, c"LuminaMpvGlVideoView".as_ptr(), 0);
            if pair.is_null() {
                return super_cls as usize;
            }
            let _ = class_addMethod(
                pair,
                sel(c"hitTest:"),
                video_view_hit_test as *const c_void,
                c"@@:{CGPoint=dd}".as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"acceptsFirstResponder"),
                video_view_no as *const c_void,
                BOOL_METHOD_ENCODING.as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"mouseDownCanMoveWindow"),
                video_view_no as *const c_void,
                BOOL_METHOD_ENCODING.as_ptr(),
            );
            // Serialize AppKit's main-thread NSOpenGLView reshape/update against background CGL renders
            let _ = class_addMethod(
                pair,
                sel(c"update"),
                video_view_locked_update as *const c_void,
                c"v@:".as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"reshape"),
                video_view_locked_update as *const c_void,
                c"v@:".as_ptr(),
            );
            objc_registerClassPair(pair);
            pair as usize
        }) as *mut c_void
    }

    /// Exception-free WKWebView transparency check using direct `respondsToSelector:` probing
    /// (never throws Objective-C `NSUndefinedKeyException` across FFI).
    unsafe fn ensure_wkwebview_transparent(view: *mut c_void, skip_view: *mut c_void) {
        if view.is_null() || view == skip_view {
            return;
        }
        let wk_cls = cls(c"WKWebView");
        if !wk_cls.is_null() && msg_bool_ptr(view, sel(c"isKindOfClass:"), wk_cls) {
            let priv_sel = sel(c"_setDrawsBackground:");
            let pub_sel = sel(c"setDrawsBackground:");
            if msg_bool_ptr(view, sel(c"respondsToSelector:"), priv_sel) {
                msg_void_i8(view, priv_sel, 0);
            } else if msg_bool_ptr(view, sel(c"respondsToSelector:"), pub_sel) {
                msg_void_i8(view, pub_sel, 0);
            }
        }

        let subviews = msg_ptr0(view, sel(c"subviews"));
        if !subviews.is_null() {
            let count = msg_usize_0(subviews, sel(c"count"));
            for idx in 0..count {
                let child = msg_ptr_usize(subviews, sel(c"objectAtIndex:"), idx);
                ensure_wkwebview_transparent(child, skip_view);
            }
        }
    }

    unsafe fn create_best_opengl_pixel_format() -> *mut c_void {
        let pf_cls = cls(c"NSOpenGLPixelFormat");
        if pf_cls.is_null() {
            return std::ptr::null_mut();
        }

        // 1. Hardware 64-bit Float RGBA Core Profile 3.2 (enables 16-bit/channel Apple EDR XDR!)
        let edr_float_attrs: [u32; 8] = [99, 0x3200, 5, 8, 64, 58, 73, 0];
        // 2. Hardware 24-bit Color Core Profile 3.2
        let hw_sdr_attrs: [u32; 7] = [99, 0x3200, 5, 8, 24, 73, 0];
        // 3. Software/VM Core Profile 3.2 fallback (headless CI runners)
        let sw_attrs: [u32; 4] = [99, 0x3200, 5, 0];

        for attrs in [
            edr_float_attrs.as_slice(),
            hw_sdr_attrs.as_slice(),
            sw_attrs.as_slice(),
        ] {
            let alloc_pf = msg_ptr0(pf_cls, sel(c"alloc"));
            if !alloc_pf.is_null() {
                let pf = msg_ptr_u32ptr(alloc_pf, sel(c"initWithAttributes:"), attrs.as_ptr());
                if !pf.is_null() {
                    return pf;
                }
            }
        }
        std::ptr::null_mut()
    }

    unsafe fn compute_backing_pixel_dims(
        ns_window: *mut c_void,
        gl_view: *mut c_void,
    ) -> (i32, i32) {
        let bounds = msg_get_bounds(gl_view);
        let conv_sel = sel(c"convertRectToBacking:");
        if msg_bool_ptr(gl_view, sel(c"respondsToSelector:"), conv_sel) {
            let backing = msg_convert_rect_to_backing(gl_view, bounds);
            let pw = (backing.size.width.round() as i32).max(64);
            let ph = (backing.size.height.round() as i32).max(64);
            return (pw, ph);
        }
        let scale_sel = sel(c"backingScaleFactor");
        let scale = if !ns_window.is_null()
            && msg_bool_ptr(ns_window, sel(c"respondsToSelector:"), scale_sel)
        {
            msg_f64_0(ns_window, scale_sel).max(1.0)
        } else {
            2.0
        };
        let pw = ((bounds.size.width * scale).round() as i32).max(64);
        let ph = ((bounds.size.height * scale).round() as i32).max(64);
        (pw, ph)
    }

    unsafe fn create_macos_gl_video_subview(
        ns_window: *mut c_void,
    ) -> Result<(*mut c_void, *mut c_void, *mut c_void, i32, i32), String> {
        let _pool = AutoreleasePool::new();
        if ns_window.is_null() {
            return Err("NSWindow pointer is null".to_string());
        }
        let content_view = msg_ptr0(ns_window, sel(c"contentView"));
        if content_view.is_null() {
            return Err("NSWindow.contentView is null".to_string());
        }

        msg_void_i8(ns_window, sel(c"setOpaque:"), 0);
        let ns_color_cls = cls(c"NSColor");
        if !ns_color_cls.is_null() {
            let clear = msg_ptr0(ns_color_cls, sel(c"clearColor"));
            if !clear.is_null() {
                msg_void_ptr(ns_window, sel(c"setBackgroundColor:"), clear);
            }
        }

        let view_cls = ensure_gl_video_view_class();
        if view_cls.is_null() {
            return Err("Failed to register LuminaMpvGlVideoView class".to_string());
        }

        let pf = create_best_opengl_pixel_format();
        if pf.is_null() {
            return Err("Failed to create NSOpenGLPixelFormat".to_string());
        }

        let bounds = msg_get_bounds(content_view);
        let allocated = msg_ptr0(view_cls, sel(c"alloc"));
        if allocated.is_null() {
            msg_void0(pf, sel(c"release"));
            return Err("Failed to alloc LuminaMpvGlVideoView".to_string());
        }
        let gl_view = msg_init_gl_view(allocated, bounds, pf);
        msg_void0(pf, sel(c"release"));
        if gl_view.is_null() {
            return Err("Failed to init LuminaMpvGlVideoView".to_string());
        }

        let retina_sel = sel(c"setWantsBestResolutionOpenGLSurface:");
        if msg_bool_ptr(gl_view, sel(c"respondsToSelector:"), retina_sel) {
            msg_void_i8(gl_view, retina_sel, 1);
        }

        let edr_sel = sel(c"setWantsExtendedDynamicRangeOpenGLSurface:");
        if msg_bool_ptr(gl_view, sel(c"respondsToSelector:"), edr_sel) {
            msg_void_i8(gl_view, edr_sel, 1);
        }

        msg_void_usize(
            gl_view,
            sel(c"setAutoresizingMask:"),
            NS_VIEW_WIDTH_HEIGHT_SIZABLE,
        );

        // Insert underneath WKWebView & release our +1 alloc reference so contentView owns it cleanly
        msg_add_subview_ordered(content_view, gl_view, NS_WINDOW_BELOW, std::ptr::null_mut());
        msg_void0(gl_view, sel(c"release"));

        let gl_ctx = msg_ptr0(gl_view, sel(c"openGLContext"));
        if gl_ctx.is_null() {
            return Err("LuminaMpvGlVideoView.openGLContext is null".to_string());
        }
        let cgl_ctx = msg_ptr0(gl_ctx, sel(c"CGLContextObj"));
        if cgl_ctx.is_null() {
            return Err("CGLContextObj is null".to_string());
        }
        let swap_one: i32 = 1;
        msg_set_gl_ctx_param(gl_ctx, &swap_one, NS_OPENGL_CTX_SWAP_INTERVAL);
        locked_gl_ctx_update(gl_ctx, Some(gl_view));
        sync_gl_view_corner_mask(gl_view, false);

        let (pw, ph) = compute_backing_pixel_dims(ns_window, gl_view);
        msg_void_i8(gl_view, sel(c"setHidden:"), 1);
        ensure_wkwebview_transparent(content_view, gl_view);

        Ok((gl_view, gl_ctx, cgl_ctx, pw, ph))
    }

    unsafe fn query_nsscreen_edr_on_main_thread(ns_window: *mut c_void) -> MonitorHdrInfo {
        let _pool = AutoreleasePool::new();
        let mut screen = if !ns_window.is_null() {
            msg_ptr0(ns_window, sel(c"screen"))
        } else {
            std::ptr::null_mut()
        };
        if screen.is_null() {
            let screen_cls = cls(c"NSScreen");
            if !screen_cls.is_null() {
                screen = msg_ptr0(screen_cls, sel(c"mainScreen"));
            }
        }
        if screen.is_null() {
            return MonitorHdrInfo::default();
        }

        let mut monitor_name = "Mac Display".to_string();
        let loc_sel = sel(c"localizedName");
        if msg_bool_ptr(screen, sel(c"respondsToSelector:"), loc_sel) {
            let ns_name = msg_ptr0(screen, loc_sel);
            if !ns_name.is_null() {
                let utf8_ptr = msg_ptr0(ns_name, sel(c"UTF8String")) as *const c_char;
                if !utf8_ptr.is_null() {
                    let s = CStr::from_ptr(utf8_ptr).to_string_lossy().into_owned();
                    if !s.trim().is_empty() {
                        monitor_name = s;
                    }
                }
            }
        }

        let pot_sel = sel(c"maximumPotentialExtendedDynamicRangeColorComponentValue");
        let cur_sel = sel(c"maximumExtendedDynamicRangeColorComponentValue");

        let potential_edr = if msg_bool_ptr(screen, sel(c"respondsToSelector:"), pot_sel) {
            msg_f64_0(screen, pot_sel)
        } else {
            1.0
        };
        let current_edr = if msg_bool_ptr(screen, sel(c"respondsToSelector:"), cur_sel) {
            msg_f64_0(screen, cur_sel)
        } else {
            1.0
        };

        let peak_headroom = potential_edr.max(current_edr);
        let hdr_active = peak_headroom > 1.05;
        let max_nits = if hdr_active {
            (peak_headroom * 100.0).clamp(400.0, 4000.0) as f32
        } else {
            250.0
        };
        let full_frame_nits = if hdr_active {
            (max_nits * 0.625).clamp(350.0, 1000.0)
        } else {
            250.0
        };

        MonitorHdrInfo {
            hdr_active,
            max_luminance_nits: max_nits,
            min_luminance_nits: if hdr_active { 0.005 } else { 0.1 },
            max_full_frame_nits: full_frame_nits,
            monitor_name,
            color_space_label: if hdr_active {
                format!("Apple EDR / XDR P3-PQ ({:.0} nits)", max_nits)
            } else {
                "SDR (Display P3 / sRGB)".to_string()
            },
        }
    }

    unsafe fn set_nswindow_traffic_lights_hidden(ns_window: *mut c_void, hidden: bool) {
        if ns_window.is_null() {
            return;
        }
        let _pool = AutoreleasePool::new();
        for btn_idx in 0..=2usize {
            let btn = msg_ptr_usize(ns_window, sel(c"standardWindowButton:"), btn_idx);
            if !btn.is_null() {
                msg_void_i8(btn, sel(c"setHidden:"), if hidden { 1 } else { 0 });
            }
        }
    }

    struct MacGlSharedState {
        ns_window_raw: AtomicIsize,
        video_nsview_raw: AtomicIsize,
        metal_nsview_raw: AtomicIsize,
        metal_layer_raw: AtomicIsize,
        use_metal_surface: AtomicBool,
        gl_ctx_raw: AtomicIsize,
        cgl_ctx_raw: AtomicIsize,
        backing_w: AtomicI32,
        backing_h: AtomicI32,
        backing_resized_flag: AtomicBool,
        video_visible: AtomicBool,
        controls_visible: AtomicBool,
        is_fullscreen: AtomicBool,
        saved_collection_behavior: Mutex<Option<usize>>,
    }

    pub struct WindowCompositor {
        app: AppHandle,
        shared: Arc<MacGlSharedState>,
        pub display_changed_flag: AtomicBool,
        pub win32_fs_changed_flag: AtomicBool,
        fs_transition_until: Mutex<Option<Instant>>,
        cached_hdr: Mutex<MonitorHdrInfo>,
        sleep_assertion_id: Mutex<Option<u32>>,
    }

    impl WindowCompositor {
        pub fn new(app: AppHandle, main_win: &WebviewWindow) -> Result<Arc<Self>, String> {
            let ns_win_ptr = main_win
                .ns_window()
                .map_err(|e| format!("Failed to acquire NSWindow handle: {e}"))?;
            let (gl_view_ptr, gl_ctx_ptr, cgl_ctx_ptr, pw, ph) =
                unsafe { create_macos_gl_video_subview(ns_win_ptr)? };
            let (metal_view_ptr, metal_layer_ptr) = unsafe {
                create_macos_metal_video_subview(ns_win_ptr)
                    .unwrap_or((std::ptr::null_mut(), std::ptr::null_mut()))
            };
            let initial_hdr = unsafe { query_nsscreen_edr_on_main_thread(ns_win_ptr) };
            let initial_fs = main_win.is_fullscreen().unwrap_or(false);

            let shared = Arc::new(MacGlSharedState {
                ns_window_raw: AtomicIsize::new(ns_win_ptr as isize),
                video_nsview_raw: AtomicIsize::new(gl_view_ptr as isize),
                metal_nsview_raw: AtomicIsize::new(metal_view_ptr as isize),
                metal_layer_raw: AtomicIsize::new(metal_layer_ptr as isize),
                use_metal_surface: AtomicBool::new(false),
                gl_ctx_raw: AtomicIsize::new(gl_ctx_ptr as isize),
                cgl_ctx_raw: AtomicIsize::new(cgl_ctx_ptr as isize),
                backing_w: AtomicI32::new(pw),
                backing_h: AtomicI32::new(ph),
                backing_resized_flag: AtomicBool::new(false),
                video_visible: AtomicBool::new(false),
                controls_visible: AtomicBool::new(true),
                is_fullscreen: AtomicBool::new(initial_fs),
                saved_collection_behavior: Mutex::new(None),
            });

            Ok(Arc::new(Self {
                app,
                shared,
                display_changed_flag: AtomicBool::new(false),
                win32_fs_changed_flag: AtomicBool::new(false),
                fs_transition_until: Mutex::new(None),
                cached_hdr: Mutex::new(initial_hdr),
                sleep_assertion_id: Mutex::new(None),
            }))
        }

        pub fn main_window_handle_isize(&self) -> isize {
            self.shared.ns_window_raw.load(Ordering::SeqCst)
        }

        pub fn video_hwnd_i64(&self) -> i64 {
            0
        }

        pub fn macos_cgl_context_ptr(&self) -> *mut c_void {
            self.shared.cgl_ctx_raw.load(Ordering::SeqCst) as *mut c_void
        }

        pub fn macos_metal_layer_ptr(&self) -> *mut c_void {
            self.shared.metal_layer_raw.load(Ordering::SeqCst) as *mut c_void
        }

        pub fn activate_macos_metal_surface(&self, active: bool) {
            self.shared.use_metal_surface.store(active, Ordering::SeqCst);
            let shared = self.shared.clone();
            let apply = move || unsafe {
                let _pool = AutoreleasePool::new();
                let ns_win = shared.ns_window_raw.load(Ordering::SeqCst) as *mut c_void;
                let gl_view = shared.video_nsview_raw.load(Ordering::SeqCst) as *mut c_void;
                let metal_view = shared.metal_nsview_raw.load(Ordering::SeqCst) as *mut c_void;
                let metal_layer = shared.metal_layer_raw.load(Ordering::SeqCst) as *mut c_void;
                let vis = shared.video_visible.load(Ordering::SeqCst);
                let live_fs = shared.is_fullscreen.load(Ordering::SeqCst);
                if !metal_view.is_null() && !metal_layer.is_null() {
                    sync_metal_layer_metrics(ns_win, metal_view, metal_layer, live_fs);
                    msg_void_i8(metal_view, sel(c"setHidden:"), if active && vis { 0 } else { 1 });
                }
                if !gl_view.is_null() {
                    msg_void_i8(gl_view, sel(c"setHidden:"), if !active && vis { 0 } else { 1 });
                }
            };
            if unsafe { pthread_main_np() != 0 } {
                apply();
            } else {
                let _ = self.app.run_on_main_thread(apply);
            }
        }

        pub fn set_macos_pip_space_behavior(&self, enabled: bool) {
            let shared = self.shared.clone();
            let apply = move || unsafe {
                let _pool = AutoreleasePool::new();
                let ns_win = shared.ns_window_raw.load(Ordering::SeqCst) as *mut c_void;
                if ns_win.is_null() {
                    return;
                }
                let get_sel = sel(c"collectionBehavior");
                let set_sel = sel(c"setCollectionBehavior:");
                if !msg_bool_ptr(ns_win, sel(c"respondsToSelector:"), set_sel) {
                    return;
                }
                let mut saved = shared.saved_collection_behavior.lock();
                if enabled {
                    let curr = msg_usize_0(ns_win, get_sel);
                    if saved.is_none() {
                        *saved = Some(curr);
                    }
                    let pip_flags = curr
                        | NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
                        | NS_WINDOW_COLLECTION_FULLSCREEN_AUXILIARY;
                    msg_void_usize(ns_win, set_sel, pip_flags);
                } else if let Some(prev) = saved.take() {
                    msg_void_usize(ns_win, set_sel, prev);
                }
            };
            if unsafe { pthread_main_np() != 0 } {
                apply();
            } else {
                let _ = self.app.run_on_main_thread(apply);
            }
        }

        pub fn is_video_visible(&self) -> bool {
            self.shared.video_visible.load(Ordering::SeqCst)
        }

        pub fn backing_pixel_size(&self) -> (i32, i32) {
            (
                self.shared.backing_w.load(Ordering::Relaxed).max(64),
                self.shared.backing_h.load(Ordering::Relaxed).max(64),
            )
        }

        pub fn take_backing_resized_flag(&self) -> bool {
            self.shared.backing_resized_flag.swap(false, Ordering::SeqCst)
        }

        pub fn set_playback_prevent_sleep(&self, prevent: bool) {
            let effective = prevent && self.shared.video_visible.load(Ordering::SeqCst);
            self.update_display_sleep_assertion(effective);
        }

        fn update_display_sleep_assertion(&self, prevent_sleep: bool) {
            let mut guard = self.sleep_assertion_id.lock();
            if prevent_sleep {
                if guard.is_some() {
                    return;
                }
                unsafe {
                    let kind = CFStringCreateWithCString(
                        std::ptr::null(),
                        c"PreventUserIdleDisplaySleep".as_ptr(),
                        K_CF_STRING_ENCODING_UTF8,
                    );
                    let reason = CFStringCreateWithCString(
                        std::ptr::null(),
                        c"Lumina HDR Direct-Play Active".as_ptr(),
                        K_CF_STRING_ENCODING_UTF8,
                    );
                    if !kind.is_null() && !reason.is_null() {
                        let mut assertion_id: u32 = 0;
                        let kr = IOPMAssertionCreateWithName(
                            kind,
                            K_IOPM_ASSERTION_LEVEL_ON,
                            reason,
                            &mut assertion_id,
                        );
                        if kr == 0 && assertion_id != 0 {
                            *guard = Some(assertion_id);
                        }
                    }
                    if !kind.is_null() {
                        CFRelease(kind);
                    }
                    if !reason.is_null() {
                        CFRelease(reason);
                    }
                }
            } else if let Some(id) = guard.take() {
                unsafe {
                    let _ = IOPMAssertionRelease(id);
                }
            }
        }

        pub fn set_video_layer_visible(&self, visible: bool) {
            self.shared.video_visible.store(visible, Ordering::SeqCst);
            if !visible {
                self.shared.controls_visible.store(true, Ordering::SeqCst);
            }
            self.update_display_sleep_assertion(visible);

            if self.shared.ns_window_raw.load(Ordering::SeqCst) == 0
                || self.shared.video_nsview_raw.load(Ordering::SeqCst) == 0
            {
                return;
            }

            let shared = self.shared.clone();
            let apply = move || unsafe {
                let _pool = AutoreleasePool::new();
                let ns_win_raw = shared.ns_window_raw.load(Ordering::SeqCst);
                let ns_view_raw = shared.video_nsview_raw.load(Ordering::SeqCst);
                if ns_win_raw == 0 || ns_view_raw == 0 {
                    return;
                }
                // Read live atomic state on the main thread so sync+async calls never invert ordering
                let live_visible = shared.video_visible.load(Ordering::SeqCst);
                let live_fs = shared.is_fullscreen.load(Ordering::SeqCst);
                let live_ctrl = shared.controls_visible.load(Ordering::SeqCst);

                let ns_win = ns_win_raw as *mut c_void;
                let gl_view = ns_view_raw as *mut c_void;
                let metal_view = shared.metal_nsview_raw.load(Ordering::SeqCst) as *mut c_void;
                let metal_layer = shared.metal_layer_raw.load(Ordering::SeqCst) as *mut c_void;
                let use_metal = shared.use_metal_surface.load(Ordering::SeqCst)
                    && !metal_view.is_null()
                    && !metal_layer.is_null();
                let gl_ctx = shared.gl_ctx_raw.load(Ordering::SeqCst) as *mut c_void;
                let content_view = msg_ptr0(ns_win, sel(c"contentView"));
                if !content_view.is_null() {
                    let bounds = msg_get_bounds(content_view);
                    msg_set_frame(gl_view, bounds);
                    if !metal_view.is_null() {
                        msg_set_frame(metal_view, bounds);
                    }
                    ensure_wkwebview_transparent(content_view, if use_metal { metal_view } else { gl_view });
                }
                if use_metal {
                    sync_metal_layer_metrics(ns_win, metal_view, metal_layer, live_fs);
                    msg_void_i8(gl_view, sel(c"setHidden:"), 1);
                    msg_void_i8(metal_view, sel(c"setHidden:"), if live_visible { 0 } else { 1 });
                } else {
                    if !metal_view.is_null() {
                        msg_void_i8(metal_view, sel(c"setHidden:"), 1);
                    }
                    sync_gl_view_corner_mask(gl_view, live_fs);
                    msg_void_i8(gl_view, sel(c"setHidden:"), if live_visible { 0 } else { 1 });
                    if live_visible && !gl_ctx.is_null() {
                        locked_gl_ctx_update(gl_ctx, Some(gl_view));
                        let (pw, ph) = compute_backing_pixel_dims(ns_win, gl_view);
                        shared.backing_w.store(pw, Ordering::SeqCst);
                        shared.backing_h.store(ph, Ordering::SeqCst);
                        shared.backing_resized_flag.store(true, Ordering::SeqCst);
                    }
                }
                let hide_btns = live_visible && !live_fs && !live_ctrl;
                set_nswindow_traffic_lights_hidden(ns_win, hide_btns);
            };

            if unsafe { pthread_main_np() != 0 } {
                apply();
            } else {
                let _ = self.app.run_on_main_thread(apply);
            }
        }

        pub fn set_window_controls_visible(&self, visible: bool) {
            self.shared.controls_visible.store(visible, Ordering::SeqCst);
            if self.shared.ns_window_raw.load(Ordering::SeqCst) == 0 {
                return;
            }
            let shared = self.shared.clone();
            let apply = move || unsafe {
                let ns_win_raw = shared.ns_window_raw.load(Ordering::SeqCst);
                if ns_win_raw == 0 {
                    return;
                }
                let should_hide = shared.video_visible.load(Ordering::SeqCst)
                    && !shared.is_fullscreen.load(Ordering::SeqCst)
                    && !shared.controls_visible.load(Ordering::SeqCst);
                set_nswindow_traffic_lights_hidden(ns_win_raw as *mut c_void, should_hide);
            };
            if unsafe { pthread_main_np() != 0 } {
                apply();
            } else {
                let _ = self.app.run_on_main_thread(apply);
            }
        }

        pub fn force_sync(&self) {
            if self.shared.video_visible.load(Ordering::SeqCst) {
                self.set_video_layer_visible(true);
            }
        }

        pub fn notify_window_geometry_or_screen_changed(&self) {
            let ns_win_raw = self.shared.ns_window_raw.load(Ordering::SeqCst);
            let ns_view_raw = self.shared.video_nsview_raw.load(Ordering::SeqCst);
            let gl_ctx_raw = self.shared.gl_ctx_raw.load(Ordering::SeqCst);

            let in_cooldown = self
                .fs_transition_until
                .lock()
                .is_some_and(|until| Instant::now() < until);

            if !in_cooldown {
                if let Some(win) = self.app.get_webview_window("main") {
                    if let Ok(fs_now) = win.is_fullscreen() {
                        let prev = self.shared.is_fullscreen.swap(fs_now, Ordering::SeqCst);
                        if prev != fs_now {
                            if ns_win_raw != 0 && unsafe { pthread_main_np() != 0 } {
                                unsafe {
                                    if ns_view_raw != 0 {
                                        sync_gl_view_corner_mask(ns_view_raw as *mut c_void, fs_now);
                                    }
                                    if fs_now {
                                        set_nswindow_traffic_lights_hidden(
                                            ns_win_raw as *mut c_void,
                                            false,
                                        );
                                    }
                                }
                            }
                            self.win32_fs_changed_flag.store(true, Ordering::SeqCst);
                            let _ = self.app.emit("fullscreen-changed", fs_now);
                        }
                    }
                }
            }

            if ns_win_raw != 0 && ns_view_raw != 0 && unsafe { pthread_main_np() != 0 } {
                unsafe {
                    let _pool = AutoreleasePool::new();
                    let ns_win = ns_win_raw as *mut c_void;
                    let gl_view = ns_view_raw as *mut c_void;
                    let live_fs = self.shared.is_fullscreen.load(Ordering::SeqCst);
                    sync_gl_view_corner_mask(gl_view, live_fs);
                    let metal_view = self.shared.metal_nsview_raw.load(Ordering::SeqCst) as *mut c_void;
                    let metal_layer = self.shared.metal_layer_raw.load(Ordering::SeqCst) as *mut c_void;
                    if !metal_view.is_null() && !metal_layer.is_null() {
                        sync_metal_layer_metrics(ns_win, metal_view, metal_layer, live_fs);
                    }
                    if gl_ctx_raw != 0
                        && self.shared.video_visible.load(Ordering::SeqCst)
                        && !self.shared.use_metal_surface.load(Ordering::SeqCst)
                    {
                        locked_gl_ctx_update(gl_ctx_raw as *mut c_void, None);
                    }
                    let (pw, ph) = compute_backing_pixel_dims(ns_win, gl_view);
                    let old_w = self.shared.backing_w.swap(pw, Ordering::SeqCst);
                    let old_h = self.shared.backing_h.swap(ph, Ordering::SeqCst);
                    if old_w != pw || old_h != ph {
                        self.shared.backing_resized_flag.store(true, Ordering::SeqCst);
                    }
                }
            }

            if ns_win_raw != 0 && unsafe { pthread_main_np() != 0 } {
                let fresh = unsafe { query_nsscreen_edr_on_main_thread(ns_win_raw as *mut c_void) };
                let mut guard = self.cached_hdr.lock();
                let changed = guard.hdr_active != fresh.hdr_active
                    || (guard.max_luminance_nits - fresh.max_luminance_nits).abs() > 5.0
                    || guard.monitor_name != fresh.monitor_name;
                *guard = fresh;
                if changed {
                    self.display_changed_flag.store(true, Ordering::SeqCst);
                }
            }
        }

        pub fn probe_hdr_status(&self) -> MonitorHdrInfo {
            let ns_win_raw = self.shared.ns_window_raw.load(Ordering::SeqCst);
            if ns_win_raw != 0 && unsafe { pthread_main_np() != 0 } {
                let fresh = unsafe { query_nsscreen_edr_on_main_thread(ns_win_raw as *mut c_void) };
                *self.cached_hdr.lock() = fresh.clone();
                return fresh;
            }
            self.cached_hdr.lock().clone()
        }

        pub fn is_borderless_fullscreen(&self) -> bool {
            let in_cooldown = self
                .fs_transition_until
                .lock()
                .is_some_and(|until| Instant::now() < until);
            if !in_cooldown {
                if let Some(win) = self.app.get_webview_window("main") {
                    if let Ok(fs) = win.is_fullscreen() {
                        self.shared.is_fullscreen.store(fs, Ordering::SeqCst);
                        return fs;
                    }
                }
            }
            self.shared.is_fullscreen.load(Ordering::SeqCst)
        }

        pub fn set_borderless_fullscreen(&self, target_fs: bool) -> bool {
            if let Some(win) = self.app.get_webview_window("main") {
                *self.fs_transition_until.lock() =
                    Some(Instant::now() + Duration::from_millis(700));
                self.shared.is_fullscreen.store(target_fs, Ordering::SeqCst);
                self.shared.controls_visible.store(true, Ordering::SeqCst);
                let _ = win.set_fullscreen(target_fs);
                // Always unhide traffic lights and sync corner clipping during fullscreen transitions
                if self.shared.ns_window_raw.load(Ordering::SeqCst) != 0 {
                    let shared = self.shared.clone();
                    let restore_btns = move || unsafe {
                        let ns_win_raw = shared.ns_window_raw.load(Ordering::SeqCst);
                        let ns_view_raw = shared.video_nsview_raw.load(Ordering::SeqCst);
                        let metal_view =
                            shared.metal_nsview_raw.load(Ordering::SeqCst) as *mut c_void;
                        let metal_layer =
                            shared.metal_layer_raw.load(Ordering::SeqCst) as *mut c_void;
                        let live_fs = shared.is_fullscreen.load(Ordering::SeqCst);
                        if ns_view_raw != 0 {
                            sync_gl_view_corner_mask(ns_view_raw as *mut c_void, live_fs);
                        }
                        if !metal_view.is_null() && !metal_layer.is_null() {
                            sync_metal_layer_metrics(
                                ns_win_raw as *mut c_void,
                                metal_view,
                                metal_layer,
                                live_fs,
                            );
                        }
                        if ns_win_raw != 0 {
                            set_nswindow_traffic_lights_hidden(ns_win_raw as *mut c_void, false);
                        }
                    };
                    if unsafe { pthread_main_np() != 0 } {
                        restore_btns();
                    } else {
                        let _ = self.app.run_on_main_thread(restore_btns);
                    }
                }
                let _ = self.app.emit("fullscreen-changed", target_fs);
                return target_fs;
            }
            false
        }
    }

    impl Drop for WindowCompositor {
        fn drop(&mut self) {
            self.update_display_sleep_assertion(false);
        }
    }
}

// ============================================================================
// GENERIC FALLBACK (LINUX / OTHER)
// ============================================================================
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::*;
    use tauri::Manager;

    pub struct WindowCompositor {
        app: AppHandle,
        pub video_visible: AtomicBool,
        pub is_fullscreen: AtomicBool,
        pub display_changed_flag: AtomicBool,
        pub win32_fs_changed_flag: AtomicBool,
    }

    impl WindowCompositor {
        pub fn new(app: AppHandle, main_win: &WebviewWindow) -> Result<Arc<Self>, String> {
            let fs = main_win.is_fullscreen().unwrap_or(false);
            Ok(Arc::new(Self {
                app,
                video_visible: AtomicBool::new(false),
                is_fullscreen: AtomicBool::new(fs),
                display_changed_flag: AtomicBool::new(false),
                win32_fs_changed_flag: AtomicBool::new(false),
            }))
        }

        pub fn main_window_handle_isize(&self) -> isize {
            0
        }

        pub fn video_hwnd_i64(&self) -> i64 {
            0
        }

        pub fn macos_cgl_context_ptr(&self) -> *mut c_void {
            std::ptr::null_mut()
        }

        pub fn macos_metal_layer_ptr(&self) -> *mut c_void {
            std::ptr::null_mut()
        }

        pub fn activate_macos_metal_surface(&self, _active: bool) {}

        pub fn set_macos_pip_space_behavior(&self, _enabled: bool) {}

        pub fn backing_pixel_size(&self) -> (i32, i32) {
            (0, 0)
        }

        pub fn take_backing_resized_flag(&self) -> bool {
            false
        }

        pub fn set_playback_prevent_sleep(&self, _prevent: bool) {}

        pub fn set_video_layer_visible(&self, visible: bool) {
            self.video_visible.store(visible, Ordering::SeqCst);
        }

        pub fn set_window_controls_visible(&self, _visible: bool) {}

        pub fn notify_window_geometry_or_screen_changed(&self) {}

        pub fn force_sync(&self) {}

        pub fn probe_hdr_status(&self) -> MonitorHdrInfo {
            MonitorHdrInfo::default()
        }

        pub fn is_borderless_fullscreen(&self) -> bool {
            self.is_fullscreen.load(Ordering::SeqCst)
        }

        pub fn set_borderless_fullscreen(&self, target_fs: bool) -> bool {
            if let Some(win) = self.app.get_webview_window("main") {
                let _ = win.set_fullscreen(target_fs);
                self.is_fullscreen.store(target_fs, Ordering::SeqCst);
                return target_fs;
            }
            false
        }
    }
}

pub use imp::WindowCompositor;
