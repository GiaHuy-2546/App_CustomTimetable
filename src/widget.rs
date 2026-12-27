use crate::autostart;
use crate::config::{AppConfig, DockEdge};
use crate::gif_stream::MediaStreamer;
use crate::renderer::{self, RenderedTimetable};
use crate::win_util::{self, to_wide};
use crate::xlsx;

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowLongPtrW, IsWindowVisible,
    KillTimer, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TrackPopupMenu, TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GWLP_HWNDPARENT,
    HICON, HWND_NOTOPMOST, HWND_TOPMOST, IDC_HAND, IDI_APPLICATION, MF_CHECKED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, ULW_ALPHA,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_COMMAND, WM_DESTROY, WM_DISPLAYCHANGE, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WIDGET_CLASS_NAME: &str = "CustomTimetableWidgetClass";
pub const WIDGET_WINDOW_TITLE: &str = "CustomTimetableWidget";

pub const WM_APP_TRAY: u32 = WM_APP + 1;
pub const WM_APP_RELOAD_CONFIG: u32 = WM_APP + 2;
pub const WM_APP_DESKTOP_ACTIVE: u32 = WM_APP + 3;
pub const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 4;

const TIMER_GIF: usize = 1;
const TIMER_SLIDE: usize = 2;
const TIMER_WATCH: usize = 3;
const TIMER_DESKTOP_SYNC: usize = 4;

const CMD_TOGGLE: u32 = 1001;
const CMD_RELOAD_EXCEL: u32 = 1002;
const CMD_OPEN_EXCEL: u32 = 1003;
const CMD_SETTINGS: u32 = 1004;
const CMD_AUTOSTART: u32 = 1005;
const CMD_EXIT: u32 = 1006;
const CMD_SHEET_BASE: u32 = 2000;

struct DibBuffer {
    hdc: HDC,
    hbmp: HBITMAP,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl DibBuffer {
    fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            if mem_dc.is_null() {
                return None;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                return None;
            }
            SelectObject(mem_dc, hbmp as _);
            Some(Self {
                hdc: mem_dc,
                hbmp,
                bits: bits as *mut u8,
                width: w,
                height: h,
            })
        }
    }

    fn as_slice_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize) }
    }
}

impl Drop for DibBuffer {
    fn drop(&mut self) {
        unsafe {
            if !self.hbmp.is_null() {
                DeleteObject(self.hbmp as _);
            }
            if !self.hdc.is_null() {
                DeleteDC(self.hdc);
            }
        }
    }
}

struct WidgetState {
    hwnd: HWND,
    cfg: AppConfig,
    sheet_names: Vec<String>,
    excel_mtime: Option<SystemTime>,

    // Rendered timetable cached as premultiplied BGRA for zero-cost compositing
    bg_w: i32,
    bg_h: i32,
    bg_premul_bgra: Vec<u8>,

    // Active character streamer (ONLY the active state GIF is decoded -> half RAM!)
    streamer: Option<MediaStreamer>,
    is_open: bool,

    // Layout coordinates inside the window
    win_w: i32,
    win_h: i32,
    bg_off_x: i32,
    bg_off_y: i32,
    char_off_x: i32,
    char_off_y: i32,
    closed_screen_x: i32,
    open_screen_x: i32,
    current_screen_x: f32,
    screen_y: i32,

    // Slide animation
    animating: bool,
    anim_start_x: f32,
    anim_end_x: f32,
    anim_start_time: Instant,

    // Layered DIB buffer
    dib: Option<DibBuffer>,

    tray_icon: HICON,
}

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static STATE: RefCell<Option<WidgetState>> = const { RefCell::new(None) };
    static WIDGET_HWND_TLS: RefCell<HWND> = const { RefCell::new(std::ptr::null_mut()) };
}

/// Sends reload message to an already running widget instance (called by `--settings`).
pub fn notify_running_widget_reload() {
    let cls = to_wide(WIDGET_CLASS_NAME);
    unsafe {
        let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_APP_RELOAD_CONFIG, 0, 0);
        }
    }
}

/// Sends open-settings message to running widget (used if user clicks app shortcut while running).
pub fn notify_running_widget_open_settings() -> bool {
    let cls = to_wide(WIDGET_CLASS_NAME);
    unsafe {
        let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_APP_OPEN_SETTINGS, 0, 0);
            return true;
        }
    }
    false
}

/// Spawns `CustomTimetable.exe --settings` in a separate process so GPU/UI RAM
/// is 100% freed back to Windows as soon as the Settings window is closed.
pub fn launch_settings_process() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

pub fn run_widget() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls_name = to_wide(WIDGET_CLASS_NAME);
        let win_title = to_wide(WIDGET_WINDOW_TITLE);

        let icon = load_app_icon(hinst);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_HAND),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&wc);

        let cfg = AppConfig::load();
        let ex_style = WS_EX_LAYERED
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | if cfg.always_on_top { WS_EX_TOPMOST } else { 0 };

        let hwnd = CreateWindowExW(
            ex_style,
            cls_name.as_ptr(),
            win_title.as_ptr(),
            WS_POPUP,
            0,
            cfg.window_y,
            700,
            300,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let taskbar_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        TASKBAR_CREATED_MSG.store(taskbar_msg, Ordering::Relaxed);

        let mut st = WidgetState {
            hwnd,
            cfg,
            sheet_names: Vec::new(),
            excel_mtime: None,
            bg_w: 700,
            bg_h: 280,
            bg_premul_bgra: Vec::new(),
            streamer: None,
            is_open: false,
            win_w: 700,
            win_h: 280,
            bg_off_x: 0,
            bg_off_y: 0,
            char_off_x: 660,
            char_off_y: 70,
            closed_screen_x: -700,
            open_screen_x: 0,
            current_screen_x: -700.0,
            screen_y: 540,
            animating: false,
            anim_start_x: -700.0,
            anim_end_x: -700.0,
            anim_start_time: Instant::now(),
            dib: None,
            tray_icon: icon,
        };

        st.reload_all(false);
        add_tray_icon(hwnd, icon);

        WIDGET_HWND_TLS.with(|cell| *cell.borrow_mut() = hwnd);
        STATE.with(|cell| *cell.borrow_mut() = Some(st));

        // Show without stealing focus
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.apply_z_order_for_current_foreground();
                st.schedule_gif_timer(false);
            }
        });

        // Start lightweight Excel file watcher timer (2.5s)
        SetTimer(hwnd, TIMER_WATCH, 2500, None);

        // Register event-driven hooks (ZERO polling!):
        // - EVENT_SYSTEM_FOREGROUND: catches clicking desktop / Win+D
        // - EVENT_SYSTEM_MINIMIZESTART..END: catches Win+D / Win+M minimize-all
        let hook_fg = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let hook_min = SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZEEND,
            std::ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !hook_fg.is_null() {
            UnhookWinEvent(hook_fg);
        }
        if !hook_min.is_null() {
            UnhookWinEvent(hook_min);
        }
        remove_tray_icon(hwnd);
        STATE.with(|cell| *cell.borrow_mut() = None);
    }
}

unsafe fn load_app_icon(hinst: windows_sys::Win32::Foundation::HMODULE) -> HICON {
    // 1. Try embedded icon resource (ID 1 set by winresource)
    let icon = LoadIconW(hinst, 1usize as *const u16);
    if !icon.is_null() {
        return icon;
    }
    // 2. Fallback: load assets/app.ico from disk
    let ico_path = crate::config::default_assets_dir().join("app.ico");
    if ico_path.exists() {
        let w = to_wide(&ico_path.to_string_lossy());
        let h = windows_sys::Win32::UI::WindowsAndMessaging::LoadImageW(
            std::ptr::null_mut(),
            w.as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
            32,
            32,
            windows_sys::Win32::UI::WindowsAndMessaging::LR_LOADFROMFILE,
        );
        if !h.is_null() {
            return h as HICON;
        }
    }
    LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
}

unsafe fn add_tray_icon(hwnd: HWND, icon: HICON) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = icon;
    let tip = to_wide("CustomTimetable - Thời khóa biểu động");
    let copy_len = tip.len().min(nid.szTip.len());
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let should_sync = event == EVENT_SYSTEM_MINIMIZESTART
        || event == EVENT_SYSTEM_MINIMIZEEND
        || win_util::is_desktop_hwnd(hwnd);
    if should_sync {
        WIDGET_HWND_TLS.with(|cell| {
            let w = *cell.borrow();
            if !w.is_null() {
                PostMessageW(w, WM_APP_DESKTOP_ACTIVE, 0, 0);
            }
        });
    }
}

impl WidgetState {
    fn reload_all(&mut self, preserve_open_state: bool) {
        if !preserve_open_state {
            self.is_open = false;
        }
        self.animating = false;
        unsafe {
            KillTimer(self.hwnd, TIMER_SLIDE);
        }

        // 1. Render timetable from Excel (or placeholder if Excel missing)
        let rendered = self.render_current_timetable();
        self.bg_w = rendered.width as i32;
        self.bg_h = rendered.height as i32;
        self.bg_premul_bgra = rgba_to_premul_bgra(&rendered.rgba);

        // 2. Recompute layout geometry
        let (sw, _sh) = win_util::primary_screen_size();
        let (char_x, char_y, char_w, char_h) = if self.cfg.show_character {
            (
                self.cfg.gif_x,
                self.cfg.gif_y,
                self.cfg.gif_width as i32,
                self.cfg.gif_height as i32,
            )
        } else {
            (0, 0, 0, 0)
        };

        let min_x = if self.cfg.show_character {
            0.min(char_x)
        } else {
            0
        };
        let min_y = if self.cfg.show_character {
            0.min(char_y)
        } else {
            0
        };
        let max_x = if self.cfg.show_character {
            self.bg_w.max(char_x + char_w)
        } else {
            self.bg_w
        };
        let max_y = if self.cfg.show_character {
            self.bg_h.max(char_y + char_h)
        } else {
            self.bg_h
        };

        self.win_w = (max_x - min_x).max(1);
        self.win_h = (max_y - min_y).max(1);
        self.bg_off_x = -min_x;
        self.bg_off_y = -min_y;
        self.char_off_x = char_x - min_x;
        self.char_off_y = char_y - min_y;

        match self.cfg.dock_edge {
            DockEdge::Left => {
                self.open_screen_x = min_x;
                self.closed_screen_x = if self.cfg.show_character {
                    min_x - self.bg_w
                } else {
                    // Leave a 36px tab visible if user hid character
                    min_x - self.bg_w + 36
                };
            }
            DockEdge::Right => {
                self.open_screen_x = sw - self.bg_w + min_x;
                self.closed_screen_x = if self.cfg.show_character {
                    sw + min_x
                } else {
                    sw + min_x - 36
                };
            }
        }

        self.screen_y = self.cfg.window_y + min_y;
        self.current_screen_x = if self.is_open {
            self.open_screen_x as f32
        } else {
            self.closed_screen_x as f32
        };

        // 3. Reallocate DIB if dimensions changed
        let need_new_dib = self
            .dib
            .as_ref()
            .map(|d| d.width != self.win_w || d.height != self.win_h)
            .unwrap_or(true);
        if need_new_dib {
            self.dib = DibBuffer::new(self.win_w, self.win_h);
        }

        // 4. Open active character GIF/image streamer
        self.load_active_streamer();

        // 5. Composite & push to Layered Window
        self.composite_and_present(true);

        // 6. Apply always-on-top / desktop z-order
        self.apply_z_order_for_current_foreground();
        self.schedule_gif_timer(false);
    }

    fn render_current_timetable(&mut self) -> RenderedTimetable {
        let excel_path = Path::new(&self.cfg.excel_path);
        self.excel_mtime = std::fs::metadata(excel_path).ok().and_then(|m| m.modified().ok());

        if !self.cfg.excel_path.is_empty() && excel_path.exists() {
            match xlsx::load_sheet(excel_path, &self.cfg.sheet_name) {
                Ok((sheet, names)) => {
                    self.sheet_names = names;
                    if let Ok(r) = renderer::render_timetable(
                        &sheet,
                        &self.cfg,
                        Some(self.cfg.timetable_display_width),
                    ) {
                        return r;
                    }
                }
                Err(_) => {}
            }
        }
        // Fallback placeholder image if Excel file is missing
        let w = self.cfg.timetable_display_width.clamp(300, 1200);
        let h = (w as f32 * 0.4) as u32;
        let mut rgba = vec![245u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = 240;
            px[1] = 244;
            px[2] = 250;
            px[3] = 245;
        }
        RenderedTimetable { rgba, width: w, height: h }
    }

    fn load_active_streamer(&mut self) {
        if !self.cfg.show_character {
            self.streamer = None;
            return;
        }
        let path_str = if self.is_open {
            if !self.cfg.gif_open_path.is_empty() {
                &self.cfg.gif_open_path
            } else {
                &self.cfg.gif_closed_path
            }
        } else if !self.cfg.gif_closed_path.is_empty() {
            &self.cfg.gif_closed_path
        } else {
            &self.cfg.gif_open_path
        };

        if path_str.is_empty() {
            self.streamer = None;
            return;
        }
        let p = Path::new(path_str);
        if !p.exists() {
            self.streamer = None;
            return;
        }
        self.streamer = MediaStreamer::open(
            p,
            self.cfg.gif_width,
            self.cfg.gif_height,
            self.cfg.gif_flip_h,
        )
        .ok();
    }

    fn composite_and_present(&mut self, redraw_pixels: bool) {
        let Some(dib) = self.dib.as_mut() else {
            return;
        };

        if redraw_pixels {
            let dst = dib.as_slice_mut();
            dst.fill(0);

            // 1. Blit pre-multiplied BGRA timetable
            blit_premul_bgra(
                dst,
                self.win_w,
                self.win_h,
                &self.bg_premul_bgra,
                self.bg_w,
                self.bg_h,
                self.bg_off_x,
                self.bg_off_y,
            );

            // 2. Alpha-blend current character frame on top
            if let Some(ref st) = self.streamer {
                let (cw, ch) = st.target_dimensions();
                blend_straight_rgba_onto_premul_bgra(
                    dst,
                    self.win_w,
                    self.win_h,
                    &st.current_rgba,
                    cw as i32,
                    ch as i32,
                    self.char_off_x,
                    self.char_off_y,
                );
            }
        }

        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            let dst_pt = POINT {
                x: self.current_screen_x.round() as i32,
                y: self.screen_y,
            };
            let size = SIZE {
                cx: self.win_w,
                cy: self.win_h,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: self.cfg.opacity,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                &dst_pt,
                &size,
                dib.hdc,
                &src_pt,
                0 as COLORREF,
                &blend,
                ULW_ALPHA,
            );
            ReleaseDC(std::ptr::null_mut(), screen_dc);
        }
    }

    fn present_position_only(&self) {
        unsafe {
            let dst_pt = POINT {
                x: self.current_screen_x.round() as i32,
                y: self.screen_y,
            };
            UpdateLayeredWindow(
                self.hwnd,
                std::ptr::null_mut(),
                &dst_pt,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0 as COLORREF,
                std::ptr::null(),
                0,
            );
        }
    }

    fn toggle_slide(&mut self) {
        self.is_open = !self.is_open;
        self.load_active_streamer();
        self.composite_and_present(true);

        self.anim_start_x = self.current_screen_x;
        self.anim_end_x = if self.is_open {
            self.open_screen_x as f32
        } else {
            self.closed_screen_x as f32
        };
        self.anim_start_time = Instant::now();
        self.animating = true;

        unsafe {
            SetTimer(self.hwnd, TIMER_SLIDE, 16, None);
        }
        self.schedule_gif_timer(false);
    }

    fn tick_slide(&mut self) {
        if !self.animating {
            unsafe {
                KillTimer(self.hwnd, TIMER_SLIDE);
            }
            return;
        }
        let elapsed = self.anim_start_time.elapsed().as_secs_f32() * 1000.0;
        let dur = (self.cfg.slide_duration_ms as f32).max(50.0);
        let t = (elapsed / dur).clamp(0.0, 1.0);
        // Smooth cubic ease-out
        let eased = 1.0 - (1.0 - t).powi(3);
        self.current_screen_x = self.anim_start_x + (self.anim_end_x - self.anim_start_x) * eased;
        self.present_position_only();

        if t >= 1.0 {
            self.animating = false;
            self.current_screen_x = self.anim_end_x;
            self.present_position_only();
            unsafe {
                KillTimer(self.hwnd, TIMER_SLIDE);
            }
        }
    }

    fn tick_gif(&mut self) {
        let Some(ref mut streamer) = self.streamer else {
            unsafe {
                KillTimer(self.hwnd, TIMER_GIF);
            }
            return;
        };
        if !streamer.is_animated() {
            unsafe {
                KillTimer(self.hwnd, TIMER_GIF);
            }
            return;
        }

        // Occlusion optimization: 0% CPU when completely hidden behind a maximized app/game
        if self.cfg.pause_when_occluded && !self.cfg.always_on_top && !self.animating {
            let occluded = win_util::is_rect_occluded_by_foreground(
                self.hwnd,
                self.current_screen_x.round() as i32,
                self.screen_y,
                self.win_w,
                self.win_h,
            );
            if occluded {
                self.schedule_gif_timer(true);
                return;
            }
        }

        if streamer.next_frame() {
            self.composite_and_present(true);
        }
        self.schedule_gif_timer(false);
    }

    fn schedule_gif_timer(&self, occluded: bool) {
        unsafe {
            let Some(ref st) = self.streamer else {
                KillTimer(self.hwnd, TIMER_GIF);
                return;
            };
            if !st.is_animated() {
                KillTimer(self.hwnd, TIMER_GIF);
                return;
            }
            let delay = if occluded {
                350
            } else {
                let speed = self.cfg.gif_speed.clamp(0.1, 5.0);
                ((st.current_delay_ms as f32 / speed).round() as u32).clamp(20, 2000)
            };
            SetTimer(self.hwnd, TIMER_GIF, delay, None);
        }
    }

    fn check_excel_watch(&mut self) {
        if !self.cfg.auto_reload_excel || self.cfg.excel_path.is_empty() {
            return;
        }
        let p = Path::new(&self.cfg.excel_path);
        let new_mtime = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
        if new_mtime.is_some() && new_mtime != self.excel_mtime {
            self.reload_all(true);
        }
    }

    fn apply_z_order_for_current_foreground(&mut self) {
        unsafe {
            if self.cfg.always_on_top {
                // Detach desktop owner so window can float freely above all apps
                if GetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT) != 0 {
                    SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, 0);
                }
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else {
                // Attach to the Desktop shell host (Progman / WorkerW containing SHELLDLL_DefView)
                // as Win32 Owner: Windows atomically keeps our widget above Desktop icons,
                // below normal apps, AND never hides it on Win+D!
                let owner = win_util::find_desktop_shell_owner();
                let current_owner = GetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT);
                if !owner.is_null() && current_owner != owner as isize {
                    SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, owner as isize);
                }
                if IsWindowVisible(self.hwnd) == 0 {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                SetWindowPos(
                    self.hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    fn raise_above_desktop(&mut self) {
        if self.cfg.always_on_top {
            return;
        }
        unsafe {
            let owner = win_util::find_desktop_shell_owner();
            let current_owner = GetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT);
            if !owner.is_null() && current_owner != owner as isize {
                SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, owner as isize);
            }
            if IsWindowVisible(self.hwnd) == 0 {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    fn menu_snapshot(&self) -> (HWND, bool, Vec<String>, String) {
        (
            self.hwnd,
            self.is_open,
            self.sheet_names.clone(),
            self.cfg.sheet_name.clone(),
        )
    }
}

fn show_context_menu_detached(hwnd: HWND, is_open: bool, sheet_names: &[String], current_sheet: &str) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let toggle_txt = if is_open {
            "Thu gọn Thời khóa biểu"
        } else {
            "Mở Thời khóa biểu"
        };
        AppendMenuW(menu, MF_STRING, CMD_TOGGLE as usize, to_wide(toggle_txt).as_ptr());

        // Sheets submenu
        if !sheet_names.is_empty() {
            let sub = CreatePopupMenu();
            for (idx, name) in sheet_names.iter().enumerate() {
                let flags = MF_STRING
                    | if name == current_sheet {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                AppendMenuW(
                    sub,
                    flags,
                    (CMD_SHEET_BASE as usize) + idx,
                    to_wide(name).as_ptr(),
                );
            }
            AppendMenuW(
                menu,
                MF_POPUP,
                sub as usize,
                to_wide("Chọn trang (Sheet)").as_ptr(),
            );
        }

        AppendMenuW(
            menu,
            MF_STRING,
            CMD_RELOAD_EXCEL as usize,
            to_wide("Tải lại Excel").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_EXCEL as usize,
            to_wide("Mở file Excel").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_SETTINGS as usize,
            to_wide("Cài đặt & Tùy chỉnh...").as_ptr(),
        );

        let auto_flags = MF_STRING
            | if autostart::is_autostart_enabled() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        AppendMenuW(
            menu,
            auto_flags,
            CMD_AUTOSTART as usize,
            to_wide("Khởi động cùng Windows").as_ptr(),
        );

        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_EXIT as usize,
            to_wide("Thoát").as_ptr(),
        );

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Handle explorer.exe restart -> re-add tray icon (checked via AtomicU32, zero RefCell borrow!)
    let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    if tb_msg != 0 && msg == tb_msg {
        STATE.with(|cell| {
            if let Ok(guard) = cell.try_borrow() {
                if let Some(st) = guard.as_ref() {
                    add_tray_icon(hwnd, st.tray_icon);
                }
            }
        });
        return 0;
    }

    match msg {
        WM_LBUTTONUP => {
            STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.toggle_slide();
                    }
                }
            });
            0
        }
        WM_RBUTTONUP => {
            let snap = STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|st| st.menu_snapshot()))
            });
            if let Some((h, open, sheets, cur)) = snap {
                show_context_menu_detached(h, open, &sheets, &cur);
            }
            0
        }
        WM_APP_TRAY => {
            let evt = (lparam & 0xFFFF) as u32;
            match evt {
                WM_RBUTTONUP => {
                    let snap = STATE.with(|cell| {
                        cell.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|st| st.menu_snapshot()))
                    });
                    if let Some((h, open, sheets, cur)) = snap {
                        show_context_menu_detached(h, open, &sheets, &cur);
                    }
                }
                WM_LBUTTONDBLCLK => {
                    launch_settings_process();
                }
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            let cmd = (wparam & 0xFFFF) as u32;
            match cmd {
                CMD_TOGGLE => {
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.toggle_slide();
                        }
                    });
                }
                CMD_RELOAD_EXCEL => {
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.reload_all(true);
                        }
                    });
                }
                CMD_OPEN_EXCEL => {
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow().as_ref() {
                            win_util::open_with_default_app(&st.cfg.excel_path);
                        }
                    });
                }
                CMD_SETTINGS => {
                    launch_settings_process();
                }
                CMD_AUTOSTART => {
                    let next = !autostart::is_autostart_enabled();
                    let _ = autostart::set_autostart(next);
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.cfg.start_with_windows = next;
                            let _ = st.cfg.save();
                        }
                    });
                }
                CMD_EXIT => {
                    DestroyWindow(hwnd);
                }
                c if c >= CMD_SHEET_BASE => {
                    let idx = (c - CMD_SHEET_BASE) as usize;
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            if let Some(name) = st.sheet_names.get(idx).cloned() {
                                st.cfg.load_col_widths_for_sheet(&name);
                                let _ = st.cfg.save();
                                st.reload_all(true);
                            }
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_TIMER => {
            match wparam {
                TIMER_GIF => {
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.tick_gif();
                        }
                    });
                }
                TIMER_SLIDE => {
                    STATE.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.tick_slide();
                        }
                    });
                }
                TIMER_WATCH => {
                    STATE.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(st) = guard.as_mut() {
                                st.check_excel_watch();
                            }
                        }
                    });
                }
                TIMER_DESKTOP_SYNC => {
                    KillTimer(hwnd, TIMER_DESKTOP_SYNC);
                    STATE.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(st) = guard.as_mut() {
                                st.raise_above_desktop();
                            }
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_APP_RELOAD_CONFIG => {
            STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.cfg = AppConfig::load();
                        st.reload_all(true);
                    }
                }
            });
            0
        }
        WM_APP_DESKTOP_ACTIVE => {
            // Debounce Win+D / minimize-all bursts into a single 50ms check
            SetTimer(hwnd, TIMER_DESKTOP_SYNC, 50, None);
            0
        }
        WM_APP_OPEN_SETTINGS => {
            launch_settings_process();
            0
        }
        WM_DISPLAYCHANGE => {
            STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.reload_all(true);
                    }
                }
            });
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_GIF);
            KillTimer(hwnd, TIMER_SLIDE);
            KillTimer(hwnd, TIMER_WATCH);
            KillTimer(hwnd, TIMER_DESKTOP_SYNC);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn rgba_to_premul_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3] as u32;
        dst[0] = ((src[2] as u32 * a + 127) / 255) as u8; // B
        dst[1] = ((src[1] as u32 * a + 127) / 255) as u8; // G
        dst[2] = ((src[0] as u32 * a + 127) / 255) as u8; // R
        dst[3] = a as u8;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn blit_premul_bgra(
    dst: &mut [u8],
    dw: i32,
    dh: i32,
    src: &[u8],
    sw: i32,
    sh: i32,
    ox: i32,
    oy: i32,
) {
    let x0 = ox.max(0);
    let y0 = oy.max(0);
    let x1 = (ox + sw).min(dw);
    let y1 = (oy + sh).min(dh);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let copy_bytes = ((x1 - x0) * 4) as usize;
    for y in y0..y1 {
        let sy = (y - oy) as usize;
        let sx = (x0 - ox) as usize;
        let si = (sy * sw as usize + sx) * 4;
        let di = (y as usize * dw as usize + x0 as usize) * 4;
        dst[di..di + copy_bytes].copy_from_slice(&src[si..si + copy_bytes]);
    }
}

#[allow(clippy::too_many_arguments)]
fn blend_straight_rgba_onto_premul_bgra(
    dst: &mut [u8],
    dw: i32,
    dh: i32,
    src_rgba: &[u8],
    sw: i32,
    sh: i32,
    ox: i32,
    oy: i32,
) {
    let x0 = ox.max(0);
    let y0 = oy.max(0);
    let x1 = (ox + sw).min(dw);
    let y1 = (oy + sh).min(dh);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for y in y0..y1 {
        let sy = (y - oy) as usize;
        for x in x0..x1 {
            let sx = (x - ox) as usize;
            let si = (sy * sw as usize + sx) * 4;
            let sa = src_rgba[si + 3] as u32;
            if sa == 0 {
                continue;
            }
            let di = (y as usize * dw as usize + x as usize) * 4;
            let sr_p = (src_rgba[si] as u32 * sa + 127) / 255;
            let sg_p = (src_rgba[si + 1] as u32 * sa + 127) / 255;
            let sb_p = (src_rgba[si + 2] as u32 * sa + 127) / 255;

            if sa == 255 {
                dst[di] = sb_p as u8;
                dst[di + 1] = sg_p as u8;
                dst[di + 2] = sr_p as u8;
                dst[di + 3] = 255;
            } else {
                let inv = 255 - sa;
                dst[di] = (sb_p + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 1] = (sg_p + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 2] = (sr_p + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 3] = (sa + (dst[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }
}
