use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameMode {
    Image,
    CustomColor,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockEdge {
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    // --- Excel / Timetable settings ---
    pub excel_path: String,
    pub sheet_name: String,
    pub auto_reload_excel: bool,

    // Per-sheet custom column widths in pixels (at 1x logical scale; empty = auto from Excel)
    pub sheet_col_widths: HashMap<String, Vec<f32>>,
    // Active column widths (kept synced with sheet_col_widths[sheet_name])
    pub col_widths: Vec<f32>,
    pub row_height: f32,
    pub header_row_height: f32,
    pub empty_row_height: f32,
    pub font_family: String,
    pub font_size: f32,
    pub border_width: f32,
    pub cell_padding_x: f32,
    pub cell_padding_y: f32,
    pub render_scale: f32,

    // --- Frame / Border settings ---
    pub frame_mode: FrameMode,
    pub frame_image_path: String,
    pub frame_overlay_on_top: bool,
    pub frame_inset_left: f32,
    pub frame_inset_top: f32,
    pub frame_inset_right: f32,
    pub frame_inset_bottom: f32,
    pub custom_border_thickness: f32,
    pub custom_border_radius: f32,
    pub custom_border_color: [u8; 4],
    pub custom_border_color2: [u8; 4],
    pub custom_border_gradient: bool,

    // --- Character GIF settings ---
    pub show_character: bool,
    pub gif_closed_path: String,
    pub gif_open_path: String,
    pub gif_width: u32,
    pub gif_height: u32,
    pub gif_keep_aspect: bool,
    pub gif_x: i32,
    pub gif_y: i32,
    pub gif_speed: f32,
    pub gif_flip_h: bool,

    // --- Widget Display & Behavior ---
    pub timetable_display_width: u32,
    pub dock_edge: DockEdge,
    pub window_y: i32,
    pub slide_duration_ms: u32,
    pub always_on_top: bool,
    pub pause_when_occluded: bool,
    pub opacity: u8, // 50..=255
    pub start_with_windows: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let assets = default_assets_dir();
        let excel = assets.join("TKB.xlsx");
        let frame = assets.join("tkb_khung.jpg");
        let sleep = assets.join("sleep.gif");
        let smile = assets.join("smile.gif");

        Self {
            excel_path: path_to_string(&excel),
            sheet_name: "HK1".to_string(),
            auto_reload_excel: true,

            sheet_col_widths: HashMap::new(),
            col_widths: Vec::new(),
            row_height: 36.0,
            header_row_height: 40.0,
            empty_row_height: 24.0,
            font_family: "Calibri".to_string(),
            font_size: 22.0,
            border_width: 2.0,
            cell_padding_x: 8.0,
            cell_padding_y: 4.0,
            render_scale: 1.0,

            frame_mode: FrameMode::Image,
            frame_image_path: path_to_string(&frame),
            frame_overlay_on_top: false,
            frame_inset_left: 24.0,
            frame_inset_top: 24.0,
            frame_inset_right: 24.0,
            frame_inset_bottom: 24.0,
            custom_border_thickness: 16.0,
            custom_border_radius: 14.0,
            custom_border_color: [255, 226, 65, 255],
            custom_border_color2: [255, 179, 71, 255],
            custom_border_gradient: true,

            show_character: true,
            gif_closed_path: path_to_string(&sleep),
            gif_open_path: path_to_string(&smile),
            gif_width: 300,
            gif_height: 225,
            gif_keep_aspect: true,
            gif_x: 660,
            gif_y: 70,
            gif_speed: 1.0,
            gif_flip_h: false,

            timetable_display_width: 700,
            dock_edge: DockEdge::Left,
            window_y: 540,
            slide_duration_ms: 650,
            always_on_top: false,
            pause_when_occluded: true,
            opacity: 255,
            start_with_windows: false,
        }
    }
}

fn path_to_string(p: &Path) -> String {
    if p.exists() {
        p.to_string_lossy().to_string()
    } else {
        String::new()
    }
}

/// Directory storing user config (`%APPDATA%\CustomTimetable`).
pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("CustomTimetable");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    exe_dir()
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// Finds bundled assets directory (next to exe, workspace during dev, or AppData).
pub fn default_assets_dir() -> PathBuf {
    let candidates = [
        exe_dir().join("assets"),
        PathBuf::from("assets"),
        exe_dir()
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("assets"))
            .unwrap_or_default(),
        app_data_dir().join("assets"),
    ];
    for c in &candidates {
        if c.join("TKB.xlsx").exists() || c.join("app.ico").exists() {
            return c.clone();
        }
    }
    exe_dir().join("assets")
}

/// Copies bundled default assets to `%APPDATA%\CustomTimetable\assets` on first run
/// so user edits to `TKB.xlsx` always work even when installed under `Program Files`.
pub fn ensure_user_assets() -> PathBuf {
    let src_dir = default_assets_dir();
    let user_assets = app_data_dir().join("assets");
    let _ = fs::create_dir_all(&user_assets);
    if src_dir != user_assets && src_dir.exists() {
        for fname in ["TKB.xlsx", "tkb_khung.jpg", "sleep.gif", "smile.gif", "app.ico"] {
            let src = src_dir.join(fname);
            let dst = user_assets.join(fname);
            if src.exists() && !dst.exists() {
                let _ = fs::copy(&src, &dst);
            }
        }
    }
    user_assets
}

impl AppConfig {
    pub fn load() -> Self {
        let user_assets = ensure_user_assets();
        let cfg_path = config_file_path();
        if let Ok(text) = fs::read_to_string(&cfg_path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&text) {
                cfg.sanitize(&user_assets);
                return cfg;
            }
        }
        let mut cfg = AppConfig::default();
        cfg.apply_user_assets_if_empty(&user_assets);
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let cfg_path = config_file_path();
        if let Some(parent) = cfg_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&cfg_path, json).map_err(|e| e.to_string())
    }

    fn apply_user_assets_if_empty(&mut self, user_assets: &Path) {
        if self.excel_path.is_empty() || !Path::new(&self.excel_path).exists() {
            let p = user_assets.join("TKB.xlsx");
            if p.exists() {
                self.excel_path = p.to_string_lossy().to_string();
            }
        }
        if self.frame_image_path.is_empty() || !Path::new(&self.frame_image_path).exists() {
            let p = user_assets.join("tkb_khung.jpg");
            if p.exists() {
                self.frame_image_path = p.to_string_lossy().to_string();
            }
        }
        if self.gif_closed_path.is_empty() || !Path::new(&self.gif_closed_path).exists() {
            let p = user_assets.join("sleep.gif");
            if p.exists() {
                self.gif_closed_path = p.to_string_lossy().to_string();
            }
        }
        if self.gif_open_path.is_empty() || !Path::new(&self.gif_open_path).exists() {
            let p = user_assets.join("smile.gif");
            if p.exists() {
                self.gif_open_path = p.to_string_lossy().to_string();
            }
        }
    }

    pub fn sanitize(&mut self, user_assets: &Path) {
        self.apply_user_assets_if_empty(user_assets);
        self.timetable_display_width = self.timetable_display_width.clamp(250, 2400);
        self.gif_width = self.gif_width.clamp(32, 1200);
        self.gif_height = self.gif_height.clamp(32, 1200);
        self.gif_speed = self.gif_speed.clamp(0.1, 5.0);
        self.slide_duration_ms = self.slide_duration_ms.clamp(100, 3000);
        self.opacity = self.opacity.clamp(50, 255);
        self.row_height = self.row_height.clamp(16.0, 120.0);
        self.header_row_height = self.header_row_height.clamp(18.0, 120.0);
        self.empty_row_height = self.empty_row_height.clamp(4.0, 80.0);
        self.font_size = self.font_size.clamp(10.0, 48.0);
        self.border_width = self.border_width.clamp(0.5, 8.0);
        if let Some(saved) = self.sheet_col_widths.get(&self.sheet_name) {
            if !saved.is_empty() {
                self.col_widths = saved.clone();
            }
        }
    }

    pub fn sync_col_widths_to_sheet(&mut self) {
        if !self.sheet_name.is_empty() && !self.col_widths.is_empty() {
            self.sheet_col_widths
                .insert(self.sheet_name.clone(), self.col_widths.clone());
        }
    }

    pub fn load_col_widths_for_sheet(&mut self, sheet_name: &str) {
        self.sheet_name = sheet_name.to_string();
        if let Some(saved) = self.sheet_col_widths.get(sheet_name) {
            self.col_widths = saved.clone();
        } else {
            self.col_widths.clear();
        }
    }
}
