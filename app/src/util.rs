//! Small unit/format helpers shared by the UI.

use cprint_doc::{CodeObject, ModuleGrid, PackedRaster};
use cprint_render::{code_grid as render_code_grid, GrayImage, RenderError};

/// Module grid for the code's current symbology and settings. Returning the
/// grid, not a single side, keeps rectangular DataMatrix honest everywhere.
pub fn code_grid(code: &CodeObject, bytes: &[u8]) -> Result<ModuleGrid, RenderError> {
    render_code_grid(
        code.symbology,
        bytes,
        code.qr_ec_level,
        code.micro_qr_version,
        code.data_matrix_symbol,
    )
}

/// Largest whole-dot module size that keeps both axes under the renderer's
/// technical raster cap. `units_x/y` already include the quiet zone. The
/// paper size is deliberately absent: printing outside it is allowed.
pub fn max_code_module_dots(units_x: u32, units_y: u32, cap: u32) -> u32 {
    (cap / units_x.max(units_y).max(1)).clamp(1, cap)
}

/// Input usage and how many more characters of each class still fit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeUsage {
    pub chars: usize,
    pub utf8_bytes: usize,
    /// Additional characters that fit, per class: digits, ASCII, Cyrillic.
    pub remaining: Option<[usize; 3]>,
}

/// Capacity signature of the current draft and encoding settings. The panel
/// caches the (expensive) capacity probes by this value.
pub fn code_usage_signature(code: &CodeObject, bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    code.symbology.hash(&mut hasher);
    code.qr_ec_level.hash(&mut hasher);
    code.micro_qr_version.hash(&mut hasher);
    code.data_matrix_symbol.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Counts the current payload and probes how many extra characters of each
/// class still encode. Probing the real encoder is the only honest way: digit
/// runs, ASCII and Cyrillic take different amounts of space in every symbology.
pub fn code_usage(code: &CodeObject, bytes: &[u8]) -> CodeUsage {
    let chars = std::str::from_utf8(bytes)
        .map(|text| text.chars().count())
        .unwrap_or(bytes.len());
    let remaining = code_grid(code, bytes).ok().map(|_| {
        [
            max_extra_chars(code, bytes, b"0"),
            max_extra_chars(code, bytes, b"A"),
            max_extra_chars(code, bytes, "\u{0416}".as_bytes()),
        ]
    });
    CodeUsage {
        chars,
        utf8_bytes: bytes.len(),
        remaining,
    }
}

fn max_extra_chars(code: &CodeObject, base: &[u8], suffix: &[u8]) -> usize {
    let fits = |count: usize| {
        let mut probe = base.to_vec();
        probe.reserve(count.saturating_mul(suffix.len()));
        for _ in 0..count {
            probe.extend_from_slice(suffix);
        }
        code_grid(code, &probe).is_ok()
    };
    // Doubling finds the upper bound cheaply; symbols top out well below 10k
    // characters even in the densest mode.
    let mut low = 0usize;
    let mut high = 1usize;
    while high <= 10_000 && fits(high) {
        low = high;
        high = high.saturating_mul(2);
    }
    while low + 1 < high {
        let mid = (low + high) / 2;
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}
use egui::{ColorImage, TextureHandle, TextureOptions};

/// Numeric field that accepts both `.` and `,` as the decimal separator.
///
/// egui's default parser only understands `.`, so typing `12,5` on a Russian
/// keyboard silently dropped the fractional part. The parser keeps egui's
/// tolerance for spaces and the typographic minus (U+2212).
pub fn number_drag<'a, N: egui::emath::Numeric>(value: &'a mut N) -> egui::DragValue<'a> {
    egui::DragValue::new(value).custom_parser(parse_localized_number)
}

fn parse_localized_number(text: &str) -> Option<f64> {
    let normalized: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            '\u{2212}' => '-',
            other => other,
        })
        .collect();
    normalized.parse().ok()
}

pub fn dots_per_mm(dpi: f32) -> f32 {
    if dpi > 1.0 {
        dpi / 25.4
    } else {
        8.0
    }
}

pub fn dots_to_mm(dots: f32, dpi: f32) -> f32 {
    dots / dots_per_mm(dpi)
}

pub fn mm_to_dots(mm: f32, dpi: f32) -> f32 {
    mm * dots_per_mm(dpi)
}

pub fn format_mm(dots: f32, dpi: f32) -> String {
    format!("{:.1} мм", dots_to_mm(dots, dpi))
}

pub fn format_px(dots: f32) -> String {
    format!("{:.0} px", dots)
}

/// Thumbnail size for the Ctrl+P dialog.
///
/// Fitting both axes preserves the page aspect. A very long label would then
/// collapse to a few pixels wide, so for those the caller fits the width and
/// scrolls vertically instead — never stretches one axis.
pub fn preview_thumbnail(native: egui::Vec2) -> (egui::Vec2, bool) {
    let fit = (320.0 / native.x.max(1.0))
        .min(220.0 / native.y.max(1.0))
        .min(1.0);
    let fitted = native * fit;
    if fitted.x < 40.0 && native.y > 220.0 {
        let width_scale = (320.0 / native.x.max(1.0)).min(1.0);
        (native * width_scale, true)
    } else {
        (fitted, false)
    }
}

/// UV rect of the paper strip inside the packed preview texture, which spans
/// the whole print head. `None` for a malformed geometry.
pub fn paper_uv(head: u32, offset: u32, width: u32) -> Option<egui::Rect> {
    if head == 0 || width == 0 || offset >= head {
        return None;
    }
    let width = width.min(head - offset);
    Some(egui::Rect::from_min_max(
        egui::pos2(offset as f32 / head as f32, 0.0),
        egui::pos2((offset + width) as f32 / head as f32, 1.0),
    ))
}

/// Geometry of the Ctrl+P preview: display size, paper-strip UV and whether
/// the caller should scroll vertically.
///
/// The texture spans the print head and may hold two stagger subrows per row,
/// so the display aspect must come from the physical page, never from
/// `texture.size()`. `None` means the cached texture describes a different
/// page: the dialog must show a placeholder instead of stretching it.
pub fn print_preview(
    rendered_geometry: Option<(u32, u32, u32)>,
    rendered_height: u32,
    head: u32,
    paper_width: u32,
    paper_offset: u32,
    canvas_height: u32,
) -> Option<(egui::Vec2, egui::Rect, bool)> {
    let (rendered_head, rendered_offset, rendered_width) = rendered_geometry?;
    if rendered_head != head
        || rendered_offset != paper_offset
        || rendered_width != paper_width
        || rendered_height != canvas_height
        || rendered_height == 0
    {
        return None;
    }
    let uv = paper_uv(rendered_head, rendered_offset, rendered_width)?;
    let visible_width = rendered_width.min(rendered_head - rendered_offset);
    let (display, scroll) =
        preview_thumbnail(egui::vec2(visible_width as f32, rendered_height as f32));
    Some((display, uv, scroll))
}

pub fn tape_length_mm(rows: u32, dpi: f32) -> f32 {
    dots_to_mm(rows as f32, dpi)
}

/// Maps physical job progress back to design rows, so a feed-corrected job
/// still reports the physical length of the page (design rows × nominal pitch).
pub fn progress_design_rows(design_rows: u32, sent: u32, total: u32) -> u32 {
    if total == 0 {
        0
    } else {
        (design_rows as f32 * sent as f32 / total as f32).round() as u32
    }
}

pub fn family_key(style: cprint_doc::FontStyle) -> &'static str {
    match style {
        cprint_doc::FontStyle::Regular => "regular",
        cprint_doc::FontStyle::Bold => "bold",
        cprint_doc::FontStyle::Italic => "italic",
        cprint_doc::FontStyle::BoldItalic => "bold_italic",
    }
}

/// Uploads a grayscale canvas as an egui texture, downscaling (nearest) when
/// it would exceed the GPU texture limit. Returns the handle plus the applied
/// downscale step (1 = full resolution).
pub fn upload_gray(
    ctx: &egui::Context,
    name: impl Into<String>,
    img: &GrayImage,
    max_side: usize,
) -> (TextureHandle, u32) {
    let w = img.width.max(1) as usize;
    let h = img.height.max(1) as usize;
    let mut step = 1usize;
    while (w / step).max(1) > max_side || (h / step).max(1) > max_side {
        step += 1;
    }
    let out_w = (w / step).max(1);
    let out_h = (h / step).max(1);
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for y in 0..out_h {
        let sy = (y * step).min(h - 1);
        for x in 0..out_w {
            let sx = (x * step).min(w - 1);
            let v = img.data[sy * w + sx];
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let color = ColorImage::from_rgba_unmultiplied([out_w, out_h], &rgba);
    let tex = ctx.load_texture(name, color, TextureOptions::NEAREST);
    (tex, step as u32)
}

/// Uploads the packed 1-bit raster as black/white pixels (print preview).
pub fn upload_packed(
    ctx: &egui::Context,
    name: impl Into<String>,
    raster: &PackedRaster,
    max_side: usize,
) -> (TextureHandle, u32) {
    let w = raster.width_dots() as usize;
    let h = raster.height_rows as usize;
    let mut step = 1usize;
    while (w / step).max(1) > max_side || (h / step).max(1) > max_side {
        step += 1;
    }
    let out_w = (w / step).max(1);
    let out_h = (h / step).max(1);
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for y in 0..out_h {
        // The packed raster is stored rotated 180° for the printer; un-rotate
        // it for the WYSIWYG preview.
        let ly = (y * step).min(h - 1);
        let py = h - 1 - ly;
        let row = raster.row(py);
        for x in 0..out_w {
            let lx = (x * step).min(w - 1);
            let px = w - 1 - lx;
            let byte = row[px / 8];
            let bit = (byte >> (7 - (px % 8))) & 1;
            let v = if bit == 1 { 0 } else { 255 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let color = ColorImage::from_rgba_unmultiplied([out_w, out_h], &rgba);
    let tex = ctx.load_texture(name, color, TextureOptions::NEAREST);
    (tex, step as u32)
}

/// Decodes image bytes just to get dimensions.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::load_from_memory(bytes)
        .ok()
        .map(|img| (img.width(), img.height()))
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_cap_uses_only_the_technical_raster_limit() {
        let cap = cprint_render::MAX_CODE_SIDE_DOTS;
        // 12 square modules + two quiet modules: 4096 / 14 = 292.
        assert_eq!(max_code_module_dots(14, 14, cap), 292);
        // Rect16x48 with 8 quiet modules: the longer 64-unit axis wins.
        assert_eq!(max_code_module_dots(64, 32, cap), 64);
        assert_eq!(max_code_module_dots(5000, 1, cap), 1);
        assert_eq!(max_code_module_dots(0, 0, cap), cap);
    }

    #[test]
    fn preview_thumbnail_never_stretches_the_page() {
        // Normal 48 mm page: fit into 320×220 without scrolling.
        let (size, scroll) = preview_thumbnail(egui::vec2(384.0, 960.0));
        assert!(!scroll);
        assert!((size.x / size.y - 384.0 / 960.0).abs() < 1e-4);
        // A two-metre label: fit the width and scroll, keeping the aspect.
        let (size, scroll) = preview_thumbnail(egui::vec2(384.0, 15984.0));
        assert!(scroll);
        assert!((size.x - 320.0).abs() < 1e-3);
        assert!((size.x / size.y - 384.0 / 15984.0).abs() < 1e-5);
        // Wide, short pages are not forced into the scroll branch.
        let (_, scroll) = preview_thumbnail(egui::vec2(1280.0, 64.0));
        assert!(!scroll);
    }

    #[test]
    fn print_preview_uses_the_physical_page_and_crops_the_head_margins() {
        // 384-dot head, 256-dot paper starting at 64: the UV must select only
        // the paper strip, and the 256×960 page keeps its aspect.
        let (display, uv, scroll) =
            print_preview(Some((384, 64, 256)), 960, 384, 256, 64, 960).unwrap();
        assert!(!scroll);
        assert!((uv.min.x - 64.0 / 384.0).abs() < 1e-6);
        assert!((uv.max.x - 320.0 / 384.0).abs() < 1e-6);
        assert!((display.x / display.y - 256.0 / 960.0).abs() < 1e-4);
        // A stale texture (old page length, paper shift or head) is rejected
        // instead of being stretched to the new page.
        assert!(print_preview(Some((384, 64, 256)), 960, 384, 256, 64, 300).is_none());
        assert!(print_preview(Some((384, 0, 256)), 960, 384, 256, 64, 960).is_none());
        assert!(print_preview(None, 960, 384, 256, 64, 960).is_none());
        // The paper strip never extends past the head.
        assert!(paper_uv(384, 320, 100).unwrap().max.x <= 1.0);
        assert!(paper_uv(384, 384, 10).is_none());
    }

    #[test]
    fn code_usage_counts_utf8_and_probes_per_class() {
        let code = CodeObject {
            input: "Привет".into(),
            ..CodeObject::default()
        };
        let bytes = code.resolve().unwrap();
        let usage = code_usage(&code, &bytes);
        assert_eq!(usage.chars, 6);
        assert_eq!(usage.utf8_bytes, 12);
        let [digits, latin, cyrillic] = usage.remaining.expect("valid DataMatrix");
        assert!(digits >= latin, "digit pairs are denser than ASCII");
        assert!(latin >= cyrillic, "Cyrillic costs two UTF-8 bytes");
        assert!(digits > 6);

        let signature = code_usage_signature(&code, &bytes);
        assert_eq!(signature, code_usage_signature(&code, &bytes));
        let mut other = code.clone();
        other.symbology = cprint_doc::CodeSymbology::Qr;
        assert_ne!(signature, code_usage_signature(&other, &bytes));
    }

    #[test]
    fn localized_number_parser_accepts_comma_and_dot() {
        assert_eq!(parse_localized_number("12,5"), Some(12.5));
        assert_eq!(parse_localized_number("12.5"), Some(12.5));
        assert_eq!(parse_localized_number(" 1 234,25 "), Some(1234.25));
        assert_eq!(parse_localized_number("\u{2212}3,5"), Some(-3.5));
        assert_eq!(parse_localized_number("12,5,1"), None);
        assert_eq!(parse_localized_number(""), None);
    }

    #[test]
    fn progress_maps_physical_rows_back_to_design_rows() {
        assert_eq!(progress_design_rows(1000, 0, 1040), 0);
        assert_eq!(progress_design_rows(1000, 520, 1040), 500);
        assert_eq!(progress_design_rows(1000, 1040, 1040), 1000);
        assert_eq!(progress_design_rows(1000, 10, 0), 0);
    }
}
