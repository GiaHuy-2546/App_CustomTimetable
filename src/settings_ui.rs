use crate::autostart;
use crate::config::{self, AppConfig, DockEdge, FrameMode};
use crate::gif_stream::MediaStreamer;
use crate::renderer::{self, RenderedTimetable};
use crate::widget;
use crate::win_util;
use crate::xlsx::{self, SheetData};

use eframe::egui::{self, Color32, ColorImage, FontData, FontDefinitions, FontFamily, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Excel,
    Frame,
    Character,
    System,
}

pub fn run_settings_gui() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CustomTimetable - Cài đặt & Tùy chỉnh")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([920.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "CustomTimetable Settings",
        options,
        Box::new(|cc| {
            setup_vietnamese_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(SettingsApp::new()))
        }),
    )
}

fn setup_vietnamese_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("vietnamese_ui".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "vietnamese_ui".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("vietnamese_ui".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

struct SettingsApp {
    cfg: AppConfig,
    tab: Tab,
    sheet_names: Vec<String>,
    current_sheet: Option<SheetData>,
    status_msg: String,
    error_msg: Option<String>,

    // Cached timetable preview
    timetable_dirty: bool,
    rendered_tt: Option<RenderedTimetable>,
    tt_texture: Option<TextureHandle>,

    // Live character preview
    preview_open_state: bool,
    char_dirty: bool,
    char_streamer: Option<MediaStreamer>,
    char_texture: Option<TextureHandle>,
    last_gif_tick: Instant,
    gif_source_aspect: f32,
}

impl SettingsApp {
    fn new() -> Self {
        let mut cfg = AppConfig::load();
        cfg.start_with_windows = autostart::is_autostart_enabled();

        let mut app = Self {
            cfg,
            tab: Tab::Excel,
            sheet_names: Vec::new(),
            current_sheet: None,
            status_msg: "Sẵn sàng. Chỉnh sửa và nhấn 'Áp dụng lên Desktop' để cập nhật ngay.".to_string(),
            error_msg: None,
            timetable_dirty: true,
            rendered_tt: None,
            tt_texture: None,
            preview_open_state: false,
            char_dirty: true,
            char_streamer: None,
            char_texture: None,
            last_gif_tick: Instant::now(),
            gif_source_aspect: 4.0 / 3.0,
        };
        app.reload_excel();
        app
    }

    fn reload_excel(&mut self) {
        self.error_msg = None;
        if self.cfg.excel_path.is_empty() {
            self.sheet_names.clear();
            self.current_sheet = None;
            self.error_msg = Some("Chưa chọn file Excel (.xlsx).".to_string());
            return;
        }
        let path = Path::new(&self.cfg.excel_path);
        match xlsx::load_sheet(path, &self.cfg.sheet_name) {
            Ok((sheet, names)) => {
                self.sheet_names = names;
                self.cfg.sheet_name = sheet.name.clone();
                // Populate column widths if empty or mismatched
                if self.cfg.col_widths.len() != sheet.cols {
                    self.cfg.col_widths = sheet.default_col_widths.clone();
                }
                self.current_sheet = Some(sheet);
                self.timetable_dirty = true;
                self.status_msg = format!("Đã tải trang '{}' thành công.", self.cfg.sheet_name);
            }
            Err(e) => {
                self.error_msg = Some(e);
            }
        }
    }

    fn rebuild_timetable_texture(&mut self, ctx: &egui::Context) {
        self.timetable_dirty = false;
        let Some(ref sheet) = self.current_sheet else {
            return;
        };
        match renderer::render_timetable(sheet, &self.cfg, Some(self.cfg.timetable_display_width)) {
            Ok(rendered) => {
                let img = ColorImage::from_rgba_unmultiplied(
                    [rendered.width as usize, rendered.height as usize],
                    &rendered.rgba,
                );
                self.tt_texture = Some(ctx.load_texture("tt_preview", img, TextureOptions::LINEAR));
                self.rendered_tt = Some(rendered);
                self.error_msg = None;
            }
            Err(e) => {
                self.error_msg = Some(e);
            }
        }
    }

    fn rebuild_char_streamer(&mut self, ctx: &egui::Context) {
        self.char_dirty = false;
        if !self.cfg.show_character {
            self.char_streamer = None;
            self.char_texture = None;
            return;
        }
        let path_str = if self.preview_open_state {
            &self.cfg.gif_open_path
        } else {
            &self.cfg.gif_closed_path
        };
        if path_str.is_empty() || !Path::new(path_str).exists() {
            self.char_streamer = None;
            self.char_texture = None;
            return;
        }
        match MediaStreamer::open(
            Path::new(path_str),
            self.cfg.gif_width,
            self.cfg.gif_height,
            self.cfg.gif_flip_h,
        ) {
            Ok(st) => {
                let (sw, sh) = st.source_dimensions();
                if sh > 0 {
                    self.gif_source_aspect = sw as f32 / sh as f32;
                }
                let (tw, th) = st.target_dimensions();
                let img = ColorImage::from_rgba_unmultiplied(
                    [tw as usize, th as usize],
                    &st.current_rgba,
                );
                self.char_texture =
                    Some(ctx.load_texture("char_preview", img, TextureOptions::LINEAR));
                self.char_streamer = Some(st);
                self.last_gif_tick = Instant::now();
            }
            Err(_) => {
                self.char_streamer = None;
                self.char_texture = None;
            }
        }
    }

    fn tick_preview_gif(&mut self, ctx: &egui::Context) {
        let Some(ref mut st) = self.char_streamer else {
            return;
        };
        if !st.is_animated() {
            return;
        }
        let speed = self.cfg.gif_speed.clamp(0.1, 5.0);
        let delay = Duration::from_millis(
            ((st.current_delay_ms as f32 / speed).round() as u64).clamp(20, 2000),
        );
        let elapsed = self.last_gif_tick.elapsed();
        if elapsed >= delay {
            if st.next_frame() {
                let (tw, th) = st.target_dimensions();
                let img = ColorImage::from_rgba_unmultiplied(
                    [tw as usize, th as usize],
                    &st.current_rgba,
                );
                if let Some(ref mut tex) = self.char_texture {
                    tex.set(img, TextureOptions::LINEAR);
                } else {
                    self.char_texture =
                        Some(ctx.load_texture("char_preview", img, TextureOptions::LINEAR));
                }
            }
            self.last_gif_tick = Instant::now();
            ctx.request_repaint_after(delay);
        } else {
            ctx.request_repaint_after(delay - elapsed);
        }
    }

    fn apply_config(&mut self) -> bool {
        self.cfg.sync_col_widths_to_sheet();
        let _ = autostart::set_autostart(self.cfg.start_with_windows);
        match self.cfg.save() {
            Ok(()) => {
                widget::notify_running_widget_reload();
                self.status_msg = "Đã lưu & áp dụng ngay lên Widget Desktop!".to_string();
                true
            }
            Err(e) => {
                self.error_msg = Some(format!("Lỗi lưu cấu hình: {e}"));
                false
            }
        }
    }
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.timetable_dirty {
            self.rebuild_timetable_texture(ctx);
        }
        if self.char_dirty {
            self.rebuild_char_streamer(ctx);
        }
        self.tick_preview_gif(ctx);

        // Top bar: Tabs
        egui::TopBottomPanel::top("top_tabs").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("CustomTimetable");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Excel, "1. Excel & Cột");
                ui.selectable_value(&mut self.tab, Tab::Frame, "2. Khung viền");
                ui.selectable_value(&mut self.tab, Tab::Character, "3. Nhân vật & Vị trí");
                ui.selectable_value(&mut self.tab, Tab::System, "4. Hệ thống");
            });
            ui.add_space(4.0);
        });

        // Bottom bar: Status + Apply / Save buttons
        egui::TopBottomPanel::bottom("bottom_actions").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if let Some(ref err) = self.error_msg {
                    ui.colored_label(Color32::from_rgb(255, 110, 110), format!("Lỗi: {err}"));
                } else {
                    ui.colored_label(Color32::from_rgb(130, 225, 160), &self.status_msg);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new("  Lưu & Đóng  ")
                                .fill(Color32::from_rgb(56, 132, 224)),
                        )
                        .clicked()
                        && self.apply_config()
                    {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button("  Áp dụng lên Desktop  ").clicked() {
                        self.apply_config();
                    }
                });
            });
            ui.add_space(4.0);
        });

        // Left side panel: Controls for active tab
        egui::SidePanel::left("controls_panel")
            .default_width(400.0)
            .min_width(340.0)
            .max_width(500.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(6.0);
                    match self.tab {
                        Tab::Excel => self.ui_tab_excel(ui),
                        Tab::Frame => self.ui_tab_frame(ui),
                        Tab::Character => self.ui_tab_character(ui),
                        Tab::System => self.ui_tab_system(ui),
                    }
                    ui.add_space(12.0);
                });
            });

        // Right central panel: Live interactive preview!
        egui::CentralPanel::default().show(ctx, |ui| {
            self.ui_live_preview(ui);
        });
    }
}

impl SettingsApp {
    fn ui_tab_excel(&mut self, ui: &mut egui::Ui) {
        ui.strong("File Thời khóa biểu (Excel .xlsx)");
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.excel_path)
                    .desired_width(240.0)
                    .hint_text("Đường dẫn file .xlsx..."),
            );
            if ui.button("Chọn file...").clicked() {
                if let Some(p) = win_util::pick_open_file(
                    "Chọn file Excel Thời khóa biểu",
                    &[("Excel Workbook (*.xlsx)", "*.xlsx"), ("All Files", "*.*")],
                ) {
                    self.cfg.excel_path = p.to_string_lossy().to_string();
                    self.cfg.col_widths.clear();
                    self.reload_excel();
                }
            }
        });

        ui.horizontal(|ui| {
            if ui.button("Mở bằng Excel").clicked() {
                win_util::open_with_default_app(&self.cfg.excel_path);
            }
            if ui.button("Tải lại ngay").clicked() {
                self.reload_excel();
            }
            ui.checkbox(&mut self.cfg.auto_reload_excel, "Tự tải lại khi sửa file");
        });

        ui.add_space(8.0);
        ui.strong("Chọn trang (Sheet)");
        let prev_sheet = self.cfg.sheet_name.clone();
        egui::ComboBox::from_id_salt("sheet_combo")
            .selected_text(&self.cfg.sheet_name)
            .width(260.0)
            .show_ui(ui, |ui| {
                for name in &self.sheet_names {
                    ui.selectable_value(&mut self.cfg.sheet_name, name.clone(), name);
                }
            });
        if self.cfg.sheet_name != prev_sheet {
            let new_name = self.cfg.sheet_name.clone();
            self.cfg.sheet_name = prev_sheet;
            self.cfg.sync_col_widths_to_sheet();
            self.cfg.load_col_widths_for_sheet(&new_name);
            self.reload_excel();
        }

        ui.separator();
        ui.strong("Kích thước cột (kéo để chỉnh trực tiếp)");
        ui.add_space(4.0);

        if let Some(ref sheet) = self.current_sheet {
            if self.cfg.col_widths.len() != sheet.cols {
                self.cfg.col_widths = sheet.default_col_widths.clone();
            }

            ui.horizontal(|ui| {
                if ui.button("Đều các cột Thứ (C→H)").clicked() && self.cfg.col_widths.len() > 2 {
                    let avg: f32 = self.cfg.col_widths[2..].iter().sum::<f32>()
                        / (self.cfg.col_widths.len() - 2) as f32;
                    for w in &mut self.cfg.col_widths[2..] {
                        *w = avg.round();
                    }
                    self.timetable_dirty = true;
                }
                if ui.button("Khớp từ Excel").clicked() {
                    self.cfg.col_widths = sheet.default_col_widths.clone();
                    self.timetable_dirty = true;
                }
            });
            ui.add_space(4.0);

            for c in 0..sheet.cols {
                let col_letter = (b'A' + (c as u8).min(25)) as char;
                let header = sheet
                    .cells
                    .first()
                    .and_then(|r| r.get(c))
                    .map(|cell| cell.text.trim())
                    .unwrap_or("");
                let label = if header.is_empty() {
                    format!("Cột {col_letter}")
                } else {
                    format!("Cột {col_letter} ({header})")
                };
                if ui
                    .add(
                        egui::Slider::new(&mut self.cfg.col_widths[c], 40.0..=450.0)
                            .text(label)
                            .suffix(" px"),
                    )
                    .changed()
                {
                    self.timetable_dirty = true;
                }
            }
        }

        ui.separator();
        ui.strong("Chiều cao hàng, chữ & viền bảng");
        ui.add_space(4.0);

        let mut changed = false;
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.header_row_height, 20.0..=90.0).text("Cao dòng tiêu đề"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.row_height, 18.0..=80.0).text("Cao dòng tiết học"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.empty_row_height, 6.0..=60.0).text("Cao dòng nghỉ trưa"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.font_size, 11.0..=40.0).text("Cỡ chữ"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.border_width, 0.5..=6.0).text("Độ dày kẻ ô"))
            .changed();

        let prev_font = self.cfg.font_family.clone();
        egui::ComboBox::from_label("Font chữ (hỗ trợ Tiếng Việt)")
            .selected_text(&self.cfg.font_family)
            .show_ui(ui, |ui| {
                for f in ["Calibri", "Segoe UI", "Arial", "Tahoma"] {
                    ui.selectable_value(&mut self.cfg.font_family, f.to_string(), f);
                }
            });
        if self.cfg.font_family != prev_font {
            changed = true;
        }

        if changed {
            self.timetable_dirty = true;
        }
    }

    fn ui_tab_frame(&mut self, ui: &mut egui::Ui) {
        ui.strong("Kiểu khung viền cho Thời khóa biểu");
        ui.add_space(4.0);

        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui
                .radio_value(&mut self.cfg.frame_mode, FrameMode::Image, "Ảnh khung")
                .changed();
            changed |= ui
                .radio_value(
                    &mut self.cfg.frame_mode,
                    FrameMode::CustomColor,
                    "Khung màu tự tạo",
                )
                .changed();
            changed |= ui
                .radio_value(&mut self.cfg.frame_mode, FrameMode::None, "Không khung")
                .changed();
        });

        ui.separator();

        match self.cfg.frame_mode {
            FrameMode::Image => {
                ui.label("Ảnh khung (JPG hoặc PNG trong suốt):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cfg.frame_image_path)
                            .desired_width(240.0),
                    );
                    if ui.button("Chọn ảnh...").clicked() {
                        if let Some(p) = win_util::pick_open_file(
                            "Chọn ảnh khung viền",
                            &[
                                ("Image Files (*.png;*.jpg;*.jpeg;*.webp)", "*.png;*.jpg;*.jpeg;*.webp"),
                                ("All Files", "*.*"),
                            ],
                        ) {
                            self.cfg.frame_image_path = p.to_string_lossy().to_string();
                            changed = true;
                        }
                    }
                });

                changed |= ui
                    .checkbox(
                        &mut self.cfg.frame_overlay_on_top,
                        "Đặt ảnh khung đè lên trên (dùng cho khung PNG trong suốt giữa)",
                    )
                    .changed();

                ui.add_space(6.0);
                ui.strong("Khoảng đệm (độ dày viền khung hiển thị):");
                let mut uniform = self.cfg.frame_inset_left;
                if ui
                    .add(egui::Slider::new(&mut uniform, 0.0..=140.0).text("Chỉnh đều 4 cạnh"))
                    .changed()
                {
                    self.cfg.frame_inset_left = uniform;
                    self.cfg.frame_inset_top = uniform;
                    self.cfg.frame_inset_right = uniform;
                    self.cfg.frame_inset_bottom = uniform;
                    changed = true;
                }
                changed |= ui
                    .add(egui::Slider::new(&mut self.cfg.frame_inset_left, 0.0..=160.0).text("Viền Trái"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut self.cfg.frame_inset_right, 0.0..=160.0).text("Viền Phải"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut self.cfg.frame_inset_top, 0.0..=160.0).text("Viền Trên"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut self.cfg.frame_inset_bottom, 0.0..=160.0).text("Viền Dưới"))
                    .changed();
            }
            FrameMode::CustomColor => {
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cfg.custom_border_thickness, 2.0..=80.0)
                            .text("Độ dày viền"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cfg.custom_border_radius, 0.0..=60.0)
                            .text("Bo góc khung"),
                    )
                    .changed();
                ui.horizontal(|ui| {
                    ui.label("Màu chính:");
                    changed |= ui
                        .color_edit_button_srgba_unmultiplied(&mut self.cfg.custom_border_color)
                        .changed();
                });
                changed |= ui
                    .checkbox(&mut self.cfg.custom_border_gradient, "Dùng hiệu ứng Gradient 2 màu")
                    .changed();
                if self.cfg.custom_border_gradient {
                    ui.horizontal(|ui| {
                        ui.label("Màu phụ:");
                        changed |= ui
                            .color_edit_button_srgba_unmultiplied(&mut self.cfg.custom_border_color2)
                            .changed();
                    });
                }
            }
            FrameMode::None => {
                ui.label("Hiển thị trực tiếp bảng Thời khóa biểu gọn gàng không viền ngoài.");
            }
        }

        if changed {
            self.timetable_dirty = true;
        }
    }

    fn ui_tab_character(&mut self, ui: &mut egui::Ui) {
        let mut char_changed = false;
        let mut tt_changed = false;

        ui.strong("Nhân vật động (GIF / PNG)");
        char_changed |= ui
            .checkbox(&mut self.cfg.show_character, "Hiển thị nhân vật đi kèm")
            .changed();

        if self.cfg.show_character {
            ui.add_space(4.0);
            ui.label("GIF / Ảnh trạng thái ĐÓNG (ngủ/chờ):");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.gif_closed_path).desired_width(240.0),
                );
                if ui.button("Chọn...").clicked() {
                    if let Some(p) = win_util::pick_open_file(
                        "Chọn GIF/Ảnh trạng thái đóng",
                        &[
                            ("Animated GIF / Images", "*.gif;*.png;*.jpg;*.webp"),
                            ("All Files", "*.*"),
                        ],
                    ) {
                        self.cfg.gif_closed_path = p.to_string_lossy().to_string();
                        char_changed = true;
                    }
                }
            });

            ui.label("GIF / Ảnh trạng thái MỞ (cười/chạy):");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.gif_open_path).desired_width(240.0),
                );
                if ui.button("Chọn...").clicked() {
                    if let Some(p) = win_util::pick_open_file(
                        "Chọn GIF/Ảnh trạng thái mở",
                        &[
                            ("Animated GIF / Images", "*.gif;*.png;*.jpg;*.webp"),
                            ("All Files", "*.*"),
                        ],
                    ) {
                        self.cfg.gif_open_path = p.to_string_lossy().to_string();
                        char_changed = true;
                    }
                }
            });

            ui.add_space(6.0);
            ui.checkbox(&mut self.cfg.gif_keep_aspect, "Giữ tỉ lệ gốc của GIF");
            let mut gw = self.cfg.gif_width;
            if ui
                .add(egui::Slider::new(&mut gw, 48..=700).text("Rộng nhân vật (px)"))
                .changed()
            {
                self.cfg.gif_width = gw;
                if self.cfg.gif_keep_aspect && self.gif_source_aspect > 0.05 {
                    self.cfg.gif_height =
                        ((gw as f32 / self.gif_source_aspect).round() as u32).clamp(32, 900);
                }
                char_changed = true;
            }
            let mut gh = self.cfg.gif_height;
            if ui
                .add(egui::Slider::new(&mut gh, 48..=700).text("Cao nhân vật (px)"))
                .changed()
            {
                self.cfg.gif_height = gh;
                if self.cfg.gif_keep_aspect && self.gif_source_aspect > 0.05 {
                    self.cfg.gif_width =
                        ((gh as f32 * self.gif_source_aspect).round() as u32).clamp(32, 900);
                }
                char_changed = true;
            }

            ui.add(egui::Slider::new(&mut self.cfg.gif_x, -600..=1400).text("Vị trí X so với TKB"));
            ui.add(egui::Slider::new(&mut self.cfg.gif_y, -300..=600).text("Vị trí Y so với TKB"));
            ui.small("Mẹo: Bạn có thể kéo trực tiếp nhân vật trong khung Xem trước bên phải!");

            ui.add(
                egui::Slider::new(&mut self.cfg.gif_speed, 0.25..=3.0)
                    .text("Tốc độ GIF")
                    .suffix("x"),
            );
            char_changed |= ui
                .checkbox(&mut self.cfg.gif_flip_h, "Lật ngang nhân vật")
                .changed();
        }

        ui.separator();
        ui.strong("Vị trí & Hiệu ứng Widget trên Desktop");
        ui.add_space(4.0);

        tt_changed |= ui
            .add(
                egui::Slider::new(&mut self.cfg.timetable_display_width, 350..=1600)
                    .text("Rộng TKB hiển thị (px)"),
            )
            .changed();

        let prev_edge = self.cfg.dock_edge;
        ui.horizontal(|ui| {
            ui.label("Gắn ở cạnh màn hình:");
            ui.radio_value(&mut self.cfg.dock_edge, DockEdge::Left, "Cạnh Trái");
            ui.radio_value(&mut self.cfg.dock_edge, DockEdge::Right, "Cạnh Phải");
        });
        if self.cfg.dock_edge != prev_edge && self.cfg.show_character {
            // Auto-mirror character position cleanly when switching edge!
            match self.cfg.dock_edge {
                DockEdge::Left => {
                    self.cfg.gif_x = (self.cfg.timetable_display_width as i32) - 40;
                }
                DockEdge::Right => {
                    self.cfg.gif_x = -(self.cfg.gif_width as i32) + 40;
                }
            }
        }

        let (_sw, sh) = win_util::primary_screen_size();
        ui.add(
            egui::Slider::new(&mut self.cfg.window_y, 0..=(sh - 100).max(200))
                .text("Độ cao Y trên màn hình"),
        );
        ui.horizontal(|ui| {
            if ui.button("Trên").clicked() {
                self.cfg.window_y = 60;
            }
            if ui.button("Giữa").clicked() {
                let th = self.rendered_tt.as_ref().map(|r| r.height as i32).unwrap_or(280);
                self.cfg.window_y = ((sh - th) / 2).max(0);
            }
            if ui.button("Dưới").clicked() {
                let th = self.rendered_tt.as_ref().map(|r| r.height as i32).unwrap_or(280);
                self.cfg.window_y = (sh - th - 70).max(0);
            }
        });

        ui.add(
            egui::Slider::new(&mut self.cfg.slide_duration_ms, 150..=1500)
                .text("Thời gian trượt")
                .suffix(" ms"),
        );
        let mut opacity_pct = ((self.cfg.opacity as f32 / 255.0) * 100.0).round() as u32;
        if ui
            .add(
                egui::Slider::new(&mut opacity_pct, 30..=100)
                    .text("Độ rõ (Opacity)")
                    .suffix("%"),
            )
            .changed()
        {
            self.cfg.opacity = ((opacity_pct as f32 / 100.0) * 255.0).round().clamp(50.0, 255.0) as u8;
        }

        ui.checkbox(
            &mut self.cfg.always_on_top,
            "Luôn nổi trên tất cả cửa sổ (Always on Top)",
        );
        ui.checkbox(
            &mut self.cfg.pause_when_occluded,
            "Tạm dừng GIF khi cửa sổ khác che khuất (tiết kiệm CPU)",
        );

        if char_changed {
            self.char_dirty = true;
        }
        if tt_changed {
            self.timetable_dirty = true;
        }
    }

    fn ui_tab_system(&mut self, ui: &mut egui::Ui) {
        ui.strong("Khởi động & Quản lý dữ liệu");
        ui.add_space(6.0);

        ui.checkbox(
            &mut self.cfg.start_with_windows,
            "Khởi động cùng Windows (Auto-start)",
        );

        ui.add_space(10.0);
        if ui.button("Mở thư mục cấu hình & tài nguyên (%APPDATA%)").clicked() {
            win_util::open_with_default_app(&config::app_data_dir().to_string_lossy());
        }

        if ui.button("Xuất ảnh Thời khóa biểu hiện tại ra PNG...").clicked() {
            if let Some(ref sheet) = self.current_sheet {
                if let Some(save_path) = win_util::pick_save_file(
                    "Lưu ảnh Thời khóa biểu",
                    &[("PNG Image (*.png)", "*.png")],
                    &format!("TKB_{}.png", self.cfg.sheet_name),
                ) {
                    // Render full crisp native resolution for export!
                    match renderer::render_timetable(sheet, &self.cfg, None)
                        .and_then(|r| renderer::save_rendered_png(&r, &save_path))
                    {
                        Ok(()) => {
                            self.status_msg = format!(
                                "Đã xuất ảnh PNG chất lượng cao: {}",
                                save_path.display()
                            );
                        }
                        Err(e) => self.error_msg = Some(e),
                    }
                }
            }
        }

        ui.separator();
        ui.strong("Thông tin tối ưu hiệu năng");
        ui.label("• Viết hoàn toàn bằng Rust + Win32 Layered Window.");
        ui.label("• Stream-decode GIF trực tiếp theo kích thước hiển thị (không bung hàng trăm MB khung hình lên RAM).");
        ui.label("• Bắt sự kiện Desktop bằng SetWinEventHook (không chạy vòng lặp polling 2ms như bản cũ).");
        ui.label("• Cửa sổ Cài đặt chạy tiến trình riêng: đóng xong giải phóng 100% RAM giao diện.");

        ui.separator();
        if ui
            .add(
                egui::Button::new("Khôi phục cài đặt mặc định")
                    .fill(Color32::from_rgb(160, 52, 52)),
            )
            .clicked()
        {
            let user_assets = config::ensure_user_assets();
            let mut def = AppConfig::default();
            def.sanitize(&user_assets);
            self.cfg = def;
            self.reload_excel();
            self.char_dirty = true;
            self.status_msg = "Đã đặt lại cấu hình mặc định (nhấn Áp dụng để lưu).".to_string();
        }
    }

    fn ui_live_preview(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Xem trước trực tiếp (Live Preview)");
            ui.separator();
            let prev_state = self.preview_open_state;
            ui.selectable_value(&mut self.preview_open_state, false, "Trạng thái ĐÓNG (Sleep)");
            ui.selectable_value(&mut self.preview_open_state, true, "Trạng thái MỞ (Smile)");
            if self.preview_open_state != prev_state {
                self.char_dirty = true;
            }
        });
        ui.small("Kéo nhân vật bằng chuột trong khung bên dưới để chỉnh tọa độ X / Y nhanh.");
        ui.add_space(4.0);

        let avail = ui.available_size();
        let (canvas_rect, response) =
            ui.allocate_exact_size(avail.max(Vec2::new(300.0, 250.0)), Sense::drag());

        let painter = ui.painter_at(canvas_rect);
        // Subtle checkerboard/dark-desktop backdrop
        painter.rect_filled(canvas_rect, 8.0, Color32::from_rgb(28, 33, 43));
        painter.rect_stroke(canvas_rect, 8.0, (1.0, Color32::from_rgb(65, 75, 92)));

        let Some(ref tt_tex) = self.tt_texture else {
            painter.text(
                canvas_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Chưa có dữ liệu Thời khóa biểu để xem trước",
                egui::FontId::proportional(16.0),
                Color32::GRAY,
            );
            return;
        };

        let bg_w = tt_tex.size()[0] as f32;
        let bg_h = tt_tex.size()[1] as f32;

        // Compute total bounding box in logical widget pixels
        let (min_x, min_y, max_x, max_y) = if self.cfg.show_character {
            let cx = self.cfg.gif_x as f32;
            let cy = self.cfg.gif_y as f32;
            let cw = self.cfg.gif_width as f32;
            let ch = self.cfg.gif_height as f32;
            (0.0f32.min(cx), 0.0f32.min(cy), bg_w.max(cx + cw), bg_h.max(cy + ch))
        } else {
            (0.0, 0.0, bg_w, bg_h)
        };

        let total_w = (max_x - min_x).max(1.0);
        let total_h = (max_y - min_y).max(1.0);
        let pad = 28.0;
        let scale = ((canvas_rect.width() - pad * 2.0) / total_w)
            .min((canvas_rect.height() - pad * 2.0) / total_h)
            .clamp(0.1, 1.5);

        let origin_x = canvas_rect.center().x - (total_w * scale) * 0.5 - min_x * scale;
        let origin_y = canvas_rect.center().y - (total_h * scale) * 0.5 - min_y * scale;

        let alpha = self.cfg.opacity;
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

        // Draw timetable
        let tt_rect = Rect::from_min_size(
            Pos2::new(origin_x, origin_y),
            Vec2::new(bg_w * scale, bg_h * scale),
        );
        painter.image(
            tt_tex.id(),
            tt_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );

        // Draw screen-edge guide line (shows where timetable hides when closed!)
        let edge_x = match self.cfg.dock_edge {
            DockEdge::Left => tt_rect.right(),
            DockEdge::Right => tt_rect.left(),
        };
        if !self.preview_open_state {
            // Dim the timetable portion that slides off-screen when docked
            painter.rect_filled(tt_rect, 0.0, Color32::from_rgba_unmultiplied(15, 18, 25, 155));
            painter.line_segment(
                [
                    Pos2::new(edge_x, canvas_rect.top() + 8.0),
                    Pos2::new(edge_x, canvas_rect.bottom() - 8.0),
                ],
                (2.0, Color32::from_rgb(255, 200, 70)),
            );
            painter.text(
                Pos2::new(edge_x + 6.0, canvas_rect.top() + 14.0),
                egui::Align2::LEFT_TOP,
                "Mép màn hình (khi thu gọn)",
                egui::FontId::proportional(12.0),
                Color32::from_rgb(255, 210, 90),
            );
        }

        // Draw character GIF
        if self.cfg.show_character {
            let char_rect = Rect::from_min_size(
                Pos2::new(
                    origin_x + self.cfg.gif_x as f32 * scale,
                    origin_y + self.cfg.gif_y as f32 * scale,
                ),
                Vec2::new(
                    self.cfg.gif_width as f32 * scale,
                    self.cfg.gif_height as f32 * scale,
                ),
            );
            if let Some(ref ctex) = self.char_texture {
                painter.image(
                    ctex.id(),
                    char_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    tint,
                );
            }
            // Subtle dashed/thin guide box around character
            painter.rect_stroke(
                char_rect,
                2.0,
                (1.0, Color32::from_rgba_unmultiplied(120, 200, 255, 130)),
            );

            // Allow dragging character directly in preview!
            if response.dragged() {
                let delta = response.drag_delta();
                self.cfg.gif_x = (self.cfg.gif_x as f32 + delta.x / scale).round() as i32;
                self.cfg.gif_y = (self.cfg.gif_y as f32 + delta.y / scale).round() as i32;
            }
        }

        // Footer dimensions readout inside preview
        painter.text(
            Pos2::new(canvas_rect.left() + 10.0, canvas_rect.bottom() - 10.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "TKB: {}×{} px | Nhân vật: {}×{} @ ({}, {}) | Tỉ lệ xem: {:.0}%",
                bg_w as u32,
                bg_h as u32,
                self.cfg.gif_width,
                self.cfg.gif_height,
                self.cfg.gif_x,
                self.cfg.gif_y,
                scale * 100.0
            ),
            egui::FontId::proportional(12.0),
            Color32::from_rgb(175, 185, 200),
        );
    }
}
