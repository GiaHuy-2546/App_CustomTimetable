use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Hair,
    Thin,
    Medium,
    Thick,
    Double,
}

impl BorderStyle {
    pub fn thickness_factor(self) -> f32 {
        match self {
            BorderStyle::None => 0.0,
            BorderStyle::Hair => 0.5,
            BorderStyle::Thin => 0.9,
            BorderStyle::Medium => 1.6,
            BorderStyle::Thick => 2.2,
            BorderStyle::Double => 2.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BorderSide {
    pub style: BorderStyle,
    pub color: [u8; 4],
}

impl Default for BorderSide {
    fn default() -> Self {
        Self {
            style: BorderStyle::None,
            color: [0, 0, 0, 255],
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CellBorders {
    pub left: BorderSide,
    pub right: BorderSide,
    pub top: BorderSide,
    pub bottom: BorderSide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone)]
pub struct CellStyle {
    pub fill: Option<[u8; 4]>,
    pub text_color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    pub font_size: f32,
    pub borders: CellBorders,
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub wrap_text: bool,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            fill: None,
            text_color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            font_size: 11.0,
            borders: CellBorders::default(),
            h_align: HAlign::Center,
            v_align: VAlign::Center,
            wrap_text: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CellData {
    pub text: String,
    pub style: CellStyle,
}

#[derive(Debug, Clone, Copy)]
pub struct MergeRange {
    pub r1: usize, // 0-based inclusive
    pub c1: usize,
    pub r2: usize, // 0-based inclusive
    pub c2: usize,
}

#[derive(Debug, Clone)]
pub struct SheetData {
    pub name: String,
    pub rows: usize,
    pub cols: usize,
    /// Indexed as `cells[row][col]` (0-based).
    pub cells: Vec<Vec<CellData>>,
    pub merges: Vec<MergeRange>,
    /// Default column widths read from Excel (converted to logical pixels).
    pub default_col_widths: Vec<f32>,
    /// Default row heights in points (None if Excel default).
    #[allow(dead_code)]
    pub row_heights_pt: Vec<Option<f32>>,
    /// True if a row has no text and no colored fill (e.g. noon break spacer row).
    pub is_empty_row: Vec<bool>,
}

/// Lists all sheet names in an `.xlsx` workbook in tab order.
#[allow(dead_code)]
pub fn list_sheets(path: &Path) -> Result<Vec<String>, String> {
    let file = File::open(path).map_err(|e| format!("Không mở được file Excel: {e}"))?;
    let mut zip = ZipArchive::new(file).map_err(|e| format!("File .xlsx không hợp lệ: {e}"))?;
    let wb_xml = read_zip_string(&mut zip, "xl/workbook.xml")?;
    let doc = roxmltree::Document::parse(&wb_xml).map_err(|e| format!("Lỗi XML workbook: {e}"))?;
    let mut names = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "sheet" {
            if let Some(name) = node.attribute("name") {
                names.push(name.to_string());
            }
        }
    }
    Ok(names)
}

/// Loads a specific sheet (or the first sheet if `sheet_name` is empty / not found).
pub fn load_sheet(path: &Path, sheet_name: &str) -> Result<(SheetData, Vec<String>), String> {
    let file = File::open(path).map_err(|e| format!("Không mở được file Excel: {e}"))?;
    let mut zip = ZipArchive::new(file).map_err(|e| format!("File .xlsx không hợp lệ: {e}"))?;

    // 1. Parse workbook.xml & workbook.xml.rels to map sheet names -> zip paths
    let wb_xml = read_zip_string(&mut zip, "xl/workbook.xml")?;
    let rels_xml = read_zip_string(&mut zip, "xl/_rels/workbook.xml.rels")?;

    let rels = parse_rels(&rels_xml)?;
    let wb_doc =
        roxmltree::Document::parse(&wb_xml).map_err(|e| format!("Lỗi XML workbook: {e}"))?;

    let mut sheets: Vec<(String, String)> = Vec::new();
    for node in wb_doc.descendants() {
        if node.tag_name().name() == "sheet" {
            if let Some(name) = node.attribute("name") {
                let rid = node
                    .attributes()
                    .find(|a| a.name() == "id")
                    .map(|a| a.value())
                    .unwrap_or("");
                if let Some(target) = rels.get(rid) {
                    let norm = normalize_xl_path(target);
                    sheets.push((name.to_string(), norm));
                }
            }
        }
    }
    if sheets.is_empty() {
        return Err("File Excel không có trang (sheet) nào.".to_string());
    }

    let all_names: Vec<String> = sheets.iter().map(|(n, _)| n.clone()).collect();
    let (chosen_name, sheet_path) = sheets
        .iter()
        .find(|(n, _)| n == sheet_name)
        .or_else(|| sheets.first())
        .unwrap()
        .clone();

    // 2. Parse theme colors (optional)
    let theme_colors = read_zip_string(&mut zip, "xl/theme/theme1.xml")
        .ok()
        .map(|s| parse_theme_colors(&s))
        .unwrap_or_else(default_office_theme_colors);

    // 3. Parse shared strings (optional)
    let shared_strings = read_zip_string(&mut zip, "xl/sharedStrings.xml")
        .ok()
        .map(|s| parse_shared_strings(&s))
        .unwrap_or_default();

    // 4. Parse styles.xml (optional)
    let styles = read_zip_string(&mut zip, "xl/styles.xml")
        .ok()
        .map(|s| parse_styles(&s, &theme_colors))
        .unwrap_or_default();

    // 5. Parse target worksheet XML
    let sheet_xml = read_zip_string(&mut zip, &sheet_path)?;
    let sheet_data = parse_worksheet(&chosen_name, &sheet_xml, &shared_strings, &styles)?;

    Ok((sheet_data, all_names))
}

fn read_zip_string(zip: &mut ZipArchive<File>, name: &str) -> Result<String, String> {
    let mut f = zip
        .by_name(name)
        .map_err(|e| format!("Thiếu thành phần {name} trong .xlsx: {e}"))?;
    let mut s = String::new();
    f.read_to_string(&mut s)
        .map_err(|e| format!("Lỗi đọc {name}: {e}"))?;
    Ok(s)
}

fn normalize_xl_path(target: &str) -> String {
    let t = target.trim_start_matches('/');
    if t.starts_with("xl/") {
        t.to_string()
    } else {
        format!("xl/{t}")
    }
}

fn parse_rels(xml: &str) -> Result<HashMap<String, String>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("Lỗi XML rels: {e}"))?;
    let mut map = HashMap::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "Relationship" {
            if let (Some(id), Some(target)) = (node.attribute("Id"), node.attribute("Target")) {
                map.insert(id.to_string(), target.to_string());
            }
        }
    }
    Ok(map)
}

/// Standard Office 2013+ theme fallback in Excel theme-index order:
/// 0: lt1, 1: dk1, 2: lt2, 3: dk2, 4..9: accent1..6
fn default_office_theme_colors() -> Vec<[u8; 3]> {
    vec![
        [255, 255, 255], // 0: lt1
        [0, 0, 0],       // 1: dk1
        [231, 230, 230], // 2: lt2
        [68, 84, 106],   // 3: dk2
        [68, 114, 196],  // 4: accent1
        [237, 125, 49],  // 5: accent2
        [165, 165, 165], // 6: accent3
        [255, 192, 0],   // 7: accent4
        [91, 155, 213],  // 8: accent5
        [112, 173, 71],  // 9: accent6
        [5, 99, 193],    // 10: hlink
        [149, 79, 114],  // 11: folHlink
    ]
}

fn parse_theme_colors(xml: &str) -> Vec<[u8; 3]> {
    let mut result = default_office_theme_colors();
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return result;
    };
    let Some(scheme) = doc
        .descendants()
        .find(|n| n.tag_name().name() == "clrScheme")
    else {
        return result;
    };

    let map_name = |tag: &str| -> Option<usize> {
        match tag {
            "lt1" => Some(0),
            "dk1" => Some(1),
            "lt2" => Some(2),
            "dk2" => Some(3),
            "accent1" => Some(4),
            "accent2" => Some(5),
            "accent3" => Some(6),
            "accent4" => Some(7),
            "accent5" => Some(8),
            "accent6" => Some(9),
            "hlink" => Some(10),
            "folHlink" => Some(11),
            _ => None,
        }
    };

    for child in scheme.children().filter(|c| c.is_element()) {
        if let Some(idx) = map_name(child.tag_name().name()) {
            for cnode in child.children().filter(|c| c.is_element()) {
                let hex = match cnode.tag_name().name() {
                    "srgbClr" => cnode.attribute("val"),
                    "sysClr" => cnode.attribute("lastClr").or_else(|| cnode.attribute("val")),
                    _ => None,
                };
                if let Some(h) = hex.and_then(parse_hex_rgb) {
                    result[idx] = h;
                    break;
                }
            }
        }
    }
    result
}

fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let s = s.trim();
    let hex = if s.len() == 8 { &s[2..8] } else if s.len() == 6 { s } else { return None; };
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Applies OOXML tint (-1.0..=1.0) in HSL space just like Microsoft Excel.
fn apply_tint(rgb: [u8; 3], tint: f64) -> [u8; 3] {
    if tint.abs() < 1e-6 {
        return rgb;
    }
    let r = rgb[0] as f64 / 255.0;
    let g = rgb[1] as f64 / 255.0;
    let b = rgb[2] as f64 / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let mut l = (max + min) / 2.0;
    let (h, s) = if (max - min).abs() < 1e-9 {
        (0.0, 0.0)
    } else {
        let d = max - min;
        let s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        let mut h = if (max - r).abs() < 1e-9 {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if (max - g).abs() < 1e-9 {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h /= 6.0;
        (h, s)
    };

    if tint < 0.0 {
        l *= 1.0 + tint;
    } else {
        l = l * (1.0 - tint) + tint;
    }
    l = l.clamp(0.0, 1.0);

    let (nr, ng, nb) = if s.abs() < 1e-9 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hue2rgb = |mut t: f64| -> f64 {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            if t < 1.0 / 6.0 {
                return p + (q - p) * 6.0 * t;
            }
            if t < 0.5 {
                return q;
            }
            if t < 2.0 / 3.0 {
                return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
            }
            p
        };
        (hue2rgb(h + 1.0 / 3.0), hue2rgb(h), hue2rgb(h - 1.0 / 3.0))
    };

    [
        (nr * 255.0).round().clamp(0.0, 255.0) as u8,
        (ng * 255.0).round().clamp(0.0, 255.0) as u8,
        (nb * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn resolve_ooxml_color(node: roxmltree::Node, theme_colors: &[[u8; 3]]) -> Option<[u8; 4]> {
    if let Some(rgb_str) = node.attribute("rgb") {
        if let Some([r, g, b]) = parse_hex_rgb(rgb_str) {
            return Some([r, g, b, 255]);
        }
    }
    if let Some(theme_str) = node.attribute("theme") {
        if let Ok(idx) = theme_str.parse::<usize>() {
            if let Some(&base) = theme_colors.get(idx) {
                let tint = node
                    .attribute("tint")
                    .and_then(|t| t.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let [r, g, b] = apply_tint(base, tint);
                return Some([r, g, b, 255]);
            }
        }
    }
    if let Some(idx_str) = node.attribute("indexed") {
        if let Ok(idx) = idx_str.parse::<usize>() {
            // 64 is System Foreground (black)
            if idx == 64 {
                return Some([0, 0, 0, 255]);
            }
            if let Some([r, g, b]) = indexed_excel_color(idx) {
                return Some([r, g, b, 255]);
            }
        }
    }
    None
}

fn indexed_excel_color(idx: usize) -> Option<[u8; 3]> {
    let table: &[(usize, [u8; 3])] = &[
        (0, [0, 0, 0]),
        (1, [255, 255, 255]),
        (2, [255, 0, 0]),
        (3, [0, 255, 0]),
        (4, [0, 0, 255]),
        (5, [255, 255, 0]),
        (6, [255, 0, 255]),
        (7, [0, 255, 255]),
        (8, [0, 0, 0]),
        (9, [255, 255, 255]),
        (10, [255, 0, 0]),
        (11, [0, 255, 0]),
        (12, [0, 0, 255]),
        (13, [255, 255, 0]),
        (22, [192, 192, 192]),
        (23, [128, 128, 128]),
        (40, [0, 204, 255]),
        (41, [204, 255, 255]),
        (42, [204, 255, 204]),
        (43, [255, 255, 153]),
        (44, [153, 204, 255]),
        (45, [255, 153, 204]),
        (46, [204, 153, 255]),
        (47, [255, 204, 153]),
    ];
    table.iter().find(|(k, _)| *k == idx).map(|(_, v)| *v)
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for si in doc.descendants().filter(|n| n.tag_name().name() == "si") {
        let mut text = String::new();
        for t in si.descendants().filter(|n| n.tag_name().name() == "t") {
            if let Some(s) = t.text() {
                text.push_str(s);
            }
        }
        list.push(text);
    }
    list
}

#[derive(Clone)]
struct FontDef {
    bold: bool,
    italic: bool,
    size: f32,
    color: [u8; 4],
}

fn parse_border_style(s: Option<&str>) -> BorderStyle {
    match s {
        Some("hair") | Some("dotted") | Some("dashed") => BorderStyle::Hair,
        Some("thin") | Some("dashDot") | Some("dashDotDot") => BorderStyle::Thin,
        Some("medium") | Some("mediumDashed") | Some("mediumDashDot") => BorderStyle::Medium,
        Some("thick") => BorderStyle::Thick,
        Some("double") => BorderStyle::Double,
        _ => BorderStyle::None,
    }
}

fn parse_styles(xml: &str, theme_colors: &[[u8; 3]]) -> Vec<CellStyle> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };

    // Fonts
    let mut fonts: Vec<FontDef> = Vec::new();
    if let Some(fonts_node) = doc.descendants().find(|n| n.tag_name().name() == "fonts") {
        for f in fonts_node.children().filter(|n| n.tag_name().name() == "font") {
            let bold = f.children().any(|c| c.tag_name().name() == "b");
            let italic = f.children().any(|c| c.tag_name().name() == "i");
            let size = f
                .children()
                .find(|c| c.tag_name().name() == "sz")
                .and_then(|c| c.attribute("val"))
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(11.0);
            let color = f
                .children()
                .find(|c| c.tag_name().name() == "color")
                .and_then(|c| resolve_ooxml_color(c, theme_colors))
                .unwrap_or([0, 0, 0, 255]);
            fonts.push(FontDef {
                bold,
                italic,
                size,
                color,
            });
        }
    }

    // Fills
    let mut fills: Vec<Option<[u8; 4]>> = Vec::new();
    if let Some(fills_node) = doc.descendants().find(|n| n.tag_name().name() == "fills") {
        for fill in fills_node.children().filter(|n| n.tag_name().name() == "fill") {
            let mut col = None;
            if let Some(pf) = fill.children().find(|c| c.tag_name().name() == "patternFill") {
                if pf.attribute("patternType") == Some("solid") {
                    if let Some(fg) = pf.children().find(|c| c.tag_name().name() == "fgColor") {
                        col = resolve_ooxml_color(fg, theme_colors);
                    }
                }
            }
            fills.push(col);
        }
    }

    // Borders
    let mut borders: Vec<CellBorders> = Vec::new();
    if let Some(borders_node) = doc.descendants().find(|n| n.tag_name().name() == "borders") {
        for b in borders_node.children().filter(|n| n.tag_name().name() == "border") {
            let parse_side = |tag: &str| -> BorderSide {
                let Some(side) = b.children().find(|c| c.tag_name().name() == tag) else {
                    return BorderSide::default();
                };
                let style = parse_border_style(side.attribute("style"));
                let color = side
                    .children()
                    .find(|c| c.tag_name().name() == "color")
                    .and_then(|c| resolve_ooxml_color(c, theme_colors))
                    .unwrap_or([0, 0, 0, 255]);
                BorderSide { style, color }
            };
            borders.push(CellBorders {
                left: parse_side("left"),
                right: parse_side("right"),
                top: parse_side("top"),
                bottom: parse_side("bottom"),
            });
        }
    }

    // cellXfs
    let mut xfs: Vec<CellStyle> = Vec::new();
    if let Some(xfs_node) = doc.descendants().find(|n| n.tag_name().name() == "cellXfs") {
        for xf in xfs_node.children().filter(|n| n.tag_name().name() == "xf") {
            let mut st = CellStyle::default();
            if let Some(fid) = xf.attribute("fontId").and_then(|v| v.parse::<usize>().ok()) {
                if let Some(f) = fonts.get(fid) {
                    st.bold = f.bold;
                    st.italic = f.italic;
                    st.font_size = f.size;
                    st.text_color = f.color;
                }
            }
            if let Some(fill_id) = xf.attribute("fillId").and_then(|v| v.parse::<usize>().ok()) {
                if let Some(&col) = fills.get(fill_id) {
                    st.fill = col;
                }
            }
            if let Some(bid) = xf.attribute("borderId").and_then(|v| v.parse::<usize>().ok()) {
                if let Some(&bd) = borders.get(bid) {
                    st.borders = bd;
                }
            }
            if let Some(al) = xf.children().find(|c| c.tag_name().name() == "alignment") {
                st.h_align = match al.attribute("horizontal") {
                    Some("left") => HAlign::Left,
                    Some("right") => HAlign::Right,
                    _ => HAlign::Center,
                };
                st.v_align = match al.attribute("vertical") {
                    Some("top") => VAlign::Top,
                    Some("bottom") => VAlign::Bottom,
                    _ => VAlign::Center,
                };
                if let Some(wt) = al.attribute("wrapText") {
                    st.wrap_text = wt == "1" || wt == "true";
                }
            }
            xfs.push(st);
        }
    }
    xfs
}

fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let mut col: usize = 0;
    let mut row_start = 0;
    for (i, b) in r.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
            row_start = i + 1;
        } else {
            break;
        }
    }
    if col == 0 || row_start >= r.len() {
        return None;
    }
    let row: usize = r[row_start..].parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((row - 1, col - 1))
}

fn parse_worksheet(
    name: &str,
    xml: &str,
    shared_strings: &[String],
    styles: &[CellStyle],
) -> Result<SheetData, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("Lỗi XML worksheet: {e}"))?;

    // Parse column widths
    let mut col_width_map: HashMap<usize, f32> = HashMap::new();
    for col in doc.descendants().filter(|n| n.tag_name().name() == "col") {
        let min = col.attribute("min").and_then(|v| v.parse::<usize>().ok());
        let max = col.attribute("max").and_then(|v| v.parse::<usize>().ok());
        let width = col.attribute("width").and_then(|v| v.parse::<f32>().ok());
        if let (Some(mn), Some(mx), Some(w)) = (min, max, width) {
            for c in mn..=mx.min(mn + 50) {
                col_width_map.insert(c - 1, w);
            }
        }
    }

    // Parse merges
    let mut merges = Vec::new();
    for m in doc.descendants().filter(|n| n.tag_name().name() == "mergeCell") {
        if let Some(ref_str) = m.attribute("ref") {
            if let Some((a, b)) = ref_str.split_once(':') {
                if let (Some((r1, c1)), Some((r2, c2))) = (parse_cell_ref(a), parse_cell_ref(b)) {
                    merges.push(MergeRange {
                        r1: r1.min(r2),
                        c1: c1.min(c2),
                        r2: r1.max(r2),
                        c2: c1.max(c2),
                    });
                }
            }
        }
    }

    // Parse raw cells & row heights
    let mut raw_cells: HashMap<(usize, usize), CellData> = HashMap::new();
    let mut raw_row_heights: HashMap<usize, f32> = HashMap::new();
    let mut max_r: usize = 0;
    let mut max_c: usize = 0;

    if let Some(sheet_data) = doc.descendants().find(|n| n.tag_name().name() == "sheetData") {
        for row_node in sheet_data.children().filter(|n| n.tag_name().name() == "row") {
            let row_idx = row_node
                .attribute("r")
                .and_then(|v| v.parse::<usize>().ok())
                .map(|r| r.saturating_sub(1));
            if let (Some(ri), Some(ht)) = (
                row_idx,
                row_node.attribute("ht").and_then(|v| v.parse::<f32>().ok()),
            ) {
                raw_row_heights.insert(ri, ht);
            }
            for c_node in row_node.children().filter(|n| n.tag_name().name() == "c") {
                let Some(ref_str) = c_node.attribute("r") else {
                    continue;
                };
                let Some((r, c)) = parse_cell_ref(ref_str) else {
                    continue;
                };
                let style = c_node
                    .attribute("s")
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|idx| styles.get(idx))
                    .cloned()
                    .unwrap_or_default();

                let cell_type = c_node.attribute("t").unwrap_or("");
                let text = match cell_type {
                    "s" => c_node
                        .children()
                        .find(|n| n.tag_name().name() == "v")
                        .and_then(|v| v.text())
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .and_then(|idx| shared_strings.get(idx))
                        .cloned()
                        .unwrap_or_default(),
                    "inlineStr" => {
                        let mut s = String::new();
                        for t in c_node.descendants().filter(|n| n.tag_name().name() == "t") {
                            if let Some(txt) = t.text() {
                                s.push_str(txt);
                            }
                        }
                        s
                    }
                    "b" => c_node
                        .children()
                        .find(|n| n.tag_name().name() == "v")
                        .and_then(|v| v.text())
                        .map(|v| if v.trim() == "1" { "TRUE" } else { "FALSE" }.to_string())
                        .unwrap_or_default(),
                    _ => c_node
                        .children()
                        .find(|n| n.tag_name().name() == "v")
                        .and_then(|v| v.text())
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                };

                let has_visible_border = style.borders.left.style != BorderStyle::None
                    || style.borders.right.style != BorderStyle::None
                    || style.borders.top.style != BorderStyle::None
                    || style.borders.bottom.style != BorderStyle::None;
                let meaningful = !text.trim().is_empty() || style.fill.is_some() || has_visible_border;
                if meaningful {
                    if r + 1 > max_r {
                        max_r = r + 1;
                    }
                    if c + 1 > max_c {
                        max_c = c + 1;
                    }
                }
                raw_cells.insert((r, c), CellData { text, style });
            }
        }
    }

    for m in &merges {
        if m.r2 + 1 > max_r {
            max_r = m.r2 + 1;
        }
        if m.c2 + 1 > max_c {
            max_c = m.c2 + 1;
        }
    }

    // Trim completely blank trailing rows/cols (rows with no text and no fill)
    while max_r > 1 {
        let r = max_r - 1;
        let has_content = (0..max_c).any(|c| {
            raw_cells
                .get(&(r, c))
                .map(|cell| !cell.text.trim().is_empty() || cell.style.fill.is_some())
                .unwrap_or(false)
        }) || merges.iter().any(|m| r >= m.r1 && r <= m.r2);
        if has_content {
            break;
        }
        max_r -= 1;
    }
    while max_c > 1 {
        let c = max_c - 1;
        let has_content = (0..max_r).any(|r| {
            raw_cells
                .get(&(r, c))
                .map(|cell| !cell.text.trim().is_empty() || cell.style.fill.is_some())
                .unwrap_or(false)
        }) || merges.iter().any(|m| c >= m.c1 && c <= m.c2);
        if has_content {
            break;
        }
        max_c -= 1;
    }

    let rows = max_r.max(1);
    let cols = max_c.max(1);

    let mut cells = vec![
        vec![
            CellData {
                text: String::new(),
                style: CellStyle::default()
            };
            cols
        ];
        rows
    ];
    for r in 0..rows {
        for c in 0..cols {
            if let Some(cd) = raw_cells.remove(&(r, c)) {
                cells[r][c] = cd;
            }
        }
    }

    // Default column widths converted from Excel character units -> crisp ~1750px canvas scale
    // Excel width ~15.33 chars -> ~235px; width ~9 chars -> ~135px; width ~13.33 chars -> ~205px
    let mut default_col_widths = Vec::with_capacity(cols);
    for c in 0..cols {
        let excel_w = col_width_map.get(&c).copied().unwrap_or(14.0);
        let px = (excel_w * 15.0).clamp(60.0, 600.0).round();
        default_col_widths.push(px);
    }

    let mut row_heights_pt = Vec::with_capacity(rows);
    let mut is_empty_row = Vec::with_capacity(rows);
    for r in 0..rows {
        row_heights_pt.push(raw_row_heights.get(&r).copied());
        let has_any = (0..cols).any(|c| {
            let cell = &cells[r][c];
            !cell.text.trim().is_empty() || cell.style.fill.is_some()
        }) || merges.iter().any(|m| r >= m.r1 && r <= m.r2);
        is_empty_row.push(!has_any);
    }

    Ok(SheetData {
        name: name.to_string(),
        rows,
        cols,
        cells,
        merges,
        default_col_widths,
        row_heights_pt,
        is_empty_row,
    })
}
