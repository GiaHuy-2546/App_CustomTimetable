use crate::config::{AppConfig, FrameMode};
use crate::xlsx::{BorderSide, BorderStyle, HAlign, MergeRange, SheetData, VAlign};
use fontdue::{Font, FontSettings};
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use std::collections::HashMap;
use std::path::Path;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

pub struct RenderedTimetable {
    /// RGBA bytes (straight alpha, width * height * 4)
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

struct FontPair {
    regular: Font,
    bold: Font,
}

impl FontPair {
    fn load(family: &str) -> Self {
        let (reg_files, bold_files): (&[&str], &[&str]) = match family.to_lowercase().as_str() {
            "segoe ui" => (
                &["segoeui.ttf", "calibri.ttf", "arial.ttf"],
                &["segoeuib.ttf", "calibrib.ttf", "arialbd.ttf"],
            ),
            "arial" => (
                &["arial.ttf", "segoeui.ttf", "calibri.ttf"],
                &["arialbd.ttf", "segoeuib.ttf", "calibrib.ttf"],
            ),
            "tahoma" => (
                &["tahoma.ttf", "segoeui.ttf", "arial.ttf"],
                &["tahomabd.ttf", "segoeuib.ttf", "arialbd.ttf"],
            ),
            _ => (
                &["calibri.ttf", "segoeui.ttf", "arial.ttf"],
                &["calibrib.ttf", "segoeuib.ttf", "arialbd.ttf"],
            ),
        };

        let load_any = |candidates: &[&str]| -> Font {
            let fonts_dir = Path::new(r"C:\Windows\Fonts");
            for name in candidates {
                let p = fonts_dir.join(name);
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                        return font;
                    }
                }
            }
            // Absolute fallback: try any known system TTF
            for name in ["segoeui.ttf", "arial.ttf", "tahoma.ttf", "verdana.ttf"] {
                if let Ok(bytes) = std::fs::read(fonts_dir.join(name)) {
                    if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                        return font;
                    }
                }
            }
            panic!("Không tìm thấy font hệ thống trong C:\\Windows\\Fonts");
        };

        let regular = load_any(reg_files);
        let bold = load_any(bold_files);
        Self { regular, bold }
    }
}

/// Computes effective column widths (in render pixels) for the given sheet and config.
pub fn effective_col_widths(sheet: &SheetData, cfg: &AppConfig) -> Vec<f32> {
    let mut out = Vec::with_capacity(sheet.cols);
    for c in 0..sheet.cols {
        let w = cfg
            .col_widths
            .get(c)
            .copied()
            .filter(|&v| v >= 20.0)
            .unwrap_or_else(|| sheet.default_col_widths.get(c).copied().unwrap_or(180.0));
        out.push(w);
    }
    out
}

/// Renders the timetable table (with optional frame) at crisp high resolution,
/// optionally downscaled to `target_display_width` if `Some(...)`.
pub fn render_timetable(
    sheet: &SheetData,
    cfg: &AppConfig,
    target_display_width: Option<u32>,
) -> Result<RenderedTimetable, String> {
    let fonts = FontPair::load(&cfg.font_family);
    let col_widths = effective_col_widths(sheet, cfg);

    // Compute row heights
    let mut row_heights = Vec::with_capacity(sheet.rows);
    for r in 0..sheet.rows {
        let h = if r == 0 {
            cfg.header_row_height
        } else if sheet.is_empty_row.get(r).copied().unwrap_or(false) {
            cfg.empty_row_height
        } else {
            cfg.row_height
        };
        row_heights.push(h.max(6.0));
    }

    let table_w: f32 = col_widths.iter().sum::<f32>().max(64.0);
    let table_h: f32 = row_heights.iter().sum::<f32>().max(64.0);

    // Extra margin on the table pixmap so thick outer borders aren't clipped
    let outer_pad = (cfg.border_width * 2.5).ceil();
    let tbl_pw = (table_w + outer_pad * 2.0).ceil() as u32;
    let tbl_ph = (table_h + outer_pad * 2.0).ceil() as u32;

    let mut table_pm =
        Pixmap::new(tbl_pw, tbl_ph).ok_or_else(|| "Không thể cấp phát Pixmap bảng TKB".to_string())?;
    table_pm.fill(Color::WHITE);

    // Prefix sums for cell coordinates
    let mut col_x = Vec::with_capacity(sheet.cols + 1);
    col_x.push(outer_pad);
    for &w in &col_widths {
        col_x.push(col_x.last().unwrap() + w);
    }
    let mut row_y = Vec::with_capacity(sheet.rows + 1);
    row_y.push(outer_pad);
    for &h in &row_heights {
        row_y.push(row_y.last().unwrap() + h);
    }

    // Build merge lookup: cell (r, c) -> merge index
    let mut cell_merge: HashMap<(usize, usize), usize> = HashMap::new();
    for (idx, m) in sheet.merges.iter().enumerate() {
        for r in m.r1..=m.r2.min(sheet.rows - 1) {
            for c in m.c1..=m.c2.min(sheet.cols - 1) {
                cell_merge.insert((r, c), idx);
            }
        }
    }

    // 1. Fill cell backgrounds (non-merged and merged)
    for r in 0..sheet.rows {
        for c in 0..sheet.cols {
            if let Some(&midx) = cell_merge.get(&(r, c)) {
                let m = sheet.merges[midx];
                if r != m.r1 || c != m.c1 {
                    continue;
                }
                if let Some(rgba) = sheet.cells[r][c].style.fill {
                    let x1 = col_x[m.c1];
                    let y1 = row_y[m.r1];
                    let x2 = col_x[(m.c2 + 1).min(sheet.cols)];
                    let y2 = row_y[(m.r2 + 1).min(sheet.rows)];
                    fill_rect(&mut table_pm, x1, y1, x2 - x1, y2 - y1, rgba);
                }
            } else if let Some(rgba) = sheet.cells[r][c].style.fill {
                let x1 = col_x[c];
                let y1 = row_y[r];
                fill_rect(&mut table_pm, x1, y1, col_widths[c], row_heights[r], rgba);
            }
        }
    }

    // 2. Draw cell borders (skipping interior edges inside merged cells!)
    let draw_border_line = |pm: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, side: BorderSide| {
        if side.style == BorderStyle::None {
            return;
        }
        let width = (cfg.border_width * side.style.thickness_factor()).max(1.0);
        stroke_line(pm, x1, y1, x2, y2, width, side.color);
    };

    for r in 0..sheet.rows {
        for c in 0..sheet.cols {
            let st = &sheet.cells[r][c].style;
            let x1 = col_x[c];
            let y1 = row_y[r];
            let x2 = col_x[c + 1];
            let y2 = row_y[r + 1];
            let m_here = cell_merge.get(&(r, c)).copied();

            // Top border (skip if cell above is in the SAME merge)
            let same_top = r > 0 && m_here.is_some() && cell_merge.get(&(r - 1, c)).copied() == m_here;
            if !same_top {
                draw_border_line(&mut table_pm, x1, y1, x2, y1, st.borders.top);
            }
            // Bottom border
            let same_bot =
                r + 1 < sheet.rows && m_here.is_some() && cell_merge.get(&(r + 1, c)).copied() == m_here;
            if !same_bot {
                draw_border_line(&mut table_pm, x1, y2, x2, y2, st.borders.bottom);
            }
            // Left border
            let same_left = c > 0 && m_here.is_some() && cell_merge.get(&(r, c - 1)).copied() == m_here;
            if !same_left {
                draw_border_line(&mut table_pm, x1, y1, x1, y2, st.borders.left);
            }
            // Right border
            let same_right =
                c + 1 < sheet.cols && m_here.is_some() && cell_merge.get(&(r, c + 1)).copied() == m_here;
            if !same_right {
                draw_border_line(&mut table_pm, x2, y1, x2, y2, st.borders.right);
            }
        }
    }

    // 3. Draw text into each visible cell / merged region
    let mut table_rgba = premul_to_straight_rgba(&table_pm);
    for r in 0..sheet.rows {
        for c in 0..sheet.cols {
            let (rect_x, rect_y, rect_w, rect_h) = if let Some(&midx) = cell_merge.get(&(r, c)) {
                let m: MergeRange = sheet.merges[midx];
                if r != m.r1 || c != m.c1 {
                    continue;
                }
                let x1 = col_x[m.c1];
                let y1 = row_y[m.r1];
                let x2 = col_x[(m.c2 + 1).min(sheet.cols)];
                let y2 = row_y[(m.r2 + 1).min(sheet.rows)];
                (x1, y1, x2 - x1, y2 - y1)
            } else {
                (col_x[c], row_y[r], col_widths[c], row_heights[r])
            };

            let cell = &sheet.cells[r][c];
            let text = cell.text.trim();
            if text.is_empty() {
                continue;
            }

            let font = if cell.style.bold || r == 0 || c <= 1 {
                &fonts.bold
            } else {
                &fonts.regular
            };

            // Respect relative font scale from Excel vs user's base font_size
            let base_px = cfg.font_size * (cell.style.font_size / 11.0).clamp(0.75, 1.8);
            draw_wrapped_text(
                &mut table_rgba,
                tbl_pw,
                tbl_ph,
                font,
                text,
                base_px,
                cell.style.text_color,
                rect_x + cfg.cell_padding_x,
                rect_y + cfg.cell_padding_y,
                (rect_w - cfg.cell_padding_x * 2.0).max(8.0),
                (rect_h - cfg.cell_padding_y * 2.0).max(8.0),
                cell.style.h_align,
                cell.style.v_align,
            );
        }
    }

    // 4. Composite with Frame (Image frame / Custom border / None)
    let table_img = RgbaImage::from_raw(tbl_pw, tbl_ph, table_rgba)
        .ok_or_else(|| "Lỗi tạo ảnh bảng TKB".to_string())?;

    let composed: RgbaImage = match cfg.frame_mode {
        FrameMode::Image => composite_image_frame(&table_img, cfg),
        FrameMode::CustomColor => composite_custom_border(&table_img, cfg),
        FrameMode::None => table_img,
    };

    // 5. Optionally resize to exact display width with crisp Lanczos3 filter
    let final_img = if let Some(target_w) = target_display_width {
        if target_w > 0 && target_w != composed.width() {
            let ratio = target_w as f64 / composed.width() as f64;
            let target_h = ((composed.height() as f64 * ratio).round() as u32).max(1);
            image::imageops::resize(&composed, target_w, target_h, FilterType::Lanczos3)
        } else {
            composed
        }
    } else {
        composed
    };

    let width = final_img.width();
    let height = final_img.height();
    Ok(RenderedTimetable {
        rgba: final_img.into_raw(),
        width,
        height,
    })
}

fn composite_image_frame(table_img: &RgbaImage, cfg: &AppConfig) -> RgbaImage {
    if cfg.frame_image_path.is_empty() || !Path::new(&cfg.frame_image_path).exists() {
        return table_img.clone();
    }
    let Ok(dyn_frame) = image::open(&cfg.frame_image_path) else {
        return table_img.clone();
    };
    let frame_raw = dyn_frame.to_rgba8();

    let il = cfg.frame_inset_left.max(0.0).round() as u32;
    let it = cfg.frame_inset_top.max(0.0).round() as u32;
    let ir = cfg.frame_inset_right.max(0.0).round() as u32;
    let ib = cfg.frame_inset_bottom.max(0.0).round() as u32;

    let out_w = table_img.width() + il + ir;
    let out_h = table_img.height() + it + ib;

    let frame_resized = if frame_raw.width() != out_w || frame_raw.height() != out_h {
        image::imageops::resize(&frame_raw, out_w, out_h, FilterType::Lanczos3)
    } else {
        frame_raw
    };

    let mut out = RgbaImage::from_pixel(out_w, out_h, image::Rgba([0, 0, 0, 0]));
    if cfg.frame_overlay_on_top {
        // Table underneath, transparent PNG frame on top
        image::imageops::overlay(&mut out, table_img, il as i64, it as i64);
        image::imageops::overlay(&mut out, &frame_resized, 0, 0);
    } else {
        // Frame image as background (like tkb_khung.jpg), table pasted inside insets
        image::imageops::overlay(&mut out, &frame_resized, 0, 0);
        image::imageops::overlay(&mut out, table_img, il as i64, it as i64);
    }
    out
}

fn composite_custom_border(table_img: &RgbaImage, cfg: &AppConfig) -> RgbaImage {
    let thick = cfg.custom_border_thickness.clamp(0.0, 120.0).round() as u32;
    let out_w = table_img.width() + thick * 2;
    let out_h = table_img.height() + thick * 2;

    let Some(mut pm) = Pixmap::new(out_w, out_h) else {
        return table_img.clone();
    };

    let r = cfg
        .custom_border_radius
        .clamp(0.0, (out_w.min(out_h) as f32) * 0.45);
    if let Some(path) = rounded_rect_path(0.0, 0.0, out_w as f32, out_h as f32, r) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        let c1 = Color::from_rgba8(
            cfg.custom_border_color[0],
            cfg.custom_border_color[1],
            cfg.custom_border_color[2],
            cfg.custom_border_color[3],
        );
        if cfg.custom_border_gradient {
            let c2 = Color::from_rgba8(
                cfg.custom_border_color2[0],
                cfg.custom_border_color2[1],
                cfg.custom_border_color2[2],
                cfg.custom_border_color2[3],
            );
            paint.shader = LinearGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(out_w as f32, out_h as f32),
                vec![GradientStop::new(0.0, c1), GradientStop::new(1.0, c2)],
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap();
        } else {
            paint.set_color(c1);
        }
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    let bg_rgba = premul_to_straight_rgba(&pm);
    let mut out = RgbaImage::from_raw(out_w, out_h, bg_rgba)
        .unwrap_or_else(|| RgbaImage::new(out_w, out_h));
    image::imageops::overlay(&mut out, table_img, thick as i64, thick as i64);
    out
}

fn fill_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgba: [u8; 4]) {
    let Some(rect) = Rect::from_xywh(x, y, w.max(0.1), h.max(0.1)) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    pm.fill_rect(rect, &paint, Transform::identity(), None);
}

fn stroke_line(pm: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = false;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    if r <= 0.5 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = r * 0.55228475;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn premul_to_straight_rgba(pm: &Pixmap) -> Vec<u8> {
    let data = pm.data();
    let mut out = vec![0u8; data.len()];
    for (src, dst) in data.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let af = 255.0 / a as f32;
            dst[0] = ((src[0] as f32 * af).round().min(255.0)) as u8;
            dst[1] = ((src[1] as f32 * af).round().min(255.0)) as u8;
            dst[2] = ((src[2] as f32 * af).round().min(255.0)) as u8;
            dst[3] = a;
        }
    }
    out
}

fn measure_line_width(font: &Font, text: &str, px: f32) -> f32 {
    let mut w = 0.0f32;
    let mut prev: Option<char> = None;
    for ch in text.chars() {
        if let Some(p) = prev {
            if let Some(kern) = font.horizontal_kern(p, ch, px) {
                w += kern;
            }
        }
        w += font.metrics(ch, px).advance_width;
        prev = Some(ch);
    }
    w
}

fn wrap_text_lines(font: &Font, text: &str, px: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_para in text.split('\n') {
        let words: Vec<&str> = raw_para.split_whitespace().collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in words {
            let candidate = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if cur.is_empty() || measure_line_width(font, &candidate, px) <= max_w {
                cur = candidate;
            } else {
                lines.push(cur);
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn draw_wrapped_text(
    rgba: &mut [u8],
    img_w: u32,
    img_h: u32,
    font: &Font,
    text: &str,
    mut px: f32,
    color: [u8; 4],
    box_x: f32,
    box_y: f32,
    box_w: f32,
    box_h: f32,
    h_align: HAlign,
    v_align: VAlign,
) {
    // Auto-shrink slightly if text overflows the cell height or single word overflows width
    let mut lines = wrap_text_lines(font, text, px, box_w);
    let mut line_h = px * 1.24;
    for _ in 0..8 {
        let total_h = lines.len() as f32 * line_h;
        let max_line_w = lines
            .iter()
            .map(|l| measure_line_width(font, l, px))
            .fold(0.0f32, f32::max);
        if (total_h <= box_h * 1.04 && max_line_w <= box_w * 1.03) || px <= 9.0 {
            break;
        }
        px = (px * 0.88).max(9.0);
        line_h = px * 1.24;
        lines = wrap_text_lines(font, text, px, box_w);
    }

    let total_h = lines.len() as f32 * line_h;
    let start_y = match v_align {
        VAlign::Top => box_y,
        VAlign::Bottom => box_y + (box_h - total_h).max(0.0),
        VAlign::Center => box_y + (box_h - total_h) * 0.5,
    };

    let lm = font.horizontal_line_metrics(px);
    let ascent = lm.map(|m| m.ascent).unwrap_or(px * 0.8);

    for (i, line) in lines.iter().enumerate() {
        let lw = measure_line_width(font, line, px);
        let mut pen_x = match h_align {
            HAlign::Left => box_x,
            HAlign::Right => box_x + (box_w - lw),
            HAlign::Center => box_x + (box_w - lw) * 0.5,
        };
        let baseline_y = start_y + i as f32 * line_h + ascent + (line_h - px) * 0.25;

        let mut prev: Option<char> = None;
        for ch in line.chars() {
            if let Some(p) = prev {
                if let Some(kern) = font.horizontal_kern(p, ch, px) {
                    pen_x += kern;
                }
            }
            let (metrics, bitmap) = font.rasterize(ch, px);
            let gx0 = (pen_x + metrics.xmin as f32).round() as i32;
            let gy0 = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;

            for gy in 0..metrics.height {
                let py = gy0 + gy as i32;
                if py < 0 || py >= img_h as i32 {
                    continue;
                }
                for gx in 0..metrics.width {
                    let px_i = gx0 + gx as i32;
                    if px_i < 0 || px_i >= img_w as i32 {
                        continue;
                    }
                    let cov = bitmap[gy * metrics.width + gx];
                    if cov == 0 {
                        continue;
                    }
                    let idx = ((py as u32 * img_w + px_i as u32) * 4) as usize;
                    let alpha = (cov as u32 * color[3] as u32) / 255;
                    let inv = 255 - alpha;
                    rgba[idx] = ((color[0] as u32 * alpha + rgba[idx] as u32 * inv) / 255) as u8;
                    rgba[idx + 1] =
                        ((color[1] as u32 * alpha + rgba[idx + 1] as u32 * inv) / 255) as u8;
                    rgba[idx + 2] =
                        ((color[2] as u32 * alpha + rgba[idx + 2] as u32 * inv) / 255) as u8;
                    rgba[idx + 3] = (rgba[idx + 3] as u32 + alpha)
                        .min(255) as u8;
                }
            }
            pen_x += metrics.advance_width;
            prev = Some(ch);
        }
    }
}

/// Saves rendered timetable to a PNG file (for the "Export PNG" utility in Settings).
pub fn save_rendered_png(rendered: &RenderedTimetable, path: &Path) -> Result<(), String> {
    let img = RgbaImage::from_raw(rendered.width, rendered.height, rendered.rgba.clone())
        .ok_or_else(|| "Dữ liệu ảnh không hợp lệ".to_string())?;
    DynamicImage::ImageRgba8(img)
        .save(path)
        .map_err(|e| format!("Không thể lưu ảnh PNG: {e}"))
}
