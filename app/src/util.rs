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
