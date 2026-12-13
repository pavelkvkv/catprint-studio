//! Serializable scene-graph types.

use serde::{Deserialize, Serialize};

use crate::code::CodeObject;

pub type ObjectId = u64;
pub type AssetId = u64;

/// Minimum height of a text object in printer dots (≈1.5 mm at 203 dpi).
/// Enforced by the *resize command* in the editor, not by the model: an
/// explicit numeric input may go below this (with a warning).
pub const DEFAULT_MIN_TEXT_HEIGHT_DOTS: f32 = 12.0;

/// Position, size (printer dots) and orientation of an object.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Rotation around the centre, degrees clockwise.
    pub rotation_deg: f32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            rotation_deg: 0.0,
            flip_h: false,
            flip_v: false,
        }
    }
}

impl Transform {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w,
            h,
            ..Default::default()
        }
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// Axis-aligned bounding box after rotation around the centre.
    pub fn rotated_bounds(&self) -> (f32, f32, f32, f32) {
        let (cx, cy) = self.center();
        let rad = self.rotation_deg.to_radians();
        let (s, c) = rad.sin_cos();
        let hw = self.w * 0.5;
        let hh = self.h * 0.5;
        let ex = (hw * c).abs() + (hh * s).abs();
        let ey = (hw * s).abs() + (hh * c).abs();
        (cx - ex, cy - ey, cx + ex, cy + ey)
    }

    pub fn contains_point(&self, px: f32, py: f32) -> bool {
        let (cx, cy) = self.center();
        let rad = -self.rotation_deg.to_radians();
        let (s, c) = rad.sin_cos();
        let dx = px - cx;
        let dy = py - cy;
        let lx = dx * c - dy * s;
        let ly = dx * s + dy * c;
        lx.abs() <= self.w * 0.5 && ly.abs() <= self.h * 0.5
    }
}

/// Axis of a ruler guide. A vertical guide fixes `x`, a horizontal one `y`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuideAxis {
    Vertical,
    Horizontal,
}

/// Non-printing guide pulled out of a ruler. `coord` is in printer dots along
/// the axis and may be fractional; it can lie outside the paper until dropped.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// Stable identity: a drag keeps working even if undo replaces the list.
    pub id: u64,
    pub axis: GuideAxis,
    pub coord: f32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FontStyle {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl FontStyle {
    pub fn label(self) -> &'static str {
        match self {
            FontStyle::Regular => "Regular",
            FontStyle::Bold => "Bold",
            FontStyle::Italic => "Italic",
            FontStyle::BoldItalic => "Bold Italic",
        }
    }

    /// True when the style is served by the same font family file.
    pub fn is_bold(self) -> bool {
        matches!(self, FontStyle::Bold | FontStyle::BoldItalic)
    }

    pub fn is_italic(self) -> bool {
        matches!(self, FontStyle::Italic | FontStyle::BoldItalic)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BayerSize {
    N4,
    N8,
}

impl BayerSize {
    pub fn n(self) -> usize {
        match self {
            BayerSize::N4 => 4,
            BayerSize::N8 => 8,
        }
    }
}

/// Non-destructive tonal adjustments. Fixed application order:
/// brightness → contrast → gamma → invert.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct EffectStack {
    /// Additive offset in [-1, 1] (scaled by 255).
    pub brightness: f32,
    /// Contrast in [-1, 1]; factor = 1 + contrast.
    pub contrast: f32,
    /// Gamma exponent in [0.1, 4.0]; 1.0 = neutral.
    pub gamma: f32,
    pub invert: bool,
}

impl Default for EffectStack {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 0.0,
            gamma: 1.0,
            invert: false,
        }
    }
}

impl EffectStack {
    pub fn is_neutral(&self) -> bool {
        self.brightness == 0.0
            && self.contrast == 0.0
            && (self.gamma - 1.0).abs() < f32::EPSILON
            && !self.invert
    }

    pub fn sanitized(self) -> Self {
        Self {
            brightness: self.brightness.clamp(-1.0, 1.0),
            contrast: self.contrast.clamp(-1.0, 1.0),
            gamma: self.gamma.clamp(0.1, 4.0),
            invert: self.invert,
        }
    }
}

/// Quantisation settings used by the renderer.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum QuantSettings {
    Threshold {
        #[serde(default = "default_threshold")]
        threshold: u8,
    },
    FloydSteinberg {
        #[serde(default = "default_strength")]
        strength: f32,
    },
    Atkinson {
        #[serde(default = "default_strength")]
        strength: f32,
    },
    Bayer {
        size: BayerSize,
        #[serde(default = "default_strength")]
        strength: f32,
    },
}

fn default_threshold() -> u8 {
    128
}
fn default_strength() -> f32 {
    1.0
}

impl Default for QuantSettings {
    fn default() -> Self {
        QuantSettings::Threshold { threshold: 128 }
    }
}

impl QuantSettings {
    pub fn label(&self) -> &'static str {
        match self {
            QuantSettings::Threshold { .. } => "Порог",
            QuantSettings::FloydSteinberg { .. } => "Floyd–Steinberg",
            QuantSettings::Atkinson { .. } => "Atkinson",
            QuantSettings::Bayer {
                size: BayerSize::N4,
                ..
            } => "Bayer 4×4",
            QuantSettings::Bayer {
                size: BayerSize::N8,
                ..
            } => "Bayer 8×8",
        }
    }

    pub fn sanitized(self) -> Self {
        match self {
            QuantSettings::Threshold { threshold } => QuantSettings::Threshold {
                threshold: threshold.clamp(1, 254),
            },
            QuantSettings::FloydSteinberg { strength } => QuantSettings::FloydSteinberg {
                strength: strength.clamp(0.0, 1.0),
            },
            QuantSettings::Atkinson { strength } => QuantSettings::Atkinson {
                strength: strength.clamp(0.0, 1.0),
            },
            QuantSettings::Bayer { size, strength } => QuantSettings::Bayer {
                size,
                strength: strength.clamp(0.0, 1.0),
            },
        }
    }
}

/// One point of a paint stroke, in source-image pixel coordinates.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PaintPoint {
    pub x: f32,
    pub y: f32,
}

/// A non-destructive pencil/eraser stroke drawn over an image asset.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PaintStroke {
    pub points: Vec<PaintPoint>,
    /// Brush diameter in source pixels.
    pub size: f32,
    /// `true` paints white (eraser), `false` paints black.
    pub erase: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Crop {
    /// Whole-pixel size the renderer cuts out (rounded, at least 1×1).
    pub fn pixel_size(&self) -> (u32, u32) {
        (
            self.w.max(1.0).round().max(1.0) as u32,
            self.h.max(1.0).round().max(1.0) as u32,
        )
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TextObject {
    pub content: String,
    /// Family name as reported by fontconfig; resolved at render time.
    pub family: String,
    pub style: FontStyle,
    /// Line height source of truth, in printer dots.
    pub height_dots: f32,
    /// Wrap width for the text block; `None` = auto width.
    pub block_width_dots: Option<f32>,
    pub align: Align,
    /// Line advance multiplier (1.0 = font default height).
    pub line_spacing: f32,
    pub wrap: bool,
}

impl Default for TextObject {
    fn default() -> Self {
        Self {
            content: String::new(),
            family: "DejaVu Sans".to_string(),
            style: FontStyle::Regular,
            height_dots: 24.0,
            block_width_dots: None,
            align: Align::Left,
            line_spacing: 1.15,
            wrap: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rect,
    Line,
    Frame,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ShapeObject {
    pub shape: ShapeKind,
    pub stroke_dots: f32,
    /// Only meaningful for `Rect`.
    pub filled: bool,
}

impl Default for ShapeObject {
    fn default() -> Self {
        Self {
            shape: ShapeKind::Rect,
            stroke_dots: 1.0,
            filled: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ObjectKind {
    Image {
        asset_id: AssetId,
        #[serde(default)]
        crop: Option<Crop>,
        #[serde(default)]
        effects: EffectStack,
        #[serde(default)]
        quant: QuantSettings,
        /// Resample with nearest-neighbour even for a normal image (pixel art).
        #[serde(default)]
        nearest: bool,
        #[serde(default)]
        paint: Vec<PaintStroke>,
        /// "Пиксель в точку": `Some(k)` prints every source pixel as a k×k
        /// block of printer dots (nearest, no smoothing, threshold); `None`
        /// is a normal smoothed image. Additive field; old projects load as
        /// `None`.
        #[serde(default)]
        pixel_exact: Option<u32>,
    },
    Text(TextObject),
    Shape(ShapeObject),
    /// 1 source pixel = 1 printer dot, integer scale, nearest sampling.
    PixToPix {
        asset_id: AssetId,
        #[serde(default = "default_scale")]
        scale: u32,
        #[serde(default)]
        paint: Vec<PaintStroke>,
        /// White pixels are transparent: only painted strokes print. Additive
        /// field; old projects stay opaque.
        #[serde(default)]
        transparent: bool,
    },
    /// Machine-readable code: DataMatrix (square or rectangular ECC-200),
    /// QR, Micro QR, PDF417 and MicroPDF417.
    Code(CodeObject),
}

fn default_scale() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneObject {
    pub id: ObjectId,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub transform: Transform,
    #[serde(flatten)]
    pub kind: ObjectKind,
}

impl SceneObject {
    pub fn new(
        id: ObjectId,
        name: impl Into<String>,
        transform: Transform,
        kind: ObjectKind,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            locked: false,
            transform,
            kind,
        }
    }

    /// Integer dots-per-source-pixel for pixel-exact objects: Pix-to-pix
    /// layers and images in "Пиксель в точку" mode. `None` for everything
    /// whose print size follows `transform.w/h`.
    pub fn pixel_scale(&self) -> Option<u32> {
        match &self.kind {
            ObjectKind::PixToPix { scale, .. } => Some((*scale).clamp(1, 16)),
            ObjectKind::Image {
                pixel_exact: Some(k),
                ..
            } => Some((*k).clamp(1, 16)),
            _ => None,
        }
    }

    /// Source size in pixels that a pixel-exact object prints from: the asset
    /// size, or the (rounded) crop of an image. Matches the renderer, which
    /// pads an out-of-bounds crop with white rather than clipping it.
    pub fn pixel_source_size(&self, asset_w: u32, asset_h: u32) -> (u32, u32) {
        match &self.kind {
            ObjectKind::Image {
                crop: Some(crop), ..
            } => crop.pixel_size(),
            _ => (asset_w, asset_h),
        }
    }

    pub fn is_image_like(&self) -> bool {
        matches!(
            self.kind,
            ObjectKind::Image { .. } | ObjectKind::PixToPix { .. }
        )
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    #[default]
    Bw,
    Gray,
}

/// Packed 1-bit raster — the single contract between the editor and printer.
///
/// Rows are top-to-bottom in *printer buffer* order (i.e. after the 180°
/// rotation), `width_bytes` bytes per row, MSB first, bit 1 = black dot.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PackedRaster {
    pub width_bytes: u16,
    pub height_rows: u16,
    pub data: Vec<u8>,
}

impl PackedRaster {
    pub fn new(width_bytes: u16, height_rows: u16, data: Vec<u8>) -> Option<Self> {
        if width_bytes == 0
            || height_rows == 0
            || data.len() != width_bytes as usize * height_rows as usize
        {
            return None;
        }
        Some(Self {
            width_bytes,
            height_rows,
            data,
        })
    }

    pub fn width_dots(&self) -> u32 {
        self.width_bytes as u32 * 8
    }

    pub fn row(&self, r: usize) -> &[u8] {
        let stride = self.width_bytes as usize;
        &self.data[r * stride..(r + 1) * stride]
    }

    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|b| *b == 0)
    }

    pub fn ink_fraction(&self) -> f32 {
        if self.data.is_empty() {
            return 0.0;
        }
        let ones: u32 = self.data.iter().map(|b| b.count_ones()).sum();
        ones as f32 / (self.data.len() as f32 * 8.0)
    }
}
