use libloading::Library;
use std::ffi::c_void;
use std::path::Path;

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

#[cfg(windows)]
pub fn pick_folder_dialog(owner_hwnd: isize, title: &str) -> Option<String> {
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
                // COINIT_APARTMENTTHREADED = 0x2
                let _ = co_init(std::ptr::null_mut(), 0x2);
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
