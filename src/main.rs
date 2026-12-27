#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod gif_stream;
mod renderer;
mod settings_ui;
mod widget;
mod win_util;
mod xlsx;

use std::env;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CreateMutexW;
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

fn main() {
    #[cfg(windows)]
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--settings") {
        // Ensure only one Settings window opens at a time
        let _guard = acquire_mutex("Local\\CustomTimetable_Settings_Mutex");
        if _guard.is_none() {
            return;
        }
        let _ = settings_ui::run_settings_gui();
        return;
    }

    // Optional CLI diagnostic: `--export-preview <out.png>`
    if let Some(pos) = args.iter().position(|a| a == "--export-preview") {
        if let Some(out) = args.get(pos + 1) {
            let cfg = config::AppConfig::load();
            if let Ok((sheet, _)) = xlsx::load_sheet(std::path::Path::new(&cfg.excel_path), &cfg.sheet_name) {
                if let Ok(r) = renderer::render_timetable(&sheet, &cfg, Some(cfg.timetable_display_width)) {
                    let _ = renderer::save_rendered_png(&r, std::path::Path::new(out));
                }
            }
            return;
        }
    }

    // Normal desktop widget mode: enforce single instance.
    // If user clicks Start Menu / Desktop shortcut while widget is already running,
    // open the Settings GUI directly!
    let _widget_guard = acquire_mutex("Local\\CustomTimetable_Widget_Mutex");
    if _widget_guard.is_none() {
        widget::notify_running_widget_open_settings();
        return;
    }

    widget::run_widget();
}

#[cfg(windows)]
struct MutexGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn acquire_mutex(name: &str) -> Option<MutexGuard> {
    let w = win_util::to_wide(name);
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, w.as_ptr());
        if h.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return None;
        }
        Some(MutexGuard(h))
    }
}
