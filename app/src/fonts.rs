//! System font discovery for the GUI (live font-preview dropdown).
//!
//! The print pipeline has its own [`cprint_render::FontBook`]; this module only
//! feeds egui so that each entry of the family dropdown can be rendered in its
//! own typeface.

use std::collections::HashSet;
use std::sync::Arc;

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{FontData, FontFamily};

pub struct FontPreview {
    db: fontdb::Database,
    families: Vec<String>,
    loaded: HashSet<String>,
}

impl Default for FontPreview {
    fn default() -> Self {
        Self::new()
    }
}

impl FontPreview {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut families: Vec<String> = db
            .faces()
            .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
            .collect();
        families.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        families.dedup();
        if !families.iter().any(|f| f == "DejaVu Sans") {
            families.insert(0, "DejaVu Sans".to_string());
        }
        Self {
            db,
            families,
            loaded: HashSet::new(),
        }
    }

    pub fn families(&self) -> &[String] {
        &self.families
    }

    pub fn has_family(&self, family: &str) -> bool {
        self.families.iter().any(|f| f == family)
    }

    /// Returns the egui family to use for previewing `family`, installing the
    /// font on first use. Falls back to the proportional family.
    pub fn ensure(&mut self, ctx: &egui::Context, family: &str) -> FontFamily {
        if self.loaded.contains(family) {
            return FontFamily::Name(Arc::from(family));
        }
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        let Some(id) = self.db.query(&query) else {
            return FontFamily::Proportional;
        };
        let data = self.db.with_face_data(id, |bytes, index| {
            let mut font = FontData::from_owned(bytes.to_vec());
            font.index = index;
            font
        });
        let Some(font) = data else {
            return FontFamily::Proportional;
        };
        let name = format!("preview:{family}");
        ctx.add_font(FontInsert::new(
            &name,
            font,
            vec![InsertFontFamily {
                family: FontFamily::Name(Arc::from(family)),
                priority: FontPriority::Highest,
            }],
        ));
        self.loaded.insert(family.to_string());
        FontFamily::Name(Arc::from(family))
    }
}
