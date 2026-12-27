#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
#[cfg(windows)]
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetSystemMetrics,
    GetWindowRect, IsIconic, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL,
};

#[cfg(windows)]
pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Opens native Windows file picker dialog.
/// `filter_pairs`: slice of (Description, Pattern), e.g. `[("Excel Files (*.xlsx)", "*.xlsx")]`.
#[cfg(windows)]
pub fn pick_open_file(title: &str, filter_pairs: &[(&str, &str)]) -> Option<PathBuf> {
    let mut filter_w: Vec<u16> = Vec::new();
    for (desc, pat) in filter_pairs {
        filter_w.extend(OsStr::new(desc).encode_wide());
        filter_w.push(0);
        filter_w.extend(OsStr::new(pat).encode_wide());
        filter_w.push(0);
    }
    filter_w.push(0);

    let title_w = to_wide(title);
    let mut file_buf = vec![0u16; 4096];

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..len]);
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    None
}

#[cfg(windows)]
pub fn pick_save_file(title: &str, filter_pairs: &[(&str, &str)], default_name: &str) -> Option<PathBuf> {
    let mut filter_w: Vec<u16> = Vec::new();
    for (desc, pat) in filter_pairs {
        filter_w.extend(OsStr::new(desc).encode_wide());
        filter_w.push(0);
        filter_w.extend(OsStr::new(pat).encode_wide());
        filter_w.push(0);
    }
    filter_w.push(0);

    let title_w = to_wide(title);
    let mut file_buf = vec![0u16; 4096];
    let def_w: Vec<u16> = OsStr::new(default_name).encode_wide().collect();
    let copy_len = def_w.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&def_w[..copy_len]);

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..len]);
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    None
}

/// Opens a file or folder with the default Windows application (e.g. Excel or Explorer).
#[cfg(windows)]
pub fn open_with_default_app(path: &str) {
    if path.is_empty() {
        return;
    }
    let op = to_wide("open");
    let target = to_wide(path);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(windows)]
pub fn primary_screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

#[cfg(windows)]
pub fn get_window_class_name(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

#[cfg(windows)]
pub fn is_desktop_hwnd(hwnd: HWND) -> bool {
    let cls = get_window_class_name(hwnd);
    cls == "Progman" || cls == "WorkerW"
}

/// Finds the top-level Desktop shell host window (`Progman` or `WorkerW`)
/// that directly contains `SHELLDLL_DefView` (desktop icons).
/// Setting this HWND as our widget's Win32 Owner (`GWLP_HWNDPARENT`) binds
/// our widget atomically to the Desktop layer so `Win+D` (Show Desktop) NEVER hides it!
#[cfg(windows)]
pub fn find_desktop_shell_owner() -> HWND {
    unsafe {
        let progman = FindWindowW(to_wide("Progman").as_ptr(), std::ptr::null());
        let def_view_cls = to_wide("SHELLDLL_DefView");
        if !progman.is_null() {
            let dv = FindWindowExW(
                progman,
                std::ptr::null_mut(),
                def_view_cls.as_ptr(),
                std::ptr::null(),
            );
            if !dv.is_null() {
                return progman;
            }
        }

        let mut found: HWND = std::ptr::null_mut();
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
            let dv_cls = [
                'S' as u16, 'H' as u16, 'E' as u16, 'L' as u16, 'L' as u16, 'D' as u16,
                'L' as u16, 'L' as u16, '_' as u16, 'D' as u16, 'e' as u16, 'f' as u16,
                'V' as u16, 'i' as u16, 'e' as u16, 'w' as u16, 0,
            ];
            let dv = FindWindowExW(hwnd, std::ptr::null_mut(), dv_cls.as_ptr(), std::ptr::null());
            if !dv.is_null() {
                *(lparam as *mut HWND) = hwnd;
                return 0;
            }
            1
        }
        EnumWindows(Some(enum_cb), &mut found as *mut HWND as LPARAM);
        if !found.is_null() {
            found
        } else {
            progman
        }
    }
}

/// Returns true if the foreground window completely covers the given screen rect
/// (so we can pause GIF decoding and achieve ~0% CPU when user is in a maximized app/game).
#[cfg(windows)]
pub fn is_rect_occluded_by_foreground(widget_hwnd: HWND, rx: i32, ry: i32, rw: i32, rh: i32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() || fg == widget_hwnd {
            return false;
        }
        if IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 {
            return false;
        }
        if is_desktop_hwnd(fg) {
            return false;
        }
        let cls = get_window_class_name(fg);
        if cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd" {
            return false;
        }
        let mut fg_rect: RECT = std::mem::zeroed();
        if GetWindowRect(fg, &mut fg_rect) == 0 {
            return false;
        }
        let (sw, sh) = primary_screen_size();
        // Visible intersection of widget on screen
        let vx1 = rx.max(0);
        let vy1 = ry.max(0);
        let vx2 = (rx + rw).min(sw);
        let vy2 = (ry + rh).min(sh);
        if vx2 <= vx1 || vy2 <= vy1 {
            return true;
        }
        fg_rect.left <= vx1 && fg_rect.top <= vy1 && fg_rect.right >= vx2 && fg_rect.bottom >= vy2
    }
}
