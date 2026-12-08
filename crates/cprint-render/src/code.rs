//! Machine-readable codes as crisp grayscale rasters.
//!
//! `datamatrix`, `qrcode` and `pdf417` produce grids from raw bytes. All are
//! converted into one private `cols × rows` module bitmap, then expanded into
//! blocks of printer dots plus a quiet zone. Values are strictly 0/255:
//! preview antialiasing, dithering and tonal effects must never touch a code.
//! Code 128 is rendered as a one-dimensional module row; Aztec uses the same
//! two-dimensional pipeline as the matrix symbologies.

use barcodes::common::traits::BarcodeEncoder;
use barcodes::common::types::Encoded;
use barcodes::linear::code128::Code128;
use barcodes::twod::aztec::Aztec;
use cprint_doc::{CodeSymbology, DataMatrixSymbol, MicroQrVersion, ModuleGrid, QrEcLevel};
use datamatrix::{DataMatrix, SymbolList, SymbolSize};
use pdf417::{pdf417_height, pdf417_width, MicroPDF417, PDF417Encoder, PDF417};
use qrcode::{bits::Bits, EcLevel, QrCode, Version};
use qrcode_generator::micro::{
    Encoder as MicroEncoder, ErrorCorrection as MicroEc, Version as MicroVersionCode,
};

use crate::error::RenderError;
use crate::gray::GrayImage;

/// Absolute technical upper bound on a code raster side in printer dots.
/// This protects allocation (`GrayImage::new_white` has no overflow guard);
/// it is NOT the head width or the paper height. A code may be printed
/// partly outside the paper and will be clipped by the render pipeline.
pub const MAX_CODE_SIDE_DOTS: u32 = 4096;

/// White margin around a symbol. Matrix standards ask for at least four
/// modules, Code 128 asks for ten; ten is the editor's documented maximum.
pub const MAX_QUIET_ZONE_MODULES: u32 = 10;

/// Display height of a Code 128 bar in modules (the encoder's recommendation).
const CODE128_BAR_ROWS: u32 = 50;

/// Module grid, row-major. `true` is a dark (ink) module.
struct ModuleBitmap {
    cols: u32,
    rows: u32,
    dark: Vec<bool>,
}

impl ModuleBitmap {
    fn new(cols: usize, rows: usize, dark: Vec<bool>) -> Result<Self, RenderError> {
        let len = cols
            .checked_mul(rows)
            .ok_or_else(|| RenderError::BadParams("переполнение матрицы кода".into()))?;
        if cols == 0 || rows == 0 || dark.len() != len {
            return Err(RenderError::BadParams("неверная матрица кода".into()));
        }
        Ok(Self {
            cols: cols as u32,
            rows: rows as u32,
            dark,
        })
    }

    fn grid(&self) -> ModuleGrid {
        ModuleGrid {
            cols: self.cols,
            rows: self.rows,
        }
    }
}

fn qr_ec(level: QrEcLevel) -> EcLevel {
    match level {
        QrEcLevel::L => EcLevel::L,
        QrEcLevel::M => EcLevel::M,
        QrEcLevel::Q => EcLevel::Q,
        QrEcLevel::H => EcLevel::H,
    }
}

fn from_qr(code: &QrCode) -> Result<ModuleBitmap, RenderError> {
    let width = code.width();
    let dark = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect();
    ModuleBitmap::new(width, width, dark)
}

/// ISO 16022 ECC-200 shapes offered by the editor. DMRE extensions from
/// ISO 21471 are deliberately excluded: many scanners do not read them.
fn data_matrix_symbol_list(symbol: DataMatrixSymbol) -> SymbolList {
    match symbol {
        DataMatrixSymbol::Square => SymbolList::default().enforce_square(),
        DataMatrixSymbol::Rect8x18 => SymbolList::with_whitelist([SymbolSize::Rect8x18]),
        DataMatrixSymbol::Rect8x32 => SymbolList::with_whitelist([SymbolSize::Rect8x32]),
        DataMatrixSymbol::Rect12x26 => SymbolList::with_whitelist([SymbolSize::Rect12x26]),
        DataMatrixSymbol::Rect12x36 => SymbolList::with_whitelist([SymbolSize::Rect12x36]),
        DataMatrixSymbol::Rect16x36 => SymbolList::with_whitelist([SymbolSize::Rect16x36]),
        DataMatrixSymbol::Rect16x48 => SymbolList::with_whitelist([SymbolSize::Rect16x48]),
    }
}

fn data_matrix_bitmap(bytes: &[u8], symbol: DataMatrixSymbol) -> Result<ModuleBitmap, RenderError> {
    if bytes.is_empty() {
        return Err(RenderError::BadParams("пустые данные кода".into()));
    }
    let code = DataMatrix::encode(bytes, data_matrix_symbol_list(symbol))
        .map_err(|e| RenderError::Code(format!("DataMatrix: {e:?}")))?;
    let bitmap = code.bitmap();
    if bitmap.width() == 0 || bitmap.height() == 0 {
        return Err(RenderError::BadParams("пустая матрица DataMatrix".into()));
    }
    ModuleBitmap::new(bitmap.width(), bitmap.height(), bitmap.bits().to_vec())
}

const MAX_PDF417_INPUT_BYTES: usize = 3000;

/// Smallest symbols first, then the layout closest to a 2.5:1 row/column
/// ratio. The encoder decides EC automatically; no extra document fields.
fn pdf417_layouts() -> &'static [(usize, u8, u8)] {
    use std::sync::OnceLock;
    static LAYOUTS: OnceLock<Vec<(usize, u8, u8)>> = OnceLock::new();
    LAYOUTS.get_or_init(|| {
        let mut layouts = Vec::new();
        for cols in 1..=30u8 {
            for rows in 3..=90u8 {
                layouts.push((rows as usize * cols as usize, rows, cols));
            }
        }
        layouts.sort_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| {
                let pa = (a.1 as f32 / a.2 as f32 - 2.5).abs();
                let pb = (b.1 as f32 / b.2 as f32 - 2.5).abs();
                pa.total_cmp(&pb)
            })
        });
        layouts
    })
}

fn check_pdf417_input(bytes: &[u8]) -> Result<(), RenderError> {
    if bytes.is_empty() {
        return Err(RenderError::BadParams("пустые данные кода".into()));
    }
    if std::str::from_utf8(bytes).is_err() {
        return Err(RenderError::Code(
            "PDF417 требует UTF-8: HEX/base64 с произвольными байтами не поддерживаются".into(),
        ));
    }
    if bytes.len() > MAX_PDF417_INPUT_BYTES {
        return Err(RenderError::Code("PDF417: данные слишком длинные".into()));
    }
    Ok(())
}

fn pdf417_bitmap(bytes: &[u8]) -> Result<ModuleBitmap, RenderError> {
    check_pdf417_input(bytes)?;
    let mut probe = vec![0u16; MAX_PDF417_INPUT_BYTES];
    let used = PDF417Encoder::new(&mut probe, false)
        .append_bytes(bytes)
        .count();
    for &(total, rows, cols) in pdf417_layouts() {
        if total < used {
            continue;
        }
        let mut codewords = vec![0u16; total];
        let encoder = PDF417Encoder::new(&mut codewords, false).append_bytes(bytes);
        let Some((level, sealed)) = encoder.fit_seal() else {
            continue;
        };
        let width = pdf417_width!(cols);
        let height = pdf417_height!(rows, 3);
        let mut dark = vec![false; width * height];
        PDF417::new(sealed, rows, cols, level)
            .scaled((1, 3))
            .render(&mut dark[..]);
        return ModuleBitmap::new(width, height, dark);
    }
    Err(RenderError::Code(
        "PDF417: данные не помещаются в символ".into(),
    ))
}

fn micro_pdf417_bitmap(bytes: &[u8]) -> Result<ModuleBitmap, RenderError> {
    check_pdf417_input(bytes)?;
    let mut probe = vec![0u16; MAX_PDF417_INPUT_BYTES];
    let used = PDF417Encoder::new(&mut probe, true)
        .append_bytes(bytes)
        .count();
    let variant = pdf417::find_variant(used)
        .ok_or_else(|| RenderError::Code("Микро-PDF417: данные не помещаются".into()))?;
    let (rows, cols) = pdf417::variant_dim(variant);
    let mut codewords = vec![0u16; rows as usize * cols as usize];
    let sealed = PDF417Encoder::new(&mut codewords, true)
        .append_bytes(bytes)
        .seal(variant);
    let symbol = MicroPDF417::new(sealed, variant);
    // The renderer writes start/side patterns and 17-module codewords, not
    // one pixel per data column. `cols()` counts codeword columns.
    let columns = symbol.cols() as usize;
    // The centre pattern is ten modules wide, not one: variants with three
    // or more data columns need the extra nine modules in every row.
    let bits_per_row = 21 + 17 * columns + if columns > 2 { 10 } else { 0 };
    let (scale_x, scale_y) = symbol.scale();
    let width = bits_per_row * scale_x as usize;
    let height = symbol.rows() as usize * scale_y as usize;
    let mut dark = vec![false; width * height];
    symbol.render(&mut dark[..]);
    ModuleBitmap::new(width, height, dark)
}

fn qr_bitmap(bytes: &[u8], level: QrEcLevel) -> Result<ModuleBitmap, RenderError> {
    if bytes.is_empty() {
        return Err(RenderError::BadParams("пустые данные кода".into()));
    }
    let ec = qr_ec(level);
    let mut last_error = None;
    // Byte mode keeps the payload byte-for-byte: the high-level constructors
    // would re-segment it and could change what a scanner reads back.
    for version in 1..=40 {
        let mut bits = Bits::new(Version::Normal(version));
        if let Err(e) = bits.push_byte_data(bytes) {
            last_error = Some(e);
            continue;
        }
        if let Err(e) = bits.push_terminator(ec) {
            last_error = Some(e);
            continue;
        }
        match QrCode::with_bits(bits, ec) {
            Ok(code) => return from_qr(&code),
            Err(e) => last_error = Some(e),
        }
    }
    Err(RenderError::Code(format!(
        "QR: данные не помещаются ({last_error:?})"
    )))
}

fn micro_qr_bitmap(
    bytes: &[u8],
    requested: MicroQrVersion,
    level: QrEcLevel,
) -> Result<ModuleBitmap, RenderError> {
    if bytes.is_empty() {
        return Err(RenderError::BadParams("пустые данные кода".into()));
    }
    if level == QrEcLevel::H {
        return Err(RenderError::Code("H недоступен для микро-QR".into()));
    }
    // `qrcode` cannot encode byte mode into Micro QR; this encoder can, and
    // optimizes numeric/alphanumeric/byte segments per version.
    let ec = match (requested, level) {
        (MicroQrVersion::M1, _) => MicroEc::DetectionOnly,
        (_, QrEcLevel::L) => MicroEc::Low,
        (_, QrEcLevel::M) => MicroEc::Medium,
        (_, QrEcLevel::Q) => MicroEc::Quartile,
        (_, QrEcLevel::H) => unreachable!(),
    };
    // The library would otherwise silently upgrade L → M/Q, which would not
    // match the level shown in the properties panel.
    let mut encoder = MicroEncoder::new(ec).boost_error_correction(false);
    if let Some(version) = requested.number() {
        let version = match version {
            1 => MicroVersionCode::M1,
            2 => MicroVersionCode::M2,
            3 => MicroVersionCode::M3,
            _ => MicroVersionCode::M4,
        };
        encoder = encoder.version(version);
    }
    let symbol = encoder
        .encode_bytes(bytes)
        .map_err(|e| RenderError::Code(format!("микро-QR: {e:?}")))?;
    ModuleBitmap::new(symbol.width(), symbol.width(), symbol.modules().to_vec())
}

fn bitmap_for(
    symbology: CodeSymbology,
    bytes: &[u8],
    level: QrEcLevel,
    micro_version: MicroQrVersion,
    data_matrix_symbol: DataMatrixSymbol,
) -> Result<ModuleBitmap, RenderError> {
    match symbology {
        CodeSymbology::DataMatrix => data_matrix_bitmap(bytes, data_matrix_symbol),
        CodeSymbology::Qr => qr_bitmap(bytes, level),
        CodeSymbology::MicroQr => micro_qr_bitmap(bytes, micro_version, level),
        CodeSymbology::Pdf417 => pdf417_bitmap(bytes),
        CodeSymbology::MicroPdf417 => micro_pdf417_bitmap(bytes),
        CodeSymbology::Code128 => code128_bitmap(bytes),
        CodeSymbology::Aztec => aztec_bitmap(bytes),
    }
}

/// Code 128 is one row of modules stretched to a readable bar height. The
/// quiet zone is applied horizontally only by [`rasterize_code_rect`].
fn code128_bitmap(bytes: &[u8]) -> Result<ModuleBitmap, RenderError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| RenderError::Code("Code 128: данные должны быть в ASCII".into()))?;
    if text.is_empty() {
        return Err(RenderError::Code("Code 128: нет данных".into()));
    }
    if !text.is_ascii() {
        return Err(RenderError::Code(
            "Code 128: поддерживается только ASCII".into(),
        ));
    }
    // Worst case is 11 modules per input byte plus start/check/stop and the
    // encoder's internal limit is 512 data bytes.
    let mut buf = vec![false; 8192];
    let encoded = Code128::encode_into(text, &mut buf)
        .map_err(|err| RenderError::Code(format!("Code 128: {err}")))?;
    let Encoded::Linear { len, .. } = encoded else {
        return Err(RenderError::Code("Code 128: кодировщик вернул 2D".into()));
    };
    let mut dark = Vec::with_capacity(len * CODE128_BAR_ROWS as usize);
    for _ in 0..CODE128_BAR_ROWS {
        dark.extend_from_slice(&buf[..len]);
    }
    ModuleBitmap::new(len, CODE128_BAR_ROWS as usize, dark)
}

fn aztec_bitmap(bytes: &[u8]) -> Result<ModuleBitmap, RenderError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| RenderError::Code("Aztec: данные должны быть UTF-8".into()))?;
    if text.is_empty() {
        return Err(RenderError::Code("Aztec: нет данных".into()));
    }
    // The encoder supports up to 151×151 modules.
    let mut buf = vec![false; 151 * 151];
    let encoded = Aztec::encode_into(text, &mut buf)
        .map_err(|err| RenderError::Code(format!("Aztec: {err}")))?;
    let Encoded::Matrix { width, height } = encoded else {
        return Err(RenderError::Code("Aztec: кодировщик вернул 1D".into()));
    };
    ModuleBitmap::new(width, height, buf[..width * height].to_vec())
}

/// Module grid for the symbol encoded with these settings.
pub fn code_grid(
    symbology: CodeSymbology,
    bytes: &[u8],
    level: QrEcLevel,
    micro_version: MicroQrVersion,
    data_matrix_symbol: DataMatrixSymbol,
) -> Result<ModuleGrid, RenderError> {
    Ok(bitmap_for(symbology, bytes, level, micro_version, data_matrix_symbol)?.grid())
}

/// Square helper kept for QR, Micro QR and square-DataMatrix callers.
pub fn code_modules(
    symbology: CodeSymbology,
    bytes: &[u8],
    level: QrEcLevel,
    micro_version: MicroQrVersion,
) -> Result<u32, RenderError> {
    Ok(code_grid(
        symbology,
        bytes,
        level,
        micro_version,
        DataMatrixSymbol::Square,
    )?
    .cols)
}

/// Backwards-compatible helper used by the DataMatrix-only paths.
pub fn data_matrix_modules(bytes: &[u8]) -> Result<u32, RenderError> {
    code_modules(
        CodeSymbology::DataMatrix,
        bytes,
        QrEcLevel::M,
        MicroQrVersion::Auto,
    )
}

/// Expands a module grid into printer dots, including `quiet_zone_modules`
/// white modules on every side. The code is not limited by the head or the
/// page here: only allocation safety limits its size. Clipping happens later
/// in the shared render pipeline, as an advisory `ObjectClipped` warning.
fn rasterize_modules(
    bitmap: &ModuleBitmap,
    module_dots_x: u32,
    module_dots_y: u32,
    quiet_x_modules: u32,
    quiet_y_modules: u32,
) -> Result<GrayImage, RenderError> {
    if module_dots_x == 0 || module_dots_y == 0 {
        return Err(RenderError::BadParams(
            "модуль должен быть не менее 1 точки".into(),
        ));
    }
    if quiet_x_modules > MAX_QUIET_ZONE_MODULES || quiet_y_modules > MAX_QUIET_ZONE_MODULES {
        return Err(RenderError::BadParams(format!(
            "тихая зона более {MAX_QUIET_ZONE_MODULES} модулей"
        )));
    }
    let extra_x = quiet_x_modules
        .checked_mul(2)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в модулях".into()))?;
    let extra_y = quiet_y_modules
        .checked_mul(2)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в модулях".into()))?;
    let width_modules = bitmap
        .cols
        .checked_add(extra_x)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в модулях".into()))?;
    let height_modules = bitmap
        .rows
        .checked_add(extra_y)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в модулях".into()))?;
    let width_dots = width_modules
        .checked_mul(module_dots_x)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в точках".into()))?;
    let height_dots = height_modules
        .checked_mul(module_dots_y)
        .ok_or_else(|| RenderError::BadParams("переполнение стороны в точках".into()))?;
    if width_dots == 0 || height_dots == 0 || width_dots.max(height_dots) > MAX_CODE_SIDE_DOTS {
        return Err(RenderError::BadParams(format!(
            "размер кода {width_dots}×{height_dots} точек превышает технический предел растра {MAX_CODE_SIDE_DOTS}"
        )));
    }
    let stride = width_dots as usize;
    stride
        .checked_mul(height_dots as usize)
        .ok_or_else(|| RenderError::BadParams("переполнение буфера растра".into()))?;

    let mut img = GrayImage::new_white(width_dots, height_dots);
    let scale_x = module_dots_x as usize;
    let scale_y = module_dots_y as usize;
    let off_x = quiet_x_modules as usize * scale_x;
    let off_y = quiet_y_modules as usize * scale_y;
    for (i, &dark) in bitmap.dark.iter().enumerate() {
        if !dark {
            continue;
        }
        let mx = (i % bitmap.cols as usize) * scale_x + off_x;
        let my = (i / bitmap.cols as usize) * scale_y + off_y;
        for dy in 0..scale_y {
            let start = (my + dy) * stride + mx;
            img.data[start..start + scale_x].fill(0);
        }
    }
    Ok(img)
}

/// Encodes and rasterizes any supported symbology with the shared module grid.
pub fn rasterize_code_with_symbol(
    symbology: CodeSymbology,
    bytes: &[u8],
    module_dots: u32,
    quiet_zone_modules: u32,
    level: QrEcLevel,
    micro_version: MicroQrVersion,
    data_matrix_symbol: DataMatrixSymbol,
) -> Result<GrayImage, RenderError> {
    rasterize_code_rect(
        symbology,
        bytes,
        module_dots,
        module_dots,
        quiet_zone_modules,
        level,
        micro_version,
        data_matrix_symbol,
    )
}

/// Encodes and rasterizes a code whose modules may differ by axis.
#[allow(clippy::too_many_arguments)] // one extra axis over the square wrapper
pub fn rasterize_code_rect(
    symbology: CodeSymbology,
    bytes: &[u8],
    module_dots_x: u32,
    module_dots_y: u32,
    quiet_zone_modules: u32,
    level: QrEcLevel,
    micro_version: MicroQrVersion,
    data_matrix_symbol: DataMatrixSymbol,
) -> Result<GrayImage, RenderError> {
    let bitmap = bitmap_for(symbology, bytes, level, micro_version, data_matrix_symbol)?;
    // A 1D symbol needs the quiet zone beside the bars, not above and below.
    let quiet_y = if matches!(symbology, CodeSymbology::Code128) {
        0
    } else {
        quiet_zone_modules
    };
    rasterize_modules(
        &bitmap,
        module_dots_x,
        module_dots_y,
        quiet_zone_modules,
        quiet_y,
    )
}

/// Square-symbol wrapper kept for existing callers and frozen goldens.
pub fn rasterize_code(
    symbology: CodeSymbology,
    bytes: &[u8],
    module_dots: u32,
    quiet_zone_modules: u32,
    level: QrEcLevel,
    micro_version: MicroQrVersion,
) -> Result<GrayImage, RenderError> {
    rasterize_code_with_symbol(
        symbology,
        bytes,
        module_dots,
        quiet_zone_modules,
        level,
        micro_version,
        DataMatrixSymbol::Square,
    )
}

/// Backwards-compatible DataMatrix entry point used by tests and docs.
pub fn rasterize_data_matrix(
    bytes: &[u8],
    module_dots: u32,
    quiet_zone_modules: u32,
) -> Result<GrayImage, RenderError> {
    rasterize_code(
        CodeSymbology::DataMatrix,
        bytes,
        module_dots,
        quiet_zone_modules,
        QrEcLevel::M,
        MicroQrVersion::Auto,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_always_square_for_various_payload_lengths() {
        for len in [1, 8, 24, 64, 128, 256] {
            let bytes = vec![b'A'; len];
            let modules = data_matrix_modules(&bytes).unwrap();
            assert!(modules >= 10 && modules.is_multiple_of(2));
        }
        assert!(data_matrix_modules(&[]).is_err());
    }

    #[test]
    fn rectangular_modules_scale_each_axis_independently() {
        let bytes = b"HELLO";
        let grid = code_grid(
            CodeSymbology::DataMatrix,
            bytes,
            QrEcLevel::M,
            MicroQrVersion::Auto,
            DataMatrixSymbol::Square,
        )
        .unwrap();
        let (dot_x, dot_y, quiet) = (4u32, 2u32, 1u32);
        let img = rasterize_code_rect(
            CodeSymbology::DataMatrix,
            bytes,
            dot_x,
            dot_y,
            quiet,
            QrEcLevel::M,
            MicroQrVersion::Auto,
            DataMatrixSymbol::Square,
        )
        .unwrap();
        assert_eq!(
            (img.width, img.height),
            (
                (grid.cols + 2 * quiet) * dot_x,
                (grid.rows + 2 * quiet) * dot_y,
            )
        );
        assert!(img.data.iter().all(|v| *v == 0 || *v == 255));
    }

    #[test]
    fn raster_has_quiet_zone_and_uniform_module_blocks() {
        let bytes = b"HELLO";
        let modules = data_matrix_modules(bytes).unwrap();
        let dot = 3u32;
        let quiet = 2u32;
        let img = rasterize_data_matrix(bytes, dot, quiet).unwrap();
        let side = (modules + 2 * quiet) * dot;
        assert_eq!((img.width, img.height), (side, side));
        assert!(img.data.iter().all(|v| *v == 0 || *v == 255));

        let border = (quiet * dot) as usize;
        for y in 0..border {
            for x in 0..side as usize {
                assert_eq!(img.data[y * side as usize + x], 255);
                assert_eq!(img.data[x * side as usize + y], 255);
            }
        }
        let bitmap = data_matrix_bitmap(bytes, DataMatrixSymbol::Square).unwrap();
        for (my, row) in bitmap.dark.chunks(bitmap.cols as usize).enumerate() {
            for (mx, &dark) in row.iter().enumerate() {
                let x0 = (quiet as usize + mx) * dot as usize;
                let y0 = (quiet as usize + my) * dot as usize;
                let color = img.data[y0 * side as usize + x0];
                for dy in 0..dot as usize {
                    for dx in 0..dot as usize {
                        assert_eq!(
                            img.data[(y0 + dy) * side as usize + x0 + dx],
                            color,
                            "module {mx},{my} is not uniform"
                        );
                    }
                }
                assert_eq!(color, if dark { 0 } else { 255 });
            }
        }
    }

    #[test]
    fn raster_limits_are_technical_not_paper_size() {
        let bytes = b"HELLO";
        assert!(rasterize_data_matrix(bytes, 0, 1).is_err());
        assert!(rasterize_data_matrix(bytes, 3, MAX_QUIET_ZONE_MODULES + 1).is_err());
        assert!(rasterize_data_matrix(bytes, 1000, 1).is_err());
        assert!(rasterize_data_matrix(bytes, u32::MAX, 1).is_err());
        // 12 square modules + two quiet modules at 40 dots each = 560 dots,
        // larger than both the 384-dot head and any 256-dot sample page.
        let img = rasterize_data_matrix(bytes, 40, 1).unwrap();
        assert_eq!((img.width, img.height), (560, 560));
    }

    #[test]
    fn encoded_pixels_decode_back_to_the_same_bytes() {
        let bytes = b"Hello, DataMatrix!";
        let bitmap = data_matrix_bitmap(bytes, DataMatrixSymbol::Square).unwrap();
        let decoded = DataMatrix::decode(&bitmap.dark, bitmap.cols as usize).unwrap();
        assert_eq!(decoded, bytes);
    }

    #[test]
    fn rectangles_use_the_requested_grid_and_decode_back() {
        for (symbol, cols, rows) in [
            (DataMatrixSymbol::Rect8x18, 18, 8),
            (DataMatrixSymbol::Rect8x32, 32, 8),
            (DataMatrixSymbol::Rect12x26, 26, 12),
            (DataMatrixSymbol::Rect12x36, 36, 12),
            (DataMatrixSymbol::Rect16x36, 36, 16),
            (DataMatrixSymbol::Rect16x48, 48, 16),
        ] {
            let bytes = b"HELLO";
            let grid = code_grid(
                CodeSymbology::DataMatrix,
                bytes,
                QrEcLevel::M,
                MicroQrVersion::Auto,
                symbol,
            )
            .unwrap();
            assert_eq!((grid.cols, grid.rows), (cols, rows));
            assert!(!grid.is_square());
            let bitmap = data_matrix_bitmap(bytes, symbol).unwrap();
            assert_eq!((bitmap.cols, bitmap.rows), (cols, rows));
            assert_eq!(
                DataMatrix::decode(&bitmap.dark, bitmap.cols as usize).unwrap(),
                bytes
            );
            let img = rasterize_code_with_symbol(
                CodeSymbology::DataMatrix,
                bytes,
                1,
                1,
                QrEcLevel::M,
                MicroQrVersion::Auto,
                symbol,
            )
            .unwrap();
            assert_eq!((img.width, img.height), (cols + 2, rows + 2));
            assert!(img.data.iter().all(|v| *v == 0 || *v == 255));
            for y in 0..img.height as usize {
                assert_eq!(img.data[y * img.width as usize], 255);
                assert_eq!(
                    img.data[y * img.width as usize + img.width as usize - 1],
                    255
                );
            }
            for x in 0..img.width as usize {
                assert_eq!(img.data[x], 255);
                assert_eq!(
                    img.data[(img.height as usize - 1) * img.width as usize + x],
                    255
                );
            }
        }
    }

    #[test]
    fn rectangular_code_is_not_rejected_for_being_wider_than_the_head() {
        let img = rasterize_code_with_symbol(
            CodeSymbology::DataMatrix,
            b"HELLO",
            1,
            1,
            QrEcLevel::M,
            MicroQrVersion::Auto,
            DataMatrixSymbol::Rect16x48,
        )
        .unwrap();
        assert_eq!((img.width, img.height), (50, 18));
    }

    #[test]
    fn qr_and_micro_qr_use_the_expected_module_counts() {
        let bytes = b"HELLO";
        assert_eq!(
            code_modules(CodeSymbology::Qr, bytes, QrEcLevel::M, MicroQrVersion::Auto).unwrap(),
            21
        );
        for (version, side) in [
            (MicroQrVersion::M2, 13),
            (MicroQrVersion::M3, 15),
            (MicroQrVersion::M4, 17),
        ] {
            assert_eq!(
                code_modules(CodeSymbology::MicroQr, bytes, QrEcLevel::L, version).unwrap(),
                side
            );
        }
        // M1 is numeric-only; byte payloads must be rejected, digits accepted.
        assert!(code_modules(
            CodeSymbology::MicroQr,
            bytes,
            QrEcLevel::L,
            MicroQrVersion::M1
        )
        .is_err());
        assert_eq!(
            code_modules(
                CodeSymbology::MicroQr,
                b"12345",
                QrEcLevel::L,
                MicroQrVersion::M1
            )
            .unwrap(),
            11
        );
        assert!(code_modules(
            CodeSymbology::MicroQr,
            bytes,
            QrEcLevel::H,
            MicroQrVersion::Auto
        )
        .is_err());
        assert!(
            code_modules(
                CodeSymbology::Code128,
                bytes,
                QrEcLevel::M,
                MicroQrVersion::Auto
            )
            .unwrap()
                > 0
        );
    }

    #[test]
    fn qr_rasters_are_black_and_white_with_uniform_blocks() {
        for (symbology, level, version) in [
            (CodeSymbology::Qr, QrEcLevel::M, MicroQrVersion::Auto),
            (CodeSymbology::MicroQr, QrEcLevel::L, MicroQrVersion::M3),
        ] {
            let img = rasterize_code(symbology, b"HELLO", 2, 1, level, version).unwrap();
            assert_eq!(img.width, img.height);
            assert!(img.data.iter().all(|v| *v == 0 || *v == 255));
            let side = img.width as usize;
            let border = 2usize; // one quiet module × two dots
            for y in 0..border {
                for x in 0..side {
                    assert_eq!(img.data[y * side + x], 255);
                    assert_eq!(img.data[x * side + y], 255);
                }
            }
        }
    }
}

#[cfg(test)]
mod datamatrix_golden {
    use super::*;

    /// Frozen ECC-200 module pattern for "HELLO" with a one-module quiet zone.
    /// A change here must be deliberate: it changes what the printer receives.
    #[test]
    fn known_payload_has_a_stable_raster() {
        let img = rasterize_data_matrix(b"HELLO", 1, 1).unwrap();
        let hex: String = img.data.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(img.width, 14);
        assert_eq!(img.height, 14);
        assert_eq!(
            hex,
            "ffffffffffffffffffffffffffffff00ff00ff00ff00ff00ff00ffffff00ff0000ff00ffff00ff0000ffff00ffffffff0000ff00ffffffffff000000ffff00ffff00ffff00ffff0000ffffffffff00ff0000ffffff0000ffffff00ffffffff0000ffff0000ffffffffff00ff00ffffffff0000ff00ffff00ff00000000ffff000000ff00ff0000ffff00ffffff00ff00ff0000ff000000ff00ffff00ffff00ff00ff0000ff00ffffff000000000000000000000000ffffffffffffffffffffffffffffff"
        );
    }

    #[test]
    fn rectangular_known_payload_has_stable_raster() {
        let img = rasterize_code_with_symbol(
            CodeSymbology::DataMatrix,
            b"HELLO",
            1,
            1,
            QrEcLevel::M,
            MicroQrVersion::Auto,
            DataMatrixSymbol::Rect8x18,
        )
        .unwrap();
        let hex: String = img.data.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!((img.width, img.height), (20, 10));
        assert_eq!(
            hex,
            "ffffffffffffffffffffffffffffffffffffffffff00ff00ff00ff00ff00ff00ff00ff00ff00ffffff00ff0000ff00ffff0000ffffffff0000ff00ffff00ffffffff0000ff00ffff00ff00ff0000ffffff000000ffff00ff00ffff00ff000000ff0000ffff0000ffffffffffff00ff0000ffff00ffffffffff0000ffffffff00ff0000ff0000ff00ffff00ffff0000ffffffffff00ff00ff000000ff0000ffffff000000000000000000000000000000000000ffffffffffffffffffffffffffffffffffffffffff"
        );
    }

    #[test]
    fn qr_and_micro_qr_have_stable_rasters() {
        let qr = rasterize_code(
            CodeSymbology::Qr,
            b"HELLO",
            1,
            1,
            QrEcLevel::M,
            MicroQrVersion::Auto,
        )
        .unwrap();
        let micro = rasterize_code(
            CodeSymbology::MicroQr,
            b"HELLO",
            1,
            1,
            QrEcLevel::L,
            MicroQrVersion::M3,
        )
        .unwrap();
        assert_eq!((qr.width, qr.height), (23, 23));
        assert_eq!((micro.width, micro.height), (17, 17));
        let signature = |img: &GrayImage| -> String {
            img.data
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            signature(&qr),
            "ffffffffffffffffffffffffffffffffffffffffffffffff00000000000000ff00ffff00ffff00000000000000ffff00ffffffffff00ff00000000ffff00ffffffffff00ffff00ff000000ff00ffffff00ff00ff00ff000000ff00ffff00ff000000ff00ff00ff00ff00ff00ff000000ff00ffff00ff000000ff00ffffffff00ffff00ff000000ff00ffff00ffffffffff00ffffffff0000ff00ffffffffff00ffff00000000000000ff00ff00ff00ff00000000000000ffffffffffffffffffff00ffff0000ffffffffffffffffffff00ff0000ff000000ff00ff0000ff00ffff00ff0000ffffff0000ff0000ff00ff000000000000ffff0000ffffffff00ffffff00ff00ffff00ff00ffffffffffffff0000ffff00ff0000ffffff00ffffff00ffff00000000ff00ffffffff00ff000000000000ffffff00ffff00ffff00ff00ffffffffffffffffffff00000000ffff00ffffff00ff00ffff00000000000000ff00ffff0000ffff00ffffffffffffff00ffffffffff00ff00ff00ffffffff0000000000ffffff00ff000000ff00ffffffffff000000000000ff0000ffff00ff000000ff00ff00ff0000ffff00ff00000000ffffff00ff000000ff00ff0000ffff00ff0000ffff00ffffffff00ffffffffff00ffffff00ffff00ff0000ffffff00ffff00000000000000ff00ff00ffff00ff00ffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
        );
        assert_eq!(
            signature(&micro),
            "ffffffffffffffffffffffffffffffffffff00000000000000ff00ff00ff00ff00ffff00ffffffffff00ffffffff00ffff00ffff00ff000000ff00ffff000000ffff00ffff00ff000000ff00ffff00ffffffffffffff00ff000000ff00ff0000000000ffffffff00ffffffffff00ff0000ffffff0000ffff00000000000000ff000000000000ffffffffffffffffffffff00ffffffff00ffffff00000000ff0000ffffffff0000ff00ffffffffff00ffffffff00ff00ffffffffffff00ff0000ff000000ffffff000000ffffffff0000ffffff00ffff00ff000000ffffff00ff00ffff0000ffff000000ffff00ffffffff000000ffff00ff00ff000000ffffff0000ffff00ff00000000000000ff00ffffffffffffffffffffffffffffffffffff"
        );
    }
}

#[cfg(test)]
mod pdf417_tests {
    use super::*;

    #[test]
    fn both_pdf417_families_use_their_expected_grids() {
        let grid = code_grid(
            CodeSymbology::Pdf417,
            b"HELLO",
            QrEcLevel::H,
            MicroQrVersion::M4,
            DataMatrixSymbol::Rect16x48,
        )
        .unwrap();
        assert_eq!((grid.cols, grid.rows), (120, 9));
        assert_eq!((grid.cols as usize - 69) % 17, 0);
        assert_eq!(grid.rows % 3, 0);

        let micro = code_grid(
            CodeSymbology::MicroPdf417,
            b"HELLO",
            QrEcLevel::H,
            MicroQrVersion::M4,
            DataMatrixSymbol::Rect16x48,
        )
        .unwrap();
        assert_eq!((micro.cols, micro.rows), (38, 28));
        assert!(!micro.is_square());
    }

    #[test]
    fn micro_pdf417_handles_variants_with_a_centre_pattern() {
        // Variants with three or more data columns add a ten-module centre
        // pattern. A one-module allowance used to panic at 44 ASCII bytes.
        for len in 1..=150usize {
            let bytes = vec![b'A'; len];
            if let Ok(grid) = code_grid(
                CodeSymbology::MicroPdf417,
                &bytes,
                QrEcLevel::M,
                MicroQrVersion::Auto,
                DataMatrixSymbol::Square,
            ) {
                assert!(grid.cols > 0 && grid.rows > 0);
                if len >= 44 {
                    assert_eq!((grid.cols - 31) % 17, 0, "len={len}, cols={}", grid.cols);
                }
            }
        }
    }

    #[test]
    fn pdf417_rejects_empty_and_non_utf8_bytes() {
        assert!(code_grid(
            CodeSymbology::Pdf417,
            b"",
            QrEcLevel::M,
            MicroQrVersion::Auto,
            DataMatrixSymbol::Square
        )
        .is_err());
        for symbology in [CodeSymbology::Pdf417, CodeSymbology::MicroPdf417] {
            let err = code_grid(
                symbology,
                &[0xff, 0xfe],
                QrEcLevel::M,
                MicroQrVersion::Auto,
                DataMatrixSymbol::Square,
            )
            .unwrap_err();
            assert!(err.to_string().contains("UTF-8"), "{err}");
        }
    }

    #[test]
    fn pdf417_rasters_are_black_and_white_with_a_quiet_zone() {
        for (symbology, expected) in [
            (CodeSymbology::Pdf417, (122, 11)),
            (CodeSymbology::MicroPdf417, (40, 30)),
        ] {
            let img = rasterize_code(
                symbology,
                b"HELLO",
                1,
                1,
                QrEcLevel::M,
                MicroQrVersion::Auto,
            )
            .unwrap();
            assert_eq!((img.width, img.height), expected);
            assert!(img.data.iter().all(|v| *v == 0 || *v == 255));
            for x in 0..img.width as usize {
                assert_eq!(img.data[x], 255);
                assert_eq!(
                    img.data[(img.height as usize - 1) * img.width as usize + x],
                    255
                );
            }
            for y in 0..img.height as usize {
                assert_eq!(img.data[y * img.width as usize], 255);
                assert_eq!(
                    img.data[y * img.width as usize + img.width as usize - 1],
                    255
                );
            }
        }
    }
}
