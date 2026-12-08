//! Document (project) model and scene mutations.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::types::{
    AssetId, Guide, GuideAxis, ObjectId, ObjectKind, OutputMode, PackedRaster, SceneObject,
    Transform,
};

/// Current `.cprint` JSON format version.
pub const FORMAT_VERSION: u32 = 1;

pub const DEFAULT_PAPER_PROFILE_ID: &str = "paper-57";
pub const DEFAULT_CANVAS_HEIGHT_DOTS: u32 = 960; // 120 mm @ 8 dots/mm
pub const MIN_CANVAS_HEIGHT_DOTS: u32 = 80; // 10 mm
pub const MAX_CANVAS_HEIGHT_DOTS: u32 = 40_000; // 5000 mm @ 8 dots/mm

/// An immutable original image, stored once and referenced by objects.
///
/// `data` holds the original encoded file bytes (PNG/JPEG/…); it is written to
/// the project ZIP separately and skipped in `project.json`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImageAsset {
    pub id: AssetId,
    /// Human-readable name shown in the UI.
    pub name: String,
    /// Original file name (extension is used for the ZIP entry).
    pub file_name: String,
    /// Source pixel dimensions, measured at import.
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub data: Arc<Vec<u8>>,
}

impl ImageAsset {
    pub fn archive_entry(&self) -> String {
        format!(
            "assets/{:016}-{}",
            self.id,
            sanitize_file_name(&self.file_name)
        )
    }
}

fn sanitize_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "image.bin".to_string()
    } else {
        cleaned
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Document {
    pub format_version: u32,
    pub paper_profile_id: String,
    pub canvas_height_dots: u32,
    pub assets: BTreeMap<AssetId, ImageAsset>,
    /// Scene objects in z-order (last = topmost).
    pub objects: Vec<SceneObject>,
    pub next_object_id: ObjectId,
    pub next_asset_id: AssetId,
    /// Snapshot of the active device profile at save time (for warnings).
    #[serde(default)]
    pub printer_profile_id: Option<String>,
    #[serde(default)]
    pub printer_dpi: Option<f32>,
    #[serde(default)]
    pub printer_width_dots: Option<u32>,
    #[serde(default)]
    pub output_mode: OutputMode,
    /// Ruler guides in printer dots. Additive field: old projects load with
    /// an empty list; guides do not affect the printed raster.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(default)]
    pub next_guide_id: u64,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            paper_profile_id: DEFAULT_PAPER_PROFILE_ID.to_string(),
            canvas_height_dots: DEFAULT_CANVAS_HEIGHT_DOTS,
            assets: BTreeMap::new(),
            objects: Vec::new(),
            next_object_id: 1,
            next_asset_id: 1,
            printer_profile_id: None,
            printer_dpi: None,
            printer_width_dots: None,
            output_mode: OutputMode::Bw,
            guides: Vec::new(),
            next_guide_id: 1,
        }
    }
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    // ------------------------------------------------------------------
    // Guides (editor-only overlay, persisted so they survive save/undo)
    // ------------------------------------------------------------------
    pub fn add_guide(&mut self, axis: GuideAxis, coord: f32) -> Option<u64> {
        if !coord.is_finite() {
            return None;
        }
        let id = self.next_guide_id;
        self.next_guide_id = self.next_guide_id.saturating_add(1);
        self.guides.push(Guide { id, axis, coord });
        Some(id)
    }

    pub fn guide_index(&self, id: u64) -> Option<usize> {
        self.guides.iter().position(|g| g.id == id)
    }

    pub fn guides_on_axis(&self, axis: GuideAxis) -> impl Iterator<Item = (usize, &Guide)> + '_ {
        self.guides
            .iter()
            .enumerate()
            .filter(move |(_, g)| g.axis == axis)
    }

    /// Returns `false` for a missing id, axis change or non-finite coordinate,
    /// so a drag cannot corrupt an unrelated guide after undo/redo.
    pub fn move_guide(&mut self, id: u64, axis: GuideAxis, coord: f32) -> bool {
        if !coord.is_finite() {
            return false;
        }
        match self.guides.iter_mut().find(|g| g.id == id) {
            Some(g) if g.axis == axis => {
                g.coord = coord;
                true
            }
            _ => false,
        }
    }

    pub fn remove_guide(&mut self, id: u64) -> Option<Guide> {
        self.guide_index(id).map(|i| self.guides.remove(i))
    }

    /// Keep physical millimetre positions when the printer DPI changes.
    pub fn scale_guides(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            for g in &mut self.guides {
                g.coord *= scale;
            }
        }
    }

    /// Idempotent cleanup for hand-edited project.json files.
    pub fn sanitize_guides(&mut self) {
        self.guides.retain(|g| g.coord.is_finite());
        let max_id = self.guides.iter().map(|g| g.id).max().unwrap_or(0);
        self.next_guide_id = self.next_guide_id.max(max_id + 1);
    }

    // ------------------------------------------------------------------
    // Assets
    // ------------------------------------------------------------------
    pub fn add_asset(
        &mut self,
        name: impl Into<String>,
        file_name: impl Into<String>,
        width: u32,
        height: u32,
        data: Vec<u8>,
    ) -> AssetId {
        let id = self.next_asset_id;
        self.next_asset_id += 1;
        self.assets.insert(
            id,
            ImageAsset {
                id,
                name: name.into(),
                file_name: file_name.into(),
                width: width.max(1),
                height: height.max(1),
                data: Arc::new(data),
            },
        );
        id
    }

    pub fn asset(&self, id: AssetId) -> Option<&ImageAsset> {
        self.assets.get(&id)
    }

    /// Removes an asset not referenced by any object and returns whether it did.
    pub fn gc_asset(&mut self, id: AssetId) -> bool {
        let referenced = self.objects.iter().any(|o| match &o.kind {
            ObjectKind::Image { asset_id, .. } | ObjectKind::PixToPix { asset_id, .. } => {
                *asset_id == id
            }
            _ => false,
        });
        if !referenced {
            self.assets.remove(&id).is_some()
        } else {
            false
        }
    }

    // ------------------------------------------------------------------
    // Objects
    // ------------------------------------------------------------------
    pub fn object(&self, id: ObjectId) -> Option<&SceneObject> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut SceneObject> {
        self.objects.iter_mut().find(|o| o.id == id)
    }

    pub fn object_index(&self, id: ObjectId) -> Option<usize> {
        self.objects.iter().position(|o| o.id == id)
    }

    pub fn add_object(&mut self, mut object: SceneObject) -> ObjectId {
        let id = self.next_object_id;
        self.next_object_id += 1;
        object.id = id;
        self.objects.push(object);
        id
    }

    pub fn insert_object(&mut self, index: usize, mut object: SceneObject) -> ObjectId {
        let id = self.next_object_id;
        self.next_object_id += 1;
        object.id = id;
        let index = index.min(self.objects.len());
        self.objects.insert(index, object);
        id
    }

    pub fn remove_object(&mut self, id: ObjectId) -> Option<(usize, SceneObject)> {
        let index = self.object_index(id)?;
        let obj = self.objects.remove(index);
        Some((index, obj))
    }

    /// Duplicates an object with a small offset, placing it on top.
    pub fn duplicate_object(&mut self, id: ObjectId) -> Option<ObjectId> {
        let src = self.object(id)?.clone();
        let mut copy = src;
        copy.transform.x += 10.0;
        copy.transform.y += 10.0;
        copy.name = format!("{} (копия)", copy.name);
        Some(self.add_object(copy))
    }

    pub fn raise(&mut self, id: ObjectId) -> bool {
        let Some(i) = self.object_index(id) else {
            return false;
        };
        if i + 1 >= self.objects.len() {
            return false;
        }
        self.objects.swap(i, i + 1);
        true
    }

    pub fn lower(&mut self, id: ObjectId) -> bool {
        let Some(i) = self.object_index(id) else {
            return false;
        };
        if i == 0 {
            return false;
        }
        self.objects.swap(i, i - 1);
        true
    }

    pub fn raise_to_top(&mut self, id: ObjectId) -> bool {
        let Some(i) = self.object_index(id) else {
            return false;
        };
        if i + 1 == self.objects.len() {
            return false;
        }
        let obj = self.objects.remove(i);
        self.objects.push(obj);
        true
    }

    pub fn lower_to_bottom(&mut self, id: ObjectId) -> bool {
        let Some(i) = self.object_index(id) else {
            return false;
        };
        if i == 0 {
            return false;
        }
        let obj = self.objects.remove(i);
        self.objects.insert(0, obj);
        true
    }

    pub fn set_canvas_height(&mut self, dots: u32) -> u32 {
        self.canvas_height_dots = dots.clamp(MIN_CANVAS_HEIGHT_DOTS, MAX_CANVAS_HEIGHT_DOTS);
        self.canvas_height_dots
    }

    /// Shifts and, when necessary, proportionally scales objects so that all
    /// rotated bounding boxes fit inside the given canvas rectangle
    /// ("Вписать всё в область").
    pub fn fit_all_into(&mut self, width: f32, height: f32) -> bool {
        let mut changed = false;
        for obj in &mut self.objects {
            if obj.locked {
                continue;
            }
            let (x0, y0, x1, y1) = obj.transform.rotated_bounds();
            let bw = (x1 - x0).max(0.001);
            let bh = (y1 - y0).max(0.001);
            if bw > width || bh > height {
                let scale = (width / bw).min(height / bh);
                // A code is square and its side is a whole number of printer
                // dots: scale the *module*, then rebuild the side from the
                // same module count. Scaling w/h separately would desync the
                // frame from the raster the renderer actually prints.
                let code_side = if let ObjectKind::Code(code) = &mut obj.kind {
                    let old_dots = code.module_dots.max(1);
                    let new_dots = ((old_dots as f32 * scale).floor() as u32).max(1);
                    code.module_dots = new_dots;
                    let units = (obj.transform.w / old_dots as f32).round().max(1.0);
                    Some((units * new_dots as f32).max(1.0))
                } else {
                    None
                };
                if let Some(side) = code_side {
                    obj.transform.w = side;
                    obj.transform.h = side;
                } else {
                    obj.transform.w = (obj.transform.w * scale).max(1.0);
                    obj.transform.h = (obj.transform.h * scale).max(1.0);
                    if let ObjectKind::Text(t) = &mut obj.kind {
                        t.height_dots = (t.height_dots * scale).max(1.0);
                        if let Some(w) = &mut t.block_width_dots {
                            *w = (*w * scale).max(1.0);
                        }
                    }
                }
                changed = true;
            }
            let (x0, y0, x1, y1) = obj.transform.rotated_bounds();
            let (mut dx, mut dy) = (0.0f32, 0.0f32);
            if x0 < 0.0 {
                dx = -x0;
            } else if x1 > width {
                dx = width - x1;
            }
            if y0 < 0.0 {
                dy = -y0;
            } else if y1 > height {
                dy = height - y1;
            }
            if dx != 0.0 || dy != 0.0 {
                obj.transform.x += dx;
                obj.transform.y += dy;
                changed = true;
            }
        }
        changed
    }

    pub fn objects_outside(&self, width: f32, height: f32) -> Vec<ObjectId> {
        self.objects
            .iter()
            .filter(|o| {
                let (x0, y0, x1, y1) = o.transform.rotated_bounds();
                x0 < 0.0 || y0 < 0.0 || x1 > width || y1 > height
            })
            .map(|o| o.id)
            .collect()
    }

    /// Display name helper (falls back to the object kind).
    pub fn display_name(&self, object: &SceneObject) -> String {
        if object.name.trim().is_empty() {
            match &object.kind {
                ObjectKind::Image { .. } => "Изображение".into(),
                ObjectKind::Text(t) => {
                    let first = t.content.lines().next().unwrap_or("").trim();
                    if first.is_empty() {
                        "Текст".into()
                    } else {
                        format!("Текст: {first}")
                    }
                }
                ObjectKind::Shape(_) => "Фигура".into(),
                ObjectKind::PixToPix { .. } => "Pix-to-pix".into(),
                ObjectKind::Code(code) => {
                    let first = code.input.lines().next().unwrap_or("").trim();
                    if first.is_empty() {
                        "Код".into()
                    } else {
                        format!("Код: {first}")
                    }
                }
            }
        } else {
            object.name.clone()
        }
    }

    // ------------------------------------------------------------------
    // Packed raster contract helpers
    // ------------------------------------------------------------------
    pub fn raster_matches_head(&self, raster: &PackedRaster, head_width_dots: u32) -> bool {
        raster.width_dots() == head_width_dots
    }

    /// Snapshot of the printer parameters that affect rendering.
    pub fn set_printer_snapshot(&mut self, id: Option<String>, dpi: f32, width_dots: u32) {
        self.printer_profile_id = id;
        self.printer_dpi = Some(dpi);
        self.printer_width_dots = Some(width_dots);
    }

    /// Applies a simple translation to a set of unlocked objects.
    pub fn translate(&mut self, ids: &[ObjectId], dx: f32, dy: f32) {
        for obj in &mut self.objects {
            if ids.contains(&obj.id) && !obj.locked {
                obj.transform.x += dx;
                obj.transform.y += dy;
            }
        }
    }

    /// Clamps an object transform to non-degenerate sizes.
    pub fn clamp_transform(t: &mut Transform) {
        t.w = t.w.max(1.0);
        t.h = t.h.max(1.0);
    }
}

#[cfg(test)]
mod guide_tests {
    use super::*;

    #[test]
    fn guide_ids_are_stable_when_the_list_is_reordered() {
        let mut doc = Document::new();
        let a = doc.add_guide(GuideAxis::Vertical, 10.0).unwrap();
        let b = doc.add_guide(GuideAxis::Horizontal, 20.0).unwrap();
        assert!(doc.remove_guide(a).is_some());
        let c = doc.add_guide(GuideAxis::Vertical, 30.0).unwrap();
        assert_ne!(c, a);
        assert_ne!(c, b);

        assert!(doc.move_guide(b, GuideAxis::Horizontal, 21.0));
        assert!(
            !doc.move_guide(a, GuideAxis::Vertical, 99.0),
            "removed id stays invalid"
        );
        assert!(
            !doc.move_guide(c, GuideAxis::Horizontal, 31.0),
            "axis is checked"
        );
        assert_eq!(doc.guide_index(c), Some(1));
    }

    #[test]
    fn fit_all_scales_a_code_by_its_module_without_double_scaling() {
        use crate::{CodeObject, ObjectKind, SceneObject, Transform};
        let mut doc = Document::new();
        doc.add_object(SceneObject::new(
            1,
            "Код",
            Transform::new(0.0, 0.0, 120.0, 120.0),
            ObjectKind::Code(CodeObject {
                module_dots: 3,
                quiet_zone_modules: 1,
                ..Default::default()
            }),
        ));
        assert!(doc.fit_all_into(60.0, 60.0));
        let obj = &doc.objects[0];
        let ObjectKind::Code(code) = &obj.kind else {
            panic!("expected code");
        };
        assert_eq!(code.module_dots, 1);
        assert!((obj.transform.w - 40.0).abs() < 0.01);
        assert!((obj.transform.h - 40.0).abs() < 0.01);
    }
}
