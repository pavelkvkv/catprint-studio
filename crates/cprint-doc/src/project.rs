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
            },
        );
        obj.id = 1;
        doc.objects.push(obj);
        let bytes = project_to_bytes(&doc).unwrap();
        let loaded = project_from_bytes(&bytes).unwrap();
        match &loaded.objects[0].kind {
            ObjectKind::Image { paint, .. } => {
                assert_eq!(paint.len(), 1);
                assert!(paint[0].erase);
                assert_eq!(paint[0].points[0], PaintPoint { x: 1.0, y: 2.0 });
            }
            other => panic!("unexpected kind {other:?}"),
        }
    }
}
