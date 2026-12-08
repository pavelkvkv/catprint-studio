//! Independent decode checks for the linear and Aztec encoders: the printed
//! raster must be readable by another implementation, not merely stable.

use barcodes::common::decode::BarcodeDecoder;
use barcodes::common::types::Encoded;
use barcodes::linear::code128::Code128;
use barcodes::twod::aztec::Aztec;
use cprint_doc::{CodeSymbology, DataMatrixSymbol, MicroQrVersion, QrEcLevel};
use cprint_render::{code_grid, rasterize_code, GrayImage};

fn sample(img: &GrayImage, x_modules: u32, y_modules: u32, x: u32, y: u32, dots: u32) -> bool {
    let px = (x_modules + x) * dots + dots / 2;
    let py = (y_modules + y) * dots + dots / 2;
    let index = (py * img.width + px) as usize;
    img.data[index] == 0
}

#[test]
fn code128_raster_decodes_with_an_independent_reader() {
    let payload = b"Hello-128";
    let grid = code_grid(
        CodeSymbology::Code128,
        payload,
        QrEcLevel::M,
        MicroQrVersion::Auto,
        DataMatrixSymbol::Square,
    )
    .unwrap();
    let dots = 2;
    let quiet = 10;
    let img = rasterize_code(
        CodeSymbology::Code128,
        payload,
        dots,
        quiet,
        QrEcLevel::M,
        MicroQrVersion::Auto,
    )
    .unwrap();
    // The quiet zone is horizontal only: height is the bar, not the margin.
    assert_eq!(img.width, (grid.cols + 2 * quiet) * dots);
    assert_eq!(img.height, 50 * dots);

    let modules: Vec<bool> = (0..grid.cols)
        .map(|x| sample(&img, quiet, 0, x, 0, dots))
        .collect();
    let mut out = [0u8; 64];
    let decoded = Code128::decode_into(
        Encoded::Linear {
            len: modules.len(),
            height: 50,
        },
        &modules,
        &mut out,
    )
    .expect("Code 128 must decode");
    assert_eq!(&out[..decoded.len], payload);
}

#[test]
fn aztec_raster_decodes_with_an_independent_reader() {
    let payload = "AZTEC 123";
    let bytes = payload.as_bytes();
    let grid = code_grid(
        CodeSymbology::Aztec,
        bytes,
        QrEcLevel::M,
        MicroQrVersion::Auto,
        DataMatrixSymbol::Square,
    )
    .unwrap();
    let dots = 2;
    let quiet = 1;
    let img = rasterize_code(
        CodeSymbology::Aztec,
        bytes,
        dots,
        quiet,
        QrEcLevel::M,
        MicroQrVersion::Auto,
    )
    .unwrap();
    let width = grid.cols + 2 * quiet;
    let height = grid.rows + 2 * quiet;
    assert_eq!(img.width, width * dots);
    assert_eq!(img.height, height * dots);

    let mut modules = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            modules.push(sample(&img, 0, 0, x, y, dots));
        }
    }
    let mut out = [0u8; 256];
    let decoded = Aztec::decode_into(
        Encoded::Matrix {
            width: width as usize,
            height: height as usize,
        },
        &modules,
        &mut out,
    )
    .expect("Aztec must decode");
    assert_eq!(&out[..decoded.len], bytes);
}
