//! Independent decode check: a printed PDF417 must be readable by another
//! implementation, not merely stable byte-for-byte.

use barcodes::common::decode::BarcodeDecoder;
use barcodes::common::types::Encoded;
use barcodes::twod::pdf417::Pdf417;
use cprint_doc::{CodeSymbology, DataMatrixSymbol, MicroQrVersion, QrEcLevel};
use cprint_render::{code_grid, rasterize_code};

fn decode_from_raster(payload: &[u8]) -> Vec<u8> {
    let grid = code_grid(
        CodeSymbology::Pdf417,
        payload,
        QrEcLevel::M,
        MicroQrVersion::Auto,
        DataMatrixSymbol::Square,
    )
    .unwrap();
    let img = rasterize_code(
        CodeSymbology::Pdf417,
        payload,
        2,
        1,
        QrEcLevel::M,
        MicroQrVersion::Auto,
    )
    .unwrap();
    let mut modules = Vec::with_capacity((grid.cols * grid.rows) as usize);
    for y in 0..grid.rows {
        for x in 0..grid.cols {
            let px = ((1 + x) * 2 + 1) as i32;
            let py = ((1 + y) * 2 + 1) as i32;
            modules.push(img.get(px, py) == 0);
        }
    }
    let encoded = Encoded::Matrix {
        width: grid.cols as usize,
        height: grid.rows as usize,
    };
    let mut output = [0u8; 512];
    let decoded = Pdf417::decode_into(encoded, &modules, &mut output).unwrap();
    output[..decoded.len].to_vec()
}

#[test]
fn printed_pdf417_decodes_back_to_the_original_bytes() {
    for payload in [
        b"HELLO".as_slice(),
        "Привет, код!".as_bytes(),
        b"1234567890".as_slice(),
    ] {
        assert_eq!(decode_from_raster(payload), payload);
    }
}
