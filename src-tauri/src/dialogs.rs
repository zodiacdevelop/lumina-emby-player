use libloading::Library;
use std::ffi::c_void;
use std::path::Path;

#[cfg(windows)]
#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
    data1: 0xDC1C_5A9C,
    data2: 0xE88A,
    data3: 0x4DDE,
    data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};

#[cfg(windows)]
const IID_IFILE_DIALOG: Guid = Guid {
    data1: 0x42F8_5136,
    data2: 0xDB7E,
    data3: 0x439C,
    data4: [0x85, 0xF1, 0xE4, 0x07, 0x5D, 0x13, 0x5F, 0xC8],
};

#[cfg(windows)]
#[repr(C)]
struct IShellItem {
    lp_vtbl: *const IShellItemVtbl,
}

#[cfg(windows)]
#[repr(C)]
struct IShellItemVtbl {
    query_interface: unsafe extern "system" fn(*mut IShellItem, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IShellItem) -> u32,
    release: unsafe extern "system" fn(*mut IShellItem) -> u32,
    bind_to_handler:
        unsafe extern "system" fn(*mut IShellItem, *mut c_void, *const Guid, *const Guid, *mut *mut c_void) -> i32,
    get_parent: unsafe extern "system" fn(*mut IShellItem, *mut *mut IShellItem) -> i32,
    get_display_name: unsafe extern "system" fn(*mut IShellItem, u32, *mut *mut u16) -> i32,
    get_attributes: unsafe extern "system" fn(*mut IShellItem, u32, *mut u32) -> i32,
    compare: unsafe extern "system" fn(*mut IShellItem, *mut IShellItem, u32, *mut i32) -> i32,
}

#[cfg(windows)]
#[repr(C)]
struct IFileDialog {
    lp_vtbl: *const IFileDialogVtbl,
}

#[cfg(windows)]
#[repr(C)]
struct IFileDialogVtbl {
    // IUnknown
    query_interface: unsafe extern "system" fn(*mut IFileDialog, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IFileDialog) -> u32,
    release: unsafe extern "system" fn(*mut IFileDialog) -> u32,
    // IModalWindow
    show: unsafe extern "system" fn(*mut IFileDialog, isize) -> i32,
    // IFileDialog
    set_file_types: unsafe extern "system" fn(*mut IFileDialog, u32, *const c_void) -> i32,
    set_file_type_index: unsafe extern "system" fn(*mut IFileDialog, u32) -> i32,
    get_file_type_index: unsafe extern "system" fn(*mut IFileDialog, *mut u32) -> i32,
    advise: unsafe extern "system" fn(*mut IFileDialog, *mut c_void, *mut u32) -> i32,
    unadvise: unsafe extern "system" fn(*mut IFileDialog, u32) -> i32,
    set_options: unsafe extern "system" fn(*mut IFileDialog, u32) -> i32,
    get_options: unsafe extern "system" fn(*mut IFileDialog, *mut u32) -> i32,
    set_default_folder: unsafe extern "system" fn(*mut IFileDialog, *mut IShellItem) -> i32,
    set_folder: unsafe extern "system" fn(*mut IFileDialog, *mut IShellItem) -> i32,
    get_folder: unsafe extern "system" fn(*mut IFileDialog, *mut *mut IShellItem) -> i32,
    get_current_selection: unsafe extern "system" fn(*mut IFileDialog, *mut *mut IShellItem) -> i32,
    set_file_name: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    get_file_name: unsafe extern "system" fn(*mut IFileDialog, *mut *mut u16) -> i32,
    set_title: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    set_ok_button_label: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    set_file_name_label: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    get_result: unsafe extern "system" fn(*mut IFileDialog, *mut *mut IShellItem) -> i32,
    add_place: unsafe extern "system" fn(*mut IFileDialog, *mut IShellItem, u32) -> i32,
    set_default_extension: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    close: unsafe extern "system" fn(*mut IFileDialog, i32) -> i32,
    set_client_guid: unsafe extern "system" fn(*mut IFileDialog, *const Guid) -> i32,
    clear_client_data: unsafe extern "system" fn(*mut IFileDialog) -> i32,
    set_filter: unsafe extern "system" fn(*mut IFileDialog, *mut c_void) -> i32,
}

#[cfg(windows)]
const CLSCTX_INPROC_SERVER: u32 = 0x1;
#[cfg(windows)]
const COINIT_APARTMENTTHREADED: u32 = 0x2;
#[cfg(windows)]
const FOS_NOCHANGEDIR: u32 = 0x0000_0008;
#[cfg(windows)]
const FOS_PICKFOLDERS: u32 = 0x0000_0020;
#[cfg(windows)]
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
#[cfg(windows)]
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
#[cfg(windows)]
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

#[cfg(windows)]
#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: isize,
    h_instance: isize,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

const OFN_PATHMUSTEXIST: u32 = 0x00000800;
const OFN_FILEMUSTEXIST: u32 = 0x00001000;
const OFN_NOCHANGEDIR: u32 = 0x00000008;
const OFN_EXPLORER: u32 = 0x00080000;

#[cfg(windows)]
#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: isize,
    pidl_root: *const c_void,
    psz_display_name: *mut u16,
    lpsz_title: *const u16,
    ul_flags: u32,
    lpfn: *const c_void,
    l_param: isize,
    i_image: i32,
}

const BIF_RETURNONLYFSDIRS: u32 = 0x00000001;
const BIF_NEWDIALOGSTYLE: u32 = 0x00000040;
const BIF_USENEWUI: u32 = BIF_NEWDIALOGSTYLE | 0x00000010;

pub fn is_supported_video_path(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mkv"
            | "mp4"
            | "m4v"
            | "mov"
            | "avi"
            | "ts"
            | "m2ts"
            | "mts"
            | "webm"
            | "flv"
            | "wmv"
            | "mpg"
            | "mpeg"
            | "rmvb"
            | "iso"
    )
}

#[cfg(windows)]
pub fn pick_open_file_dialog(
    owner_hwnd: isize,
    title: &str,
    filter_pairs: &[(&str, &str)],
) -> Option<String> {
    let mut filter_utf16: Vec<u16> = Vec::new();
    for (label, pattern) in filter_pairs {
        filter_utf16.extend(label.encode_utf16());
        filter_utf16.push(0);
        filter_utf16.extend(pattern.encode_utf16());
        filter_utf16.push(0);
    }
    filter_utf16.push(0);

    let mut title_utf16: Vec<u16> = title.encode_utf16().collect();
    title_utf16.push(0);

    let mut file_buf: Vec<u16> = vec![0u16; 4096];

    unsafe {
        let lib = Library::new("comdlg32.dll").ok()?;
        let get_open: libloading::Symbol<unsafe extern "system" fn(*mut OpenFileNameW) -> i32> =
            lib.get(b"GetOpenFileNameW\0").ok()?;

        let mut ofn = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: owner_hwnd,
            h_instance: 0,
            lpstr_filter: filter_utf16.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title_utf16.as_ptr(),
            flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = get_open(&mut ofn);
        if ok == 0 {
            return None;
        }
        let end = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let picked = String::from_utf16_lossy(&file_buf[..end])
            .trim()
            .to_string();
        if picked.is_empty() {
            None
        } else {
            Some(picked)
        }
    }
}

/// Modern Windows 10/11 Explorer folder picker via COM `IFileOpenDialog` (`FOS_PICKFOLDERS`),
/// with automatic fallback to `SHBrowseForFolderW` only if COM instantiation is unavailable.
#[cfg(windows)]
pub fn pick_folder_dialog(owner_hwnd: isize, title: &str) -> Option<String> {
    if let Ok(res) = pick_folder_via_ifile_dialog(owner_hwnd, title) {
        return res;
    }
    pick_folder_legacy_browse(owner_hwnd, title)
}

#[cfg(windows)]
fn pick_folder_via_ifile_dialog(owner_hwnd: isize, title: &str) -> Result<Option<String>, ()> {
    let mut title_utf16: Vec<u16> = title.encode_utf16().collect();
    title_utf16.push(0);

    unsafe {
        let ole32 = Library::new("ole32.dll").map_err(|_| ())?;
        let co_init: libloading::Symbol<unsafe extern "system" fn(*mut c_void, u32) -> i32> =
            ole32.get(b"CoInitializeEx\0").map_err(|_| ())?;
        let co_uninit: libloading::Symbol<unsafe extern "system" fn()> =
            ole32.get(b"CoUninitialize\0").map_err(|_| ())?;
        let co_create: libloading::Symbol<
            unsafe extern "system" fn(*const Guid, *mut c_void, u32, *const Guid, *mut *mut c_void) -> i32,
        > = ole32.get(b"CoCreateInstance\0").map_err(|_| ())?;
        let co_free: libloading::Symbol<unsafe extern "system" fn(*mut c_void)> =
            ole32.get(b"CoTaskMemFree\0").map_err(|_| ())?;

        let hr_init = co_init(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let should_uninit = hr_init == 0 || hr_init == 1; // S_OK or S_FALSE

        let mut dlg_ptr: *mut c_void = std::ptr::null_mut();
        let hr_create = co_create(
            &CLSID_FILE_OPEN_DIALOG,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_DIALOG,
            &mut dlg_ptr,
        );
        if hr_create < 0 || dlg_ptr.is_null() {
            if should_uninit {
                co_uninit();
            }
            return Err(());
        }

        let dlg = dlg_ptr as *mut IFileDialog;
        let vtbl = &*(*dlg).lp_vtbl;

        let mut opts: u32 = 0;
        let _ = (vtbl.get_options)(dlg, &mut opts);
        let _ = (vtbl.set_options)(
            dlg,
            opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR,
        );
        let _ = (vtbl.set_title)(dlg, title_utf16.as_ptr());

        let hr_show = (vtbl.show)(dlg, owner_hwnd);
        if hr_show < 0 {
            // User cancelled (ERROR_CANCELLED = 0x800704C7) or closed dialog
            let _ = (vtbl.release)(dlg);
            if should_uninit {
                co_uninit();
            }
            return Ok(None);
        }

        let mut item_ptr: *mut IShellItem = std::ptr::null_mut();
        let hr_res = (vtbl.get_result)(dlg, &mut item_ptr);
        let mut picked: Option<String> = None;

        if hr_res >= 0 && !item_ptr.is_null() {
            let item_vtbl = &*(*item_ptr).lp_vtbl;
            let mut psz_path: *mut u16 = std::ptr::null_mut();
            if (item_vtbl.get_display_name)(item_ptr, SIGDN_FILESYSPATH, &mut psz_path) >= 0
                && !psz_path.is_null()
            {
                let mut len = 0usize;
                while *psz_path.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(psz_path, len);
                let s = String::from_utf16_lossy(slice).trim().to_string();
                if !s.is_empty() {
                    picked = Some(s);
                }
                co_free(psz_path as *mut c_void);
            }
            let _ = (item_vtbl.release)(item_ptr);
        }

        let _ = (vtbl.release)(dlg);
        if should_uninit {
            co_uninit();
        }
        Ok(picked)
    }
}

#[cfg(windows)]
fn pick_folder_legacy_browse(owner_hwnd: isize, title: &str) -> Option<String> {
    let mut title_utf16: Vec<u16> = title.encode_utf16().collect();
    title_utf16.push(0);
    let mut disp_buf = vec![0u16; 520];
    let mut path_buf = vec![0u16; 2048];

    unsafe {
        let shell32 = Library::new("shell32.dll").ok()?;
        let ole32 = Library::new("ole32.dll").ok();

        if let Some(ole) = &ole32 {
            if let Ok(co_init) =
                ole.get::<unsafe extern "system" fn(*mut c_void, u32) -> i32>(b"CoInitializeEx\0")
            {
                let _ = co_init(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            }
        }

        let browse_fn: libloading::Symbol<
            unsafe extern "system" fn(*mut BrowseInfoW) -> *mut c_void,
        > = shell32.get(b"SHBrowseForFolderW\0").ok()?;
        let get_path_fn: libloading::Symbol<
            unsafe extern "system" fn(*const c_void, *mut u16) -> i32,
        > = shell32.get(b"SHGetPathFromIDListW\0").ok()?;

        let mut bi = BrowseInfoW {
            hwnd_owner: owner_hwnd,
            pidl_root: std::ptr::null(),
            psz_display_name: disp_buf.as_mut_ptr(),
            lpsz_title: title_utf16.as_ptr(),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_USENEWUI,
            lpfn: std::ptr::null(),
            l_param: 0,
            i_image: 0,
        };

        let pidl = browse_fn(&mut bi);
        if pidl.is_null() {
            return None;
        }

        let ok = get_path_fn(pidl, path_buf.as_mut_ptr());
        if let Some(ole) = &ole32 {
            if let Ok(co_free) =
                ole.get::<unsafe extern "system" fn(*mut c_void)>(b"CoTaskMemFree\0")
            {
                co_free(pidl);
            }
        }

        if ok == 0 {
            return None;
        }
        let end = path_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(path_buf.len());
        let picked = String::from_utf16_lossy(&path_buf[..end])
            .trim()
            .to_string();
        if picked.is_empty() {
            None
        } else {
            Some(picked)
        }
    }
}
