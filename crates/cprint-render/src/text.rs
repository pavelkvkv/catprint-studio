//! Font discovery and print-buffer text rasterization.
//!
//! The final print raster must be independent of the GUI renderer, so text is
//! rasterized with `fontdue` directly into the same grayscale convention as
//! images (`0` = ink, `255` = paper).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use cprint_doc::{Align, FontStyle, TextObject};
use fontdb::{Database, FaceInfo, Family, Query, Source, Style, Weight};
use fontdue::{Font, FontSettings};

use crate::error::RenderError;
use crate::gray::GrayImage;

const SANS_BYTES: &[u8] = include_bytes!("../assets/fonts/DejaVuSans.ttf");
const MONO_BYTES: &[u8] = include_bytes!("../assets/fonts/DejaVuSansMono.ttf");
const FALLBACK_FAMILY: &str = "DejaVu Sans";

/// A grayscale glyph raster plus its line count.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRaster {
    pub image: GrayImage,
    pub line_count: u32,
}

/// Font registry: embedded DejaVu fonts plus system faces discovered by `fontdb`.
pub struct FontBook {
    db: Database,
    bytes: HashMap<fontdb::ID, Arc<Vec<u8>>>,
    fonts: HashMap<fontdb::ID, Font>,
}

impl Default for FontBook {
    fn default() -> Self {
        Self::new()
    }
}

fn shared_database() -> &'static Database {
    static DATABASE: OnceLock<Database> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let mut db = Database::new();
        let sans = Arc::new(SANS_BYTES.to_vec());
        let mono = Arc::new(MONO_BYTES.to_vec());
        db.load_font_source(Source::Binary(sans.clone()));
        db.load_font_source(Source::Binary(mono.clone()));
        db.load_system_fonts();
        // Keep the Arcs alive: fontdb only stores a type-erased clone.
        let _ = (sans, mono);
        db
    })
}

impl FontBook {
    /// Loads the embedded fonts and scans the system font directories once.
    pub fn new() -> Self {
        let db = shared_database().clone();
        let mut bytes = HashMap::new();
        for face in db.faces() {
            match &face.source {
                Source::Binary(data) => {
                    bytes.insert(face.id, Arc::new(data.as_ref().as_ref().to_vec()));
                }
                Source::File(path) => {
                    if let Ok(data) = std::fs::read(path) {
                        bytes.insert(face.id, Arc::new(data));
                    }
                }
                Source::SharedFile(path, _) => {
                    if let Ok(data) = std::fs::read(path) {
                        bytes.insert(face.id, Arc::new(data));
                    }
                }
            }
        }
        Self {
            db,
            bytes,
            fonts: HashMap::new(),
        }
    }

    /// Sorted, unique family names available to the renderer.
    pub fn families(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .db
            .faces()
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Case-insensitive family lookup (a family can have localized aliases).
    pub fn has_family(&self, family: &str) -> bool {
        let needle = family.trim().to_lowercase();
        self.db.faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(&needle))
        })
    }

    fn face_id(&self, family: &str, style: FontStyle) -> Option<fontdb::ID> {
        let weight = if style.is_bold() {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let slant = if style.is_italic() {
            Style::Italic
        } else {
            Style::Normal
        };
        let requested = [Family::Name(family)];
        if let Some(id) = self.db.query(&Query {
            families: &requested,
            weight,
            style: slant,
            ..Query::default()
        }) {
            return Some(id);
        }
        let fallbacks = [
            Family::Name(FALLBACK_FAMILY),
            Family::Name("DejaVu Sans Mono"),
        ];
        self.db.query(&Query {
            families: &fallbacks,
            weight,
            style: slant,
            ..Query::default()
        })
    }

    fn font_data(&self, face: &FaceInfo) -> Result<Arc<Vec<u8>>, RenderError> {
        if let Some(data) = self.bytes.get(&face.id) {
            return Ok(data.clone());
        }
        match &face.source {
            Source::File(path) => std::fs::read(path)
                .map(Arc::new)
                .map_err(|e| RenderError::Font(format!("{}: {}", path.display(), e))),
            Source::Binary(data) => Ok(Arc::new(data.as_ref().as_ref().to_vec())),
            Source::SharedFile(path, data) => {
                let _ = path;
                Ok(Arc::new(data.as_ref().as_ref().to_vec()))
            }
        }
    }

    fn font_for(&mut self, family: &str, style: FontStyle) -> Result<&Font, RenderError> {
        let id = self
            .face_id(family, style)
            .ok_or_else(|| RenderError::Font(format!("гарнитура не найдена: {family}")))?;
        if !self.fonts.contains_key(&id) {
            let face = self
                .db
                .face(id)
                .ok_or_else(|| RenderError::Font("face id устарел".to_string()))?;
            let data = self.font_data(face)?;
            let settings = FontSettings {
                collection_index: face.index,
                ..FontSettings::default()
            };
            let font = Font::from_bytes(data.as_ref().as_ref(), settings)
                .map_err(|e| RenderError::Font(format!("{family}: {e:?}")))?;
            self.fonts.insert(id, font);
        }
        self.fonts
            .get(&id)
            .ok_or_else(|| RenderError::Font("шрифт не загрузился".to_string()))
    }

    /// Rasterizes a text object at its `height_dots` pixel size.
    ///
    /// `dpi` is accepted because callers know the active profile; the source of
    /// truth for the glyph size is already `height_dots` in printer dots.
    pub fn rasterize(&mut self, text: &TextObject, dpi: f32) -> Result<TextRaster, RenderError> {
        let _ = dpi;
        let px = text.height_dots.max(1.0);
        let line_advance = (text.height_dots * text.line_spacing).max(1.0);
        let font = self.font_for(&text.family, text.style)?;
        let raw_lines: Vec<String> = text
            .content
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect();
        let block_width = text.block_width_dots.filter(|w| *w > 0.0);
        let lines: Vec<String> = raw_lines
            .iter()
            .flat_map(|line| match (text.wrap, block_width) {
                (true, Some(width)) => wrap_line(font, line, px, width),
                _ => vec![line.clone()],
            })
            .collect();
        let line_count = lines.len() as u32;
        let measured: Vec<f32> = lines.iter().map(|line| measure(font, line, px)).collect();
        let width = match block_width {
            Some(w) => w.ceil().max(1.0) as u32,
            None => measured
                .iter()
                .copied()
                .fold(0.0f32, f32::max)
                .ceil()
                .max(1.0) as u32,
        };
        let height = (line_count as f32 * line_advance).ceil().max(1.0) as u32;
        let mut image = GrayImage::new_white(width, height);
        let baseline = px.round() as i32;

        for (index, line) in lines.iter().enumerate() {
            let line_w = measured[index];
            let mut pen = match text.align {
                Align::Left => 0.0,
                Align::Center => (width as f32 - line_w) * 0.5,
                Align::Right => width as f32 - line_w,
            };
            let baseline_y = baseline + (index as f32 * line_advance).round() as i32;
            for ch in line.chars() {
                let (metrics, coverage) = font.rasterize(ch, px);
                let gx = (pen + metrics.xmin as f32).round() as i32;
                let gy = baseline_y - (metrics.height as i32 + metrics.ymin);
                for row in 0..metrics.height {
                    for col in 0..metrics.width {
                        let value = coverage[row * metrics.width + col];
                        if value == 0 {
                            continue;
                        }
                        let x = gx + col as i32;
                        let y = gy + row as i32;
                        let dark = 255u8.saturating_sub(value);
                        if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                            let current = image.get(x, y);
                            if dark < current {
                                image.set(x, y, dark);
                            }
                        }
                    }
                }
                pen += metrics.advance_width;
            }
        }
        Ok(TextRaster { image, line_count })
    }
}

fn measure(font: &Font, text: &str, px: f32) -> f32 {
    text.chars()
        .map(|ch| font.metrics(ch, px).advance_width)
        .sum()
}

fn wrap_line(font: &Font, line: &str, px: f32, max_width: f32) -> Vec<String> {
    if line.is_empty() {
        return vec![String::new()];
    }
    let mut result = Vec::new();
    let mut current = String::new();
    for word in line.split_whitespace() {
        let word_width = measure(font, word, px);
        let current_width = measure(font, &current, px);
        let separator = if current.is_empty() {
            0.0
        } else {
            measure(font, " ", px)
        };
        if !current.is_empty() && current_width + separator + word_width > max_width {
            result.push(std::mem::take(&mut current));
        }
        if word_width > max_width {
            // Break a single overlong word by characters so no line exceeds the block.
            for ch in word.chars() {
                if measure(font, &format!("{current}{ch}"), px) > max_width && !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
                current.push(ch);
            }
        } else if !current.is_empty() {
            current.push(' ');
            current.push_str(word);
        } else {
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    if result.is_empty() {
        result.push(String::new());
    }
    result
}

/// Human-readable summary used in diagnostics and tests.
pub fn describe_fonts(book: &FontBook) -> String {
    let mut out = String::new();
    for family in book.families() {
        let _ = writeln!(&mut out, "{family}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(content: &str) -> TextObject {
        TextObject {
            content: content.to_string(),
            family: FALLBACK_FAMILY.to_string(),
            height_dots: 24.0,
            line_spacing: 1.0,
            wrap: false,
            ..TextObject::default()
        }
    }

    fn ink_bounds(img: &GrayImage) -> Option<(u32, u32)> {
        let mut min = u32::MAX;
        let mut max = 0;
        for y in 0..img.height {
            for x in 0..img.width {
                if img.get(x as i32, y as i32) < 128 {
                    min = min.min(x);
                    max = max.max(x);
                }
            }
        }
        (min != u32::MAX).then_some((min, max))
    }

    #[test]
    fn embedded_fonts_are_always_available() {
        let book = FontBook::new();
        assert!(book.has_family("DejaVu Sans"));
        assert!(book.has_family("DejaVu Sans Mono"));
        assert!(!book.has_family("No Such Font XYZ"));
        assert!(book.families().contains(&"DejaVu Sans".to_string()));
        assert!(!describe_fonts(&book).is_empty());
    }

    #[test]
    fn aa_produces_ink() {
        let mut book = FontBook::new();
        let raster = book.rasterize(&text("Aa"), 203.0).unwrap();
        assert_eq!(raster.line_count, 1);
        assert!(raster.image.count_ink(128) > 10);
        assert_eq!(raster.image.height, 24);
    }

    #[test]
    fn cyrillic_produces_ink() {
        let mut book = FontBook::new();
        let raster = book.rasterize(&text("Привет"), 203.0).unwrap();
        assert!(raster.image.count_ink(128) > 10);
    }

    #[test]
    fn two_lines_have_doubled_height() {
        let mut book = FontBook::new();
        let single = book.rasterize(&text("Aa"), 203.0).unwrap();
        let double = book.rasterize(&text("Aa\nBb"), 203.0).unwrap();
        assert_eq!(double.line_count, 2);
        assert_eq!(double.image.height, single.image.height * 2);
    }

    #[test]
    fn wrap_splits_a_long_sentence() {
        let mut book = FontBook::new();
        let mut obj = text("alpha beta gamma delta");
        obj.wrap = true;
        obj.block_width_dots = Some(70.0);
        let raster = book.rasterize(&obj, 203.0).unwrap();
        assert!(raster.line_count > 1, "line_count = {}", raster.line_count);
        assert_eq!(raster.image.width, 70);
    }

    #[test]
    fn right_alignment_shifts_ink_right() {
        let mut book = FontBook::new();
        let mut left = text("Aa");
        left.block_width_dots = Some(120.0);
        let mut right = left.clone();
        right.align = Align::Right;
        let left_ink = ink_bounds(&book.rasterize(&left, 203.0).unwrap().image).unwrap();
        let right_ink = ink_bounds(&book.rasterize(&right, 203.0).unwrap().image).unwrap();
        assert!(right_ink.0 > left_ink.0);
        assert!(right_ink.1 > left_ink.1);
    }

    #[test]
    fn unknown_family_falls_back_without_failing() {
        let mut book = FontBook::new();
        let mut obj = text("Aa");
        obj.family = "No Such Font XYZ".into();
        let raster = book.rasterize(&obj, 203.0).unwrap();
        assert!(raster.image.count_ink(128) > 10);
    }
}
