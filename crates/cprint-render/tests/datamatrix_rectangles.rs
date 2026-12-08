//! Cross-crate checks for rectangular DataMatrix: model, encoder, raster and
//! project container must agree on the same `cols × rows` grid.

use cprint_doc::{
    CodeObject, CodeSymbology, DataMatrixSymbol, Document, MicroQrVersion, ModuleGrid, ObjectKind,
    QrEcLevel, SceneObject, Transform, FORMAT_VERSION,
};
use cprint_render::{code_grid, rasterize_code_with_symbol, GrayImage};
use datamatrix::DataMatrix;

fn decode_raster(img: &GrayImage, grid: ModuleGrid, dot: u32, quiet: u32) -> Vec<u8> {
    let mut bits = Vec::with_capacity((grid.cols * grid.rows) as usize);
    for y in 0..grid.rows {
        for x in 0..grid.cols {
            let px = ((quiet + x) * dot + dot / 2) as usize;
            let py = ((quiet + y) * dot + dot / 2) as usize;
            bits.push(img.data[py * img.width as usize + px] == 0);
        }
    }
    DataMatrix::decode(&bits, grid.cols as usize).expect("printed rectangle must decode")
}

#[test]
fn all_standard_rectangles_roundtrip_through_the_renderer_and_decoder() {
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
        // 20 dots per module and 8 quiet modules put Rect16x48 well beyond
        // the 384-dot head and the 256-dot sample page; it must still encode.
        for (dot, quiet) in [(1, 1), (3, 0), (2, 2), (20, 8)] {
            let img = rasterize_code_with_symbol(
                CodeSymbology::DataMatrix,
                bytes,
                dot,
                quiet,
                QrEcLevel::M,
                MicroQrVersion::Auto,
                symbol,
            )
            .unwrap();
            let code = CodeObject {
                module_dots: dot,
                quiet_zone_modules: quiet,
                data_matrix_symbol: symbol,
                ..Default::default()
            };
            assert_eq!(
                code.extent_dots(grid.cols, grid.rows),
                Some((img.width, img.height))
            );
            assert_eq!(decode_raster(&img, grid, dot, quiet), bytes);
        }
    }
}

#[test]
fn rectangular_symbol_survives_the_project_container() {
    let mut doc = Document::new();
    let code = CodeObject {
        input: "HELLO".into(),
        bytes: b"HELLO".to_vec(),
        module_dots: 2,
        data_matrix_symbol: DataMatrixSymbol::Rect16x36,
        ..Default::default()
    };
    doc.add_object(SceneObject::new(
        1,
        "Код",
        Transform::new(10.0, 20.0, 76.0, 36.0),
        ObjectKind::Code(code.clone()),
    ));
    let bytes = cprint_doc::project_to_bytes(&doc).unwrap();
    let loaded = cprint_doc::project_from_bytes(&bytes).unwrap();
    assert_eq!(loaded.format_version, FORMAT_VERSION);
    let ObjectKind::Code(got) = &loaded.objects[0].kind else {
        panic!("expected a code object");
    };
    assert_eq!(got, &code);
    assert_eq!(got.data_matrix_symbol, DataMatrixSymbol::Rect16x36);
}

#[test]
fn qr_and_micro_qr_ignore_the_data_matrix_symbol() {
    for (symbology, level, version, side) in [
        (CodeSymbology::Qr, QrEcLevel::M, MicroQrVersion::Auto, 21),
        (CodeSymbology::MicroQr, QrEcLevel::L, MicroQrVersion::M3, 15),
    ] {
        let grid = code_grid(
            symbology,
            b"HELLO",
            level,
            version,
            DataMatrixSymbol::Rect8x18,
        )
        .unwrap();
        assert_eq!(grid, ModuleGrid::square(side));
    }
}
