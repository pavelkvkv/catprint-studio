//! `.cprint` project container: ZIP with `project.json` + original assets.
//!
//! Saves are atomic (temp file in the same directory + rename), so a crash
//! during save never destroys the previous project file.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::document::{Document, FORMAT_VERSION};
use crate::error::ProjectError;

const PROJECT_JSON: &str = "project.json";

pub fn project_to_bytes(doc: &Document) -> Result<Vec<u8>, ProjectError> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file(PROJECT_JSON, opts)?;
    let json = serde_json::to_vec_pretty(doc)?;
    zip.write_all(&json)?;

    for asset in doc.assets.values() {
        zip.start_file(asset.archive_entry(), opts)?;
        zip.write_all(&asset.data)?;
    }

    let cursor = zip.finish()?;
    Ok(cursor.into_inner())
}

pub fn project_from_bytes(bytes: &[u8]) -> Result<Document, ProjectError> {
    let reader = Cursor::new(bytes);
    let mut archive = ZipArchive::new(reader)?;

    let mut doc: Document = {
        let mut entry = archive
            .by_name(PROJECT_JSON)
            .map_err(|_| ProjectError::Corrupt("нет project.json".into()))?;
        let mut json = Vec::new();
        entry.read_to_end(&mut json)?;
        serde_json::from_slice(&json)?
    };

    if doc.format_version > FORMAT_VERSION {
        return Err(ProjectError::UnsupportedVersion(doc.format_version));
    }
    migrate(&mut doc);

    let ids: Vec<_> = doc.assets.keys().copied().collect();
    for id in ids {
        let entry_name = doc
            .assets
            .get(&id)
            .map(|a| a.archive_entry())
            .ok_or_else(|| ProjectError::Corrupt("ассет исчез".into()))?;
        let mut entry = archive
            .by_name(&entry_name)
            .map_err(|_| ProjectError::Corrupt(format!("нет файла ассета {entry_name}")))?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        if data.is_empty() {
            return Err(ProjectError::Corrupt(format!("пустой ассет {entry_name}")));
        }
        if let Some(asset) = doc.assets.get_mut(&id) {
            asset.data = Arc::new(data);
        }
    }

    Ok(doc)
}

/// Placeholder for future format migrations. Version 1 is the baseline.
fn migrate(doc: &mut Document) {
    if doc.format_version == 0 {
        doc.format_version = FORMAT_VERSION;
    }
    if doc.next_object_id == 0 {
        doc.next_object_id = doc.objects.iter().map(|o| o.id).max().unwrap_or(0) + 1;
    }
    if doc.next_asset_id == 0 {
        doc.next_asset_id = doc.assets.keys().copied().max().unwrap_or(0) + 1;
    }
    // Guides are additive; just discard corrupt coordinates from hand-edited files.
    doc.sanitize_guides();
}

pub fn load_project(path: &Path) -> Result<Document, ProjectError> {
    let bytes = fs::read(path)?;
    project_from_bytes(&bytes)
}

/// Writes the project atomically: `<name>.tmp<pid>` then `rename`.
pub fn save_project_atomic(doc: &Document, path: &Path) -> Result<(), ProjectError> {
    let bytes = project_to_bytes(doc)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp_path = temp_path_for(path);
    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    match fs::rename(&tmp_path, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            Err(err.into())
        }
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project.cprint".to_string());
    let tmp_name = format!(".{name}.tmp{}", std::process::id());
    path.with_file_name(tmp_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Guide, GuideAxis, ObjectKind, SceneObject, TextObject, Transform};

    #[test]
    fn roundtrip_in_memory() {
        let mut doc = Document::new();
        doc.add_asset("photo", "photo.png", 4, 3, vec![1, 2, 3, 4]);
        let text = TextObject {
            content: "Привет".into(),
            ..Default::default()
        };
        doc.add_object(SceneObject::new(
            0,
            "t",
            Transform::new(10.0, 20.0, 100.0, 30.0),
            ObjectKind::Text(text),
        ));

        let bytes = project_to_bytes(&doc).unwrap();
        let loaded = project_from_bytes(&bytes).unwrap();

        assert_eq!(loaded.objects.len(), 1);
        assert_eq!(loaded.canvas_height_dots, doc.canvas_height_dots);
        assert_eq!(loaded.assets.len(), 1);
        let asset = loaded.assets.values().next().unwrap();
        assert_eq!(asset.data.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(asset.name, "photo");
    }

    #[test]
    fn guides_survive_project_roundtrip() {
        let mut doc = Document::new();
        doc.add_guide(GuideAxis::Vertical, 123.5);
        doc.add_guide(GuideAxis::Horizontal, 48.25);

        let loaded = project_from_bytes(&project_to_bytes(&doc).unwrap()).unwrap();
        assert_eq!(
            loaded.guides,
            vec![
                Guide {
                    id: 1,
                    axis: GuideAxis::Vertical,
                    coord: 123.5
                },
                Guide {
                    id: 2,
                    axis: GuideAxis::Horizontal,
                    coord: 48.25
                },
            ]
        );
    }

    #[test]
    fn old_project_json_without_guides_still_loads() {
        let doc: Document = serde_json::from_str(
            r#"{"format_version":1,"paper_profile_id":"paper-57","canvas_height_dots":960,"assets":{},"objects":[],"next_object_id":1,"next_asset_id":1}"#,
        )
        .unwrap();
        assert!(doc.guides.is_empty());
    }

    #[test]
    fn atomic_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.cprint");
        let mut doc = Document::new();
        doc.add_asset("a", "a.png", 2, 2, vec![9, 9]);
        save_project_atomic(&doc, &path).unwrap();
        assert!(path.exists());
        let loaded = load_project(&path).unwrap();
        assert_eq!(loaded.assets.len(), 1);
        // no leftover temp file
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }
}

#[cfg(test)]
mod paint_roundtrip {
    use super::*;
    use crate::types::{ObjectKind, PaintPoint, PaintStroke, SceneObject, Transform};

    #[test]
    fn paint_strokes_survive_project_roundtrip() {
        let mut doc = Document::new();
        let asset = doc.add_asset("a", "a.png", 4, 4, vec![1, 2, 3]);
        let mut obj = SceneObject::new(
            1,
            "a",
            Transform::new(0.0, 0.0, 4.0, 4.0),
            ObjectKind::Image {
                asset_id: asset,
                crop: None,
                effects: Default::default(),
                quant: Default::default(),
                nearest: false,
                paint: vec![PaintStroke {
                    points: vec![PaintPoint { x: 1.0, y: 2.0 }],
                    size: 2.0,
                    erase: true,
                }],
                pixel_exact: Some(3),
            },
        );
        obj.id = 1;
        doc.objects.push(obj);
        let bytes = project_to_bytes(&doc).unwrap();
        let loaded = project_from_bytes(&bytes).unwrap();
        match &loaded.objects[0].kind {
            ObjectKind::Image {
                paint, pixel_exact, ..
            } => {
                assert_eq!(*pixel_exact, Some(3));
                assert_eq!(paint.len(), 1);
                assert!(paint[0].erase);
                assert_eq!(paint[0].points[0], PaintPoint { x: 1.0, y: 2.0 });
            }
            other => panic!("unexpected kind {other:?}"),
        }
    }

    #[test]
    fn image_without_pixel_exact_field_loads_as_smoothed() {
        let mut doc = Document::new();
        let asset = doc.add_asset("a", "a.png", 2, 2, vec![1, 2, 3]);
        doc.objects.push(SceneObject::new(
            1,
            "a",
            Transform::new(0.0, 0.0, 2.0, 2.0),
            ObjectKind::Image {
                asset_id: asset,
                crop: None,
                effects: Default::default(),
                quant: Default::default(),
                nearest: false,
                paint: Vec::new(),
                pixel_exact: Some(2),
            },
        ));
        // Strip the new field to emulate a project saved before it existed.
        let mut value = serde_json::to_value(&doc).unwrap();
        let obj = value["objects"][0].as_object_mut().unwrap();
        assert!(obj.remove("pixel_exact").is_some());
        let legacy: Document = serde_json::from_value(value).unwrap();
        match &legacy.objects[0].kind {
            ObjectKind::Image { pixel_exact, .. } => assert_eq!(*pixel_exact, None),
            other => panic!("unexpected kind {other:?}"),
        }
        // And a full project roundtrip keeps an explicit value.
        let loaded = project_from_bytes(&project_to_bytes(&doc).unwrap()).unwrap();
        match &loaded.objects[0].kind {
            ObjectKind::Image { pixel_exact, .. } => assert_eq!(*pixel_exact, Some(2)),
            other => panic!("unexpected kind {other:?}"),
        }
    }
}

#[cfg(test)]
mod code_roundtrip {
    use super::*;
    use crate::{
        CodeInputFormat, CodeObject, CodePrefix, CodeSymbology, ObjectKind, SceneObject, Transform,
    };

    #[test]
    fn code_object_survives_project_roundtrip() {
        let mut doc = Document::new();
        let code = CodeObject {
            symbology: CodeSymbology::DataMatrix,
            input_format: CodeInputFormat::Base64,
            prefix: CodePrefix::Wifi,
            input: "MyNet".into(),
            fields: [("password".to_owned(), "secret".to_owned())].into(),
            bytes: b"WIFI:T:WPA;S:MyNet;P:secret;;".to_vec(),
            module_dots: 5,
            module_dots_y: Some(3),
            lock_aspect: false,
            quiet_zone_modules: 2,
            qr_ec_level: crate::QrEcLevel::Q,
            micro_qr_version: crate::MicroQrVersion::M3,
            data_matrix_symbol: crate::DataMatrixSymbol::Rect12x36,
        };
        doc.add_object(SceneObject::new(
            0,
            "Код",
            Transform::new(8.0, 12.0, 180.0, 180.0),
            ObjectKind::Code(code.clone()),
        ));
        let loaded = project_from_bytes(&project_to_bytes(&doc).unwrap()).unwrap();
        let got = match &loaded.objects[0].kind {
            ObjectKind::Code(code) => code.clone(),
            other => panic!("unexpected kind {other:?}"),
        };
        assert_eq!(got, code);
        assert!(loaded.assets.is_empty());
        assert_eq!(loaded.format_version, FORMAT_VERSION);
    }

    #[test]
    fn old_json_with_minimal_code_uses_defaults() {
        let doc: Document = serde_json::from_str(
            r#"{"format_version":1,"paper_profile_id":"paper-57","canvas_height_dots":960,"assets":{},"objects":[{"id":1,"name":"Код","visible":true,"locked":false,"transform":{"x":0.0,"y":0.0,"w":90.0,"h":90.0,"rotation_deg":0.0,"flip_h":false,"flip_v":false},"kind":"code","input":"CAFE"}],"next_object_id":2,"next_asset_id":1}"#,
        )
        .unwrap();
        let code = match &doc.objects[0].kind {
            ObjectKind::Code(code) => code.clone(),
            other => panic!("unexpected kind {other:?}"),
        };
        assert_eq!(code.input, "CAFE");
        assert_eq!(code.module_dots, 3);
        assert_eq!(code.quiet_zone_modules, 1);
        assert_eq!(code.input_format, CodeInputFormat::Auto);
        assert_eq!(code.symbology, CodeSymbology::DataMatrix);
        assert_eq!(code.prefix, CodePrefix::None);
        assert_eq!(code.qr_ec_level, crate::QrEcLevel::M);
        assert_eq!(code.micro_qr_version, crate::MicroQrVersion::Auto);
        assert_eq!(code.data_matrix_symbol, crate::DataMatrixSymbol::Square);
        assert!(code.bytes.is_empty());
    }

    #[test]
    fn old_code_json_is_written_back_without_the_new_key() {
        let mut doc: Document = serde_json::from_str(
            r#"{"format_version":1,"paper_profile_id":"paper-57","canvas_height_dots":960,"assets":{},"objects":[{"id":1,"name":"Код","visible":true,"locked":false,"transform":{"x":0.0,"y":0.0,"w":90.0,"h":90.0,"rotation_deg":0.0,"flip_h":false,"flip_v":false},"kind":"code","input":"CAFE"}],"next_object_id":2,"next_asset_id":1}"#,
        )
        .unwrap();
        let json = String::from_utf8(serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        assert!(!json.contains("data_matrix_symbol"), "{json}");
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.data_matrix_symbol = crate::DataMatrixSymbol::Rect16x48;
        }
        let json = String::from_utf8(serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        assert!(json.contains("\"data_matrix_symbol\": \"rect16x48\""));
    }

    #[test]
    fn pdf417_symbologies_survive_the_project_container() {
        for symbology in [
            crate::CodeSymbology::Pdf417,
            crate::CodeSymbology::MicroPdf417,
        ] {
            let mut doc = Document::new();
            let code = CodeObject {
                symbology,
                input: "HELLO".into(),
                bytes: b"HELLO".to_vec(),
                ..Default::default()
            };
            doc.add_object(SceneObject::new(
                1,
                "Код",
                Transform::new(10.0, 20.0, 120.0, 40.0),
                ObjectKind::Code(code.clone()),
            ));
            let bytes = project_to_bytes(&doc).unwrap();
            let loaded = project_from_bytes(&bytes).unwrap();
            assert_eq!(loaded.format_version, FORMAT_VERSION);
            let ObjectKind::Code(got) = &loaded.objects[0].kind else {
                panic!("expected a code object");
            };
            assert_eq!(got, &code);
        }
    }

    #[test]
    fn qr_settings_survive_project_roundtrip() {
        let mut doc = Document::new();
        for (symbology, level, version) in [
            (
                CodeSymbology::Qr,
                crate::QrEcLevel::H,
                crate::MicroQrVersion::Auto,
            ),
            (
                CodeSymbology::MicroQr,
                crate::QrEcLevel::Q,
                crate::MicroQrVersion::M4,
            ),
        ] {
            doc.add_object(SceneObject::new(
                0,
                "Код",
                crate::Transform::new(0.0, 0.0, 100.0, 100.0),
                ObjectKind::Code(CodeObject {
                    input: "HELLO".into(),
                    bytes: b"HELLO".to_vec(),
                    symbology,
                    qr_ec_level: level,
                    micro_qr_version: version,
                    ..Default::default()
                }),
            ));
        }
        let loaded = project_from_bytes(&project_to_bytes(&doc).unwrap()).unwrap();
        for (obj, (symbology, level, version)) in loaded.objects.iter().zip([
            (
                CodeSymbology::Qr,
                crate::QrEcLevel::H,
                crate::MicroQrVersion::Auto,
            ),
            (
                CodeSymbology::MicroQr,
                crate::QrEcLevel::Q,
                crate::MicroQrVersion::M4,
            ),
        ]) {
            let ObjectKind::Code(code) = &obj.kind else {
                panic!("unexpected kind");
            };
            assert_eq!(code.symbology, symbology);
            assert_eq!(code.qr_ec_level, level);
            assert_eq!(code.micro_qr_version, version);
        }
    }

    #[test]
    fn invalid_draft_is_preserved_alongside_last_valid_bytes() {
        let mut doc = Document::new();
        let code = CodeObject {
            input: "CAF".into(),
            bytes: vec![0xca, 0xfe],
            ..Default::default()
        };
        doc.add_object(SceneObject::new(
            0,
            "Код",
            Transform::new(0.0, 0.0, 90.0, 90.0),
            ObjectKind::Code(code),
        ));
        let loaded = project_from_bytes(&project_to_bytes(&doc).unwrap()).unwrap();
        let ObjectKind::Code(got) = &loaded.objects[0].kind else {
            panic!("code object was lost");
        };
        assert_eq!(got.input, "CAF");
        assert_eq!(got.bytes, [0xca, 0xfe]);
    }
}
