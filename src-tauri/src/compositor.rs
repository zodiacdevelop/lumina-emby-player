use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, GetStockObject, MonitorFromWindow, BLACK_BRUSH, HBRUSH, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed,
    RegisterClassExW, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    GWL_STYLE, HCURSOR, HICON, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_SHOWWINDOW, SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, WM_ACTIVATE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_MOVE, WM_SHOWWINDOW, WM_SIZE, WM_WINDOWPOSCHANGED, WNDCLASSEXW, WS_BORDER,
    WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
};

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
    is_fullscreen: bool,
    saved_rect: RECT,
    saved_style: isize,
    was_maximized: bool,
}

impl Default for SavedFullscreenState {
    fn default() -> Self {
        Self {
            is_fullscreen: false,
            saved_rect: RECT {
                left: 100,
                top: 100,
                right: 1480,
                bottom: 960,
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
    pub display_changed_flag: AtomicBool,
    fs_state: Mutex<SavedFullscreenState>,
}

impl WindowCompositor {
    pub fn new(main_hwnd_isize: isize) -> Result<Arc<Self>, String> {
        let video_hwnd = unsafe { create_video_host_hwnd(main_hwnd_isize)? };

        let comp = Arc::new(Self {
            main_hwnd_raw: AtomicIsize::new(main_hwnd_isize),
            video_hwnd_raw: AtomicIsize::new(video_hwnd.0 as isize),
            video_visible: AtomicBool::new(false),
            display_changed_flag: AtomicBool::new(false),
            fs_state: Mutex::new(SavedFullscreenState::default()),
        });

        // Register zero-latency Win32 subclass on main Tauri WebView2 window
        let ref_ptr = Arc::into_raw(comp.clone()) as usize;
        unsafe {
            let main_hwnd = HWND(main_hwnd_isize as *mut c_void);
            let ok = SetWindowSubclass(main_hwnd, Some(main_window_subclass_proc), 0x4C55_4D49, ref_ptr);
            if !ok.as_bool() {
                return Err("SetWindowSubclass failed on main Tauri window".to_string());
            }
        }

        Ok(comp)
    }

    pub fn video_hwnd_i64(&self) -> i64 {
        self.video_hwnd_raw.load(Ordering::SeqCst) as i64
    }

    pub fn set_video_layer_visible(&self, visible: bool) {
        self.video_visible.store(visible, Ordering::SeqCst);
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
        if main_raw == 0 || video_raw == 0 {
            return;
        }
        unsafe {
            let main_hwnd = HWND(main_raw as *mut c_void);
            let video_hwnd = HWND(video_raw as *mut c_void);
            if visible && !IsIconic(main_hwnd).as_bool() {
                let _ = ShowWindow(video_hwnd, SW_SHOWNOACTIVATE);
                sync_video_bounds(main_hwnd, video_hwnd);
            } else {
                let _ = ShowWindow(video_hwnd, SW_HIDE);
            }
        }
    }

    pub fn force_sync(&self) {
        if !self.video_visible.load(Ordering::SeqCst) {
            return;
        }
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
        if main_raw != 0 && video_raw != 0 {
            unsafe {
                sync_video_bounds(
                    HWND(main_raw as *mut c_void),
                    HWND(video_raw as *mut c_void),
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
        self.fs_state.lock().is_fullscreen
    }

    /// True Win32 borderless fullscreen covering 100% of the active monitor (`rcMonitor`).
    /// Explicitly strips `WS_CAPTION` & frame styles so Windows NEVER renders a native
    /// "Lumina" titlebar at the top of fullscreen playback.
    pub fn set_borderless_fullscreen(&self, target_fs: bool) -> bool {
        let main_raw = self.main_hwnd_raw.load(Ordering::SeqCst);
        let video_raw = self.video_hwnd_raw.load(Ordering::SeqCst);
        if main_raw == 0 {
            return false;
        }

        let mut st = self.fs_state.lock();
        if st.is_fullscreen == target_fs {
            return st.is_fullscreen;
        }

        unsafe {
            let main_hwnd = HWND(main_raw as *mut c_void);
            let video_hwnd = HWND(video_raw as *mut c_void);
            let chrome_bits =
                (WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME | WS_SYSMENU).0 as isize;

            if target_fs {
                st.was_maximized = IsZoomed(main_hwnd).as_bool();
                if st.was_maximized {
                    let _ = ShowWindow(main_hwnd, SW_RESTORE);
                }
                let _ = GetWindowRect(main_hwnd, &mut st.saved_rect);
                st.saved_style = GetWindowLongPtrW(main_hwnd, GWL_STYLE);

                let hmon = MonitorFromWindow(main_hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let fs_style = (st.saved_style & !chrome_bits)
                        | ((WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize);
                    SetWindowLongPtrW(main_hwnd, GWL_STYLE, fs_style);

                    let w = (mi.rcMonitor.right - mi.rcMonitor.left).max(640);
                    let h = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(360);
                    st.is_fullscreen = true;

                    let _ = SetWindowPos(
                        main_hwnd,
                        HWND::default(),
                        mi.rcMonitor.left,
                        mi.rcMonitor.top,
                        w,
                        h,
                        SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                    );
                    if self.video_visible.load(Ordering::SeqCst) && video_raw != 0 {
                        sync_video_bounds(main_hwnd, video_hwnd);
                    }
                }
            } else {
                st.is_fullscreen = false;
                let restored_style = if st.saved_style != 0 {
                    st.saved_style & !(WS_CAPTION.0 as isize)
                } else {
                    (WS_POPUP | WS_THICKFRAME | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0
                        as isize
                };
                SetWindowLongPtrW(main_hwnd, GWL_STYLE, restored_style);

                let w = (st.saved_rect.right - st.saved_rect.left).max(1024);
                let h = (st.saved_rect.bottom - st.saved_rect.top).max(640);
                let _ = SetWindowPos(
                    main_hwnd,
                    HWND::default(),
                    st.saved_rect.left,
                    st.saved_rect.top,
                    w,
                    h,
                    SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
                if st.was_maximized {
                    let _ = ShowWindow(main_hwnd, SW_MAXIMIZE);
                }
                if self.video_visible.load(Ordering::SeqCst) && video_raw != 0 {
                    sync_video_bounds(main_hwnd, video_hwnd);
                }
            }
        }

        st.is_fullscreen
    }
}

unsafe fn sync_video_bounds(main_hwnd: HWND, video_hwnd: HWND) {
    if IsIconic(main_hwnd).as_bool() {
        let _ = ShowWindow(video_hwnd, SW_HIDE);
        return;
    }
    let mut rect = RECT::default();
    if GetWindowRect(main_hwnd, &mut rect).is_ok() {
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        // Place video_hwnd strictly 1 Z-order slot directly behind main_hwnd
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
            WM_WINDOWPOSCHANGED | WM_MOVE | WM_SIZE | WM_ACTIVATE | WM_SHOWWINDOW => {
                if comp.video_visible.load(Ordering::Relaxed) {
                    let video_hwnd = HWND(comp.video_hwnd_raw.load(Ordering::Relaxed) as *mut c_void);
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(video_hwnd, SW_HIDE);
                    } else {
                        let _ = ShowWindow(video_hwnd, SW_SHOWNOACTIVATE);
                        sync_video_bounds(hwnd, video_hwnd);
                    }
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
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn create_video_host_hwnd(main_hwnd_isize: isize) -> Result<HWND, String> {
    let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let class_name: Vec<u16> = "LuminaMpvVideoHost\0".encode_utf16().collect();
    let title: Vec<u16> = "Lumina Video Surface\0".encode_utf16().collect();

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
