//! Single render pipeline shared by preview and print.

use std::collections::HashMap;

use cprint_doc::{AssetId, Document, ObjectKind, OutputMode, PackedRaster, SceneObject, Transform};

use crate::dither::{bit_at, bytes_per_row, quantize_at};
use crate::effects::apply_effects;
use crate::error::RenderError;
use crate::gray::GrayImage;
use crate::pack::{mask_bits, pack_raster};
use crate::resize::{resize_gray, transform_gray, transform_gray_preserving, ResizeMode};
use crate::shape;
use crate::text::FontBook;

/// Geometry and quality settings of the output page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderParams {
    /// Physical print head width in dots (384 for E19A).
    pub head_width_dots: u32,
    /// Left inset of the printable paper strip inside the head.
    pub paper_offset_dots: u32,
    /// Width of the printable strip in dots.
    pub paper_width_dots: u32,
    /// Length of the page in dots.
    pub height_dots: u32,
    /// DPI of the active printer profile.
    pub dpi: f32,
    /// Readability threshold used by the editor for text warnings.
    pub min_text_height_dots: f32,
    /// Detect clipping by real ink pixels instead of object bounds (editor setting).
    pub clip_check_by_ink: bool,
}

impl Default for RenderParams {
    fn default() -> Self {
        Self {
            head_width_dots: 384,
            paper_offset_dots: 0,
            paper_width_dots: 384,
            height_dots: 960,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RenderWarning {
    ObjectClipped {
        id: u64,
        name: String,
    },
    FontMissing {
        family: String,
        fallback: String,
    },
    StrongUpscale {
        asset_id: u64,
        factor: f32,
    },
    DenseInk {
        fraction: f32,
    },
    /// The code's draft cannot be encoded; the object was skipped.
    CodeInvalid {
        id: u64,
        name: String,
    },
    EmptyCanvas,
    OutputModeUnsupported {
        mode: String,
    },
}

#[derive(Clone, Debug)]
pub struct RenderOutput {
    /// Grayscale preview of the printable paper area, before quantisation.
    pub original: GrayImage,
    /// Packed 1-bit raster sent to the printer.
    pub packed: PackedRaster,
    pub warnings: Vec<RenderWarning>,
    pub ink_fraction: f32,
    pub rows: u32,
}

/// Reusable renderer: owns the font registry and a cache of decoded assets.
pub struct Renderer {
    fonts: FontBook,
    /// Decoded assets keyed by id, each tagged with a hash of the encoded
    /// bytes it was decoded from. The hash check makes id reuse harmless:
    /// if a document hands an existing id to different bytes (undo rollback,
    /// a hand-edited project), the stale entry is re-decoded instead of
    /// silently rendering the old asset's pixels.
    assets: HashMap<AssetId, (u64, GrayImage)>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

/// Cheap content fingerprint for cache validation (not a security boundary).
fn asset_hash(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.len().hash(&mut hasher);
    hasher.write(data);
    hasher.finish()
}

/// Decodes an asset to grayscale, flattening alpha over white.
///
/// `to_luma8()` ignores the alpha channel, so a fully transparent black
/// pixel (0, 0, 0, 0) — e.g. the area outside the GIMP canvas inside an
/// oversized copied layer — would become opaque black ink. Flattening over
/// white maps transparent → white (no ink) and semi-transparent pixels to
/// proportional gray. Fully opaque pixels (alpha = 255) are unchanged, so
/// existing documents render byte-identically.
///
/// Known limitation: flattening happens before effects, so an inverted
/// transparent area would still print as ink; carrying an alpha plane
/// through the effect pipeline is a larger change.
fn flatten_to_gray(decoded: &image::DynamicImage) -> GrayImage {
    let la = decoded.to_luma_alpha8();
    let (width, height) = (la.width(), la.height());
    let mut gray = Vec::with_capacity(la.as_raw().len() / 2);
    for px in la.pixels() {
        let luma = px[0] as u32;
        let alpha = px[1] as u32;
        gray.push(((luma * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
    }
    GrayImage::from_raw(width, height, gray)
        .expect("luma-alpha buffer always matches its own dimensions")
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            fonts: FontBook::new(),
            assets: HashMap::new(),
        }
    }

    pub fn families(&self) -> Vec<String> {
        self.fonts.families()
    }

    pub fn font_book_mut(&mut self) -> &mut FontBook {
        &mut self.fonts
    }

    /// Drops the decoded version of an asset after its bytes have changed.
    pub fn invalidate_asset(&mut self, id: AssetId) {
        self.assets.remove(&id);
    }

    /// Drops all decoded assets. Must be called when the document changes,
    /// because asset ids restart from 1 in every project.
    pub fn clear_assets(&mut self) {
        self.assets.clear();
    }

    fn decode_asset(&mut self, id: AssetId, doc: &Document) -> Result<GrayImage, RenderError> {
        let asset = doc
            .asset(id)
            .ok_or_else(|| RenderError::Decode(format!("ассет {id} отсутствует в документе")))?;
        let hash = asset_hash(&asset.data);
        if let Some((cached_hash, image)) = self.assets.get(&id) {
            if *cached_hash == hash {
                return Ok(image.clone());
            }
        }
        let decoded = image::load_from_memory(&asset.data)?;
        let image = flatten_to_gray(&decoded);
        self.assets.insert(id, (hash, image.clone()));
        Ok(image)
    }

    pub fn render(
        &mut self,
        doc: &Document,
        params: &RenderParams,
    ) -> Result<RenderOutput, RenderError> {
        let head = params.head_width_dots;
        let height = params.height_dots;
        let offset = params.paper_offset_dots;
        if head == 0 || height == 0 {
            return Err(RenderError::BadParams(
                "ширина головки и высота должны быть больше нуля".into(),
            ));
        }
        if height > u16::MAX as u32 {
            return Err(RenderError::BadParams(format!(
                "высота {height} строк превышает формат растра (65535)"
            )));
        }
        if params.paper_width_dots == 0 || offset >= head {
            return Err(RenderError::BadParams(
                "бумага не пересекает печатаемую область головки".into(),
            ));
        }
        let paper_width = params.paper_width_dots.min(head - offset);
        let stride = bytes_per_row(head);

        // Logical print buffer spans the head; original only spans the paper.
        let mut ink = vec![0u8; stride * height as usize];
        let mut original = GrayImage::new_white(paper_width, height);
        let mut warnings = Vec::new();

        if doc.output_mode != OutputMode::Bw {
            warnings.push(RenderWarning::OutputModeUnsupported {
                mode: match doc.output_mode {
                    OutputMode::Bw => "bw".into(),
                    OutputMode::Gray => "gray".into(),
                },
            });
        }

        for object in doc.objects.iter().filter(|obj| obj.visible) {
            let (bx0, by0, bx1, by1) = object.transform.rotated_bounds();
            let bbox_outside =
                bx0 < 0.0 || by0 < 0.0 || bx1 > paper_width as f32 || by1 > height as f32;
            let ink_outside;
            match &object.kind {
                ObjectKind::Image {
                    asset_id,
                    crop,
                    effects,
                    quant,
                    nearest,
                    paint,
                    pixel_exact,
                } => {
                    let mut source = self.decode_asset(*asset_id, doc)?;
                    apply_paint(&mut source, paint);
                    let cropped = crop_image(&source, crop.as_ref());
                    ink_outside = if let Some(scale) = pixel_exact {
                        // "Пиксель в точку": identical to Pix-to-pix, opaque.
                        self.composite_pixel_exact(
                            object,
                            &cropped,
                            *asset_id,
                            *scale,
                            false,
                            &mut original,
                            &mut ink,
                            stride,
                            head,
                            height,
                            paper_width,
                            offset,
                            &mut warnings,
                        )?
                    } else {
                        self.composite_image(
                            object,
                            &cropped,
                            effects,
                            quant,
                            false,
                            *nearest,
                            false,
                            &mut original,
                            &mut ink,
                            stride,
                            head,
                            height,
                            paper_width,
                            offset,
                            &mut warnings,
                        )?
                    };
                }
                ObjectKind::PixToPix {
                    asset_id,
                    scale,
                    paint,
                    transparent,
                } => {
                    let mut source = self.decode_asset(*asset_id, doc)?;
                    apply_paint(&mut source, paint);
                    ink_outside = self.composite_pixel_exact(
                        object,
                        &source,
                        *asset_id,
                        *scale,
                        *transparent,
                        &mut original,
                        &mut ink,
                        stride,
                        head,
                        height,
                        paper_width,
                        offset,
                        &mut warnings,
                    )?;
                }
                ObjectKind::Code(code) => {
                    // A half-typed draft must not destroy the document: fall
                    // back to the last valid bytes, then warn and skip.
                    let bytes = code.resolve().unwrap_or_else(|_| code.bytes.clone());
                    if bytes.is_empty() {
                        warnings.push(RenderWarning::CodeInvalid {
                            id: object.id,
                            name: doc.display_name(object),
                        });
                        continue;
                    }
                    let raster = match crate::code::rasterize_code_rect(
                        code.symbology,
                        &bytes,
                        code.module_dots_x(),
                        code.module_dots_y(),
                        code.quiet_zone_modules,
                        code.qr_ec_level,
                        code.micro_qr_version,
                        code.data_matrix_symbol,
                    ) {
                        Ok(raster) => raster,
                        Err(_) => {
                            warnings.push(RenderWarning::CodeInvalid {
                                id: object.id,
                                name: doc.display_name(object),
                            });
                            continue;
                        }
                    };
                    let quant = cprint_doc::QuantSettings::Threshold { threshold: 128 };
                    let effects = cprint_doc::EffectStack::default();
                    ink_outside = self.composite_image(
                        object,
                        &raster,
                        &effects,
                        &quant,
                        true,
                        true,
                        false,
                        &mut original,
                        &mut ink,
                        stride,
                        head,
                        height,
                        paper_width,
                        offset,
                        &mut warnings,
                    )?;
                }
                ObjectKind::Text(text) => {
                    if !self.fonts.has_family(&text.family) {
                        warnings.push(RenderWarning::FontMissing {
                            family: text.family.clone(),
                            fallback: "DejaVu Sans".into(),
                        });
                    }
                    if text.height_dots < params.min_text_height_dots {
                        tracing::warn!(
                            height = text.height_dots,
                            minimum = params.min_text_height_dots,
                            "текст может быть нечитаем"
                        );
                    }
                    let raster = self.fonts.rasterize(text, params.dpi)?;
                    let transformed = transform_gray(
                        &raster.image,
                        raster.image.width,
                        raster.image.height,
                        &object.transform,
                        false,
                    );
                    ink_outside = clamp_ink_outside(
                        &transformed,
                        object.transform.x.round() as i32,
                        object.transform.y.round() as i32,
                        paper_width,
                        height,
                    );
                    composite_text_like(
                        &transformed,
                        &object.transform,
                        &mut original,
                        &mut ink,
                        stride,
                        head,
                        height,
                        paper_width,
                        offset,
                        true,
                    );
                }
                ObjectKind::Shape(shape_object) => {
                    let w = object.transform.w.round().max(1.0) as u32;
                    let h = object.transform.h.round().max(1.0) as u32;
                    let local = shape::rasterize(shape_object, w, h);
                    let transformed = transform_gray(&local, w, h, &object.transform, false);
                    ink_outside = clamp_ink_outside(
                        &transformed,
                        object.transform.x.round() as i32,
                        object.transform.y.round() as i32,
                        paper_width,
                        height,
                    );
                    composite_text_like(
                        &transformed,
                        &object.transform,
                        &mut original,
                        &mut ink,
                        stride,
                        head,
                        height,
                        paper_width,
                        offset,
                        true,
                    );
                }
            }
            let clipped = if params.clip_check_by_ink {
                ink_outside
            } else {
                bbox_outside
            };
            if clipped {
                warnings.push(RenderWarning::ObjectClipped {
                    id: object.id,
                    name: doc.display_name(object),
                });
            }
        }

        // Hard invariant: no dot outside the printable strip may be sent.
        mask_bits(&mut ink, stride, height, head, offset, paper_width);
        let paper_bits = paper_bits(&ink, stride, head, offset, paper_width, height);
        let packed = pack_raster(&paper_bits, paper_width, height, head, offset, paper_width);
        let ink_dots: u32 = paper_bits.iter().map(|b| b.count_ones()).sum();
        let ink_fraction = ink_dots as f32 / (paper_width as f32 * height as f32);
        if ink_fraction > 0.8 {
            warnings.push(RenderWarning::DenseInk {
                fraction: ink_fraction,
            });
        }
        if ink_fraction == 0.0 {
            warnings.push(RenderWarning::EmptyCanvas);
        }

        Ok(RenderOutput {
            original,
            packed,
            warnings,
            ink_fraction,
            rows: height,
        })
    }

    /// Pixel-exact compositing shared by Pix-to-pix layers and images in
    /// "Пиксель в точку" mode: every source pixel becomes a `scale`×`scale`
    /// block of printer dots (nearest, threshold 128, no tonal effects). The
    /// printed size follows the source × scale, not `transform.w/h`.
    #[allow(clippy::too_many_arguments)]
    fn composite_pixel_exact(
        &self,
        object: &SceneObject,
        source: &GrayImage,
        asset_id: AssetId,
        scale: u32,
        transparent_white: bool,
        original: &mut GrayImage,
        ink: &mut [u8],
        stride: usize,
        head: u32,
        height: u32,
        paper_width: u32,
        offset: u32,
        warnings: &mut Vec<RenderWarning>,
    ) -> Result<bool, RenderError> {
        let scale = scale.clamp(1, 16);
        if scale > 2 {
            warnings.push(RenderWarning::StrongUpscale {
                asset_id,
                factor: scale as f32,
            });
        }
        let scaled = resize_gray(
            source,
            source.width.saturating_mul(scale),
            source.height.saturating_mul(scale),
            ResizeMode::Nearest,
        );
        let quant = cprint_doc::QuantSettings::Threshold { threshold: 128 };
        let effects = cprint_doc::EffectStack::default();
        self.composite_image(
            object,
            &scaled,
            &effects,
            &quant,
            true,
            true,
            transparent_white,
            original,
            ink,
            stride,
            head,
            height,
            paper_width,
            offset,
            warnings,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_image(
        &self,
        object: &SceneObject,
        source: &GrayImage,
        effects: &cprint_doc::EffectStack,
        quant: &cprint_doc::QuantSettings,
        pix_to_pix: bool,
        nearest: bool,
        // White pixels leave the layers below untouched (transparent layer).
        transparent_white: bool,
        original: &mut GrayImage,
        ink: &mut [u8],
        stride: usize,
        head: u32,
        height: u32,
        paper_width: u32,
        offset: u32,
        warnings: &mut Vec<RenderWarning>,
    ) -> Result<bool, RenderError> {
        let local = source.clone();
        let (frame_w, frame_h) = if pix_to_pix {
            (local.width, local.height)
        } else {
            (
                object.transform.w.round().max(1.0) as u32,
                object.transform.h.round().max(1.0) as u32,
            )
        };
        // Codes and pix-to-pix art are rendered into the axis-aligned
        // bounding box of the rotated frame. A same-size frame would cut off
        // the corners of any non-right angle. Snap the trigonometric values so
        // exact 0/90/180/270 keep their previous integer dimensions.
        let rad = object.transform.rotation_deg.to_radians().abs();
        let snap = |v: f32| {
            if v < 1e-6 {
                0.0
            } else if (v - 1.0).abs() < 1e-6 {
                1.0
            } else {
                v
            }
        };
        let c = snap(rad.cos().abs());
        let s = snap(rad.sin().abs());
        let (target_w, target_h) = if pix_to_pix {
            let fw = frame_w as f32;
            let fh = frame_h as f32;
            (
                (fw * c + fh * s).ceil().max(1.0) as u32,
                (fw * s + fh * c).ceil().max(1.0) as u32,
            )
        } else {
            (frame_w, frame_h)
        };
        if !pix_to_pix && source.width > 0 && source.height > 0 {
            let factor =
                (frame_w as f32 / source.width as f32).max(frame_h as f32 / source.height as f32);
            if factor > 2.0 {
                if let ObjectKind::Image { asset_id, .. } = &object.kind {
                    warnings.push(RenderWarning::StrongUpscale {
                        asset_id: *asset_id,
                        factor,
                    });
                }
            }
        }
        let resized = if pix_to_pix || nearest {
            resize_gray(&local, frame_w, frame_h, ResizeMode::Nearest)
        } else if frame_w < local.width || frame_h < local.height {
            resize_gray(&local, frame_w, frame_h, ResizeMode::Area)
        } else {
            resize_gray(&local, frame_w, frame_h, ResizeMode::Bilinear)
        };
        let mut transformed = if pix_to_pix {
            transform_gray_preserving(&resized, target_w, target_h, &object.transform, true)
        } else {
            transform_gray(&resized, frame_w, frame_h, &object.transform, false)
        };
        // Tonal effects are applied after geometry (spec §5 order).
        apply_effects(&mut transformed, effects);
        let bit_stride = bytes_per_row(target_w);
        // The enlarged frame shares the unrotated centre, so its top-left
        // corner moves by half the difference between the sides.
        let (origin_x, origin_y) = if pix_to_pix {
            (
                object.transform.x + (frame_w as f32 - target_w as f32) * 0.5,
                object.transform.y + (frame_h as f32 - target_h as f32) * 0.5,
            )
        } else {
            (object.transform.x, object.transform.y)
        };
        let x0 = origin_x.round() as i32;
        let y0 = origin_y.round() as i32;
        let bits = quantize_at(&transformed, quant, x0, y0);
        let ink_outside = packed_ink_outside(
            &bits,
            bit_stride,
            target_w,
            target_h,
            x0,
            y0,
            paper_width,
            height,
        );
        for y in 0..target_h as i32 {
            let py = y0 + y;
            if py < 0 || py as u32 >= height {
                continue;
            }
            for x in 0..target_w as i32 {
                let px = x0 + x;
                if px < 0 || px as u32 >= paper_width {
                    continue;
                }
                let value = transformed.get(x, y);
                // A transparent layer prints strokes only: white pixels leave
                // the ink and grayscale already composited below untouched.
                if transparent_white && value == 255 {
                    continue;
                }
                original.set(px, py, value);
                let on = bit_at(&bits, bit_stride, x as usize, y as usize);
                set_ink_bit(ink, stride, head, offset + px as u32, py as u32, on);
            }
        }
        Ok(ink_outside)
    }
}

/// True when any 1-bit ink pixel of the object falls outside the paper area.
#[allow(clippy::too_many_arguments)]
fn packed_ink_outside(
    bits: &[u8],
    stride: usize,
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    paper_width: u32,
    paper_height: u32,
) -> bool {
    for y in 0..height {
        for x in 0..width {
            if !bit_at(bits, stride, x as usize, y as usize) {
                continue;
            }
            let gx = x0 + x as i32;
            let gy = y0 + y as i32;
            if gx < 0 || gy < 0 || gx >= paper_width as i32 || gy >= paper_height as i32 {
                return true;
            }
        }
    }
    false
}

/// Same check for a grayscale (text/shape) local raster.
fn clamp_ink_outside(
    img: &GrayImage,
    x0: i32,
    y0: i32,
    paper_width: u32,
    paper_height: u32,
) -> bool {
    for y in 0..img.height {
        for x in 0..img.width {
            if img.data[(y * img.width + x) as usize] >= 128 {
                continue;
            }
            let gx = x0 + x as i32;
            let gy = y0 + y as i32;
            if gx < 0 || gy < 0 || gx >= paper_width as i32 || gy >= paper_height as i32 {
                return true;
            }
        }
    }
    false
}

/// Rasterizes non-destructive pencil/eraser strokes into the source image.
fn apply_paint(img: &mut GrayImage, strokes: &[cprint_doc::PaintStroke]) {
    for stroke in strokes {
        if stroke.points.is_empty() {
            continue;
        }
        let value = if stroke.erase { 255 } else { 0 };
        let radius = (stroke.size.max(1.0) / 2.0).max(0.5);
        if stroke.points.len() == 1 {
            let p = stroke.points[0];
            stamp_disc(img, p.x, p.y, radius, value);
            continue;
        }
        for pair in stroke.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                stamp_disc(img, a.x + dx * t, a.y + dy * t, radius, value);
            }
        }
    }
}

fn stamp_disc(img: &mut GrayImage, cx: f32, cy: f32, radius: f32, value: u8) {
    let r = radius.max(0.5);
    let x0 = (cx - r).floor() as i32;
    let x1 = (cx + r).ceil() as i32;
    let y0 = (cy - r).floor() as i32;
    let y1 = (cy + r).ceil() as i32;
    let r2 = r * r;
    for y in y0..=y1 {
        if y < 0 || y as u32 >= img.height {
            continue;
        }
        for x in x0..=x1 {
            if x < 0 || x as u32 >= img.width {
                continue;
            }
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= r2 {
                if let Some(slot) = img
                    .data
                    .get_mut(y as usize * img.width as usize + x as usize)
                {
                    *slot = value;
                }
            }
        }
    }
}

fn crop_image(source: &GrayImage, crop: Option<&cprint_doc::Crop>) -> GrayImage {
    let Some(crop) = crop else {
        return source.clone();
    };
    let x = crop.x.max(0.0).round() as i32;
    let y = crop.y.max(0.0).round() as i32;
    let w = crop.w.max(1.0).round().max(1.0) as u32;
    let h = crop.h.max(1.0).round().max(1.0) as u32;
    source.sub_image(x, y, w, h)
}

fn set_ink_bit(ink: &mut [u8], stride: usize, head: u32, x: u32, y: u32, on: bool) {
    if x >= head.min(stride as u32 * 8) || ink.len() <= y as usize * stride + x as usize / 8 {
        return;
    }
    let index = y as usize * stride + x as usize / 8;
    let mask = 0x80 >> (x % 8);
    if on {
        ink[index] |= mask;
    } else {
        ink[index] &= !mask;
    }
}

/// Composites text and shapes: text darkens the original buffer and only sets
/// ink; shapes are opaque ink marks that never erase background dots.
#[allow(clippy::too_many_arguments)]
fn composite_text_like(
    raster: &GrayImage,
    transform: &Transform,
    original: &mut GrayImage,
    ink: &mut [u8],
    stride: usize,
    head: u32,
    height: u32,
    paper_width: u32,
    offset: u32,
    darken_original: bool,
) {
    let x0 = transform.x.round() as i32;
    let y0 = transform.y.round() as i32;
    for y in 0..raster.height as i32 {
        let py = y0 + y;
        if py < 0 || py as u32 >= height {
            continue;
        }
        for x in 0..raster.width as i32 {
            let px = x0 + x;
            if px < 0 || px as u32 >= paper_width {
                continue;
            }
            let gray = raster.get(x, y);
            if darken_original {
                let alpha = 255u8.saturating_sub(gray) as f32 / 255.0;
                let value = original.get(px, py) as f32 * (1.0 - alpha);
                original.set(px, py, value.round().clamp(0.0, 255.0) as u8);
            }
            if gray < 128 {
                set_ink_bit(ink, stride, head, offset + px as u32, py as u32, true);
            }
        }
    }
}

fn paper_bits(
    ink: &[u8],
    stride: usize,
    head: u32,
    offset: u32,
    paper_width: u32,
    height: u32,
) -> Vec<u8> {
    let width = paper_width.min(head.saturating_sub(offset));
    let out_stride = bytes_per_row(width);
    let mut out = vec![0u8; out_stride * height as usize];
    for y in 0..height as usize {
        for x in 0..width as usize {
            let src_x = offset as usize + x;
            if bit_at(ink, stride, src_x, y) {
                out[y * out_stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

/// Helper used by tests and the UI to validate the raster contract.
pub fn raster_is_valid(raster: &PackedRaster, head_width_dots: u32, height_dots: u32) -> bool {
    raster.width_dots() == head_width_dots
        && raster.height_rows == height_dots.min(u16::MAX as u32) as u16
        && raster.data.len() == raster.width_bytes as usize * raster.height_rows as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use cprint_doc::{
        EffectStack, QuantSettings, SceneObject, ShapeKind, ShapeObject, TextObject, Transform,
    };

    fn params() -> RenderParams {
        RenderParams {
            head_width_dots: 32,
            paper_offset_dots: 4,
            paper_width_dots: 16,
            height_dots: 16,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        }
    }

    fn frame_object() -> SceneObject {
        SceneObject::new(
            1,
            "Рамка",
            Transform::new(1.0, 2.0, 12.0, 8.0),
            ObjectKind::Shape(ShapeObject {
                shape: ShapeKind::Frame,
                stroke_dots: 1.0,
                filled: false,
            }),
        )
    }

    #[test]
    fn shape_frame_and_text_give_a_valid_raster() {
        let mut doc = Document::new();
        doc.add_object(frame_object());
        let text = TextObject {
            content: "Aa".into(),
            height_dots: 12.0,
            line_spacing: 1.0,
            ..TextObject::default()
        };
        doc.add_object(SceneObject::new(
            2,
            "Надпись",
            Transform::new(2.0, 10.0, 24.0, 12.0),
            ObjectKind::Text(text),
        ));
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(raster_is_valid(&out.packed, 32, 16));
        assert_eq!(out.packed.width_bytes, 4);
        assert_eq!(out.packed.height_rows, 16);
        assert_eq!(out.original.width, 16);
        assert_eq!(out.rows, 16);
        assert!(out.ink_fraction > 0.0);
        assert!(!out.warnings.contains(&RenderWarning::EmptyCanvas));
        assert!(!out.packed.is_empty());
    }

    #[test]
    fn object_outside_paper_is_reported() {
        let mut doc = Document::new();
        let mut object = frame_object();
        object.transform.x = -1.0;
        doc.add_object(object);
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(out.warnings.contains(&RenderWarning::ObjectClipped {
            id: 1,
            name: "Рамка".into()
        }));
    }

    #[test]
    fn empty_document_is_reported() {
        let doc = Document::new();
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(out.warnings.contains(&RenderWarning::EmptyCanvas));
        assert!(out.packed.is_empty());
        assert_eq!(out.ink_fraction, 0.0);
    }

    #[test]
    fn paper_mask_is_enforced_for_oversized_objects() {
        let mut doc = Document::new();
        let mut object = frame_object();
        object.transform.w = 40.0; // far beyond the 16-dot paper strip
        object.transform.x = 8.0;
        doc.add_object(object);
        let out = Renderer::new().render(&doc, &params()).unwrap();
        let head = params().head_width_dots;
        let lo = head - (params().paper_offset_dots + params().paper_width_dots);
        let hi = head - params().paper_offset_dots;
        for y in 0..params().height_dots as usize {
            let row = out.packed.row(y);
            for x in 0..head {
                let on = row[x as usize / 8] & (0x80 >> (x % 8)) != 0;
                assert!(!on || (lo..hi).contains(&x), "leak at x={x} y={y}");
            }
        }
        assert!(out.warnings.contains(&RenderWarning::ObjectClipped {
            id: 1,
            name: "Рамка".into()
        }));
    }

    #[test]
    fn dense_ink_and_unsupported_mode_are_reported() {
        let mut doc = Document::new();
        doc.output_mode = cprint_doc::OutputMode::Gray;
        doc.add_object(SceneObject::new(
            1,
            "Заливка",
            Transform::new(0.0, 0.0, 16.0, 16.0),
            ObjectKind::Shape(ShapeObject {
                shape: ShapeKind::Rect,
                stroke_dots: 1.0,
                filled: true,
            }),
        ));
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(
            out.original.data.iter().any(|v| *v < 128),
            "фигуры должны быть видны и в режиме «Оригинал»"
        );
        assert!(out
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::DenseInk { .. })));
        assert!(out
            .warnings
            .contains(&RenderWarning::OutputModeUnsupported {
                mode: "gray".into()
            }));
    }

    #[test]
    fn bad_params_are_rejected() {
        let mut bad = params();
        bad.head_width_dots = 0;
        assert!(Renderer::new().render(&Document::new(), &bad).is_err());
        let mut bad = params();
        bad.paper_width_dots = 0;
        assert!(Renderer::new().render(&Document::new(), &bad).is_err());
    }

    #[test]
    fn renderer_exposes_the_font_registry() {
        let mut renderer = Renderer::new();
        assert!(renderer.families().contains(&"DejaVu Sans".to_string()));
        assert!(renderer.font_book_mut().has_family("DejaVu Sans Mono"));
    }

    #[test]
    fn pix_to_pix_repeats_each_source_pixel_scale_times() {
        let source = image::GrayImage::from_raw(2, 2, vec![0, 255, 255, 0]).unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(source)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("пиксели", "pixels.png", 2, 2, bytes);
        doc.add_object(SceneObject::new(
            1,
            "Пиксели",
            // w/h are deliberately wrong: pix-to-pix must use source × scale.
            Transform::new(0.0, 0.0, 1.0, 1.0),
            ObjectKind::PixToPix {
                asset_id: asset,
                scale: 2,
                paint: Vec::new(),
                transparent: false,
            },
        ));
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert_eq!(out.original.get(0, 0), 0);
        assert_eq!(out.original.get(1, 1), 0);
        assert_eq!(out.original.get(2, 0), 255);
        assert_eq!(out.original.get(0, 2), 255);
    }

    #[test]
    fn pixel_exact_image_prints_k_by_k_blocks() {
        // Checkerboard 2×2: black, white / white, black.
        let source = image::GrayImage::from_raw(2, 2, vec![0, 255, 255, 0]).unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(source)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("пиксели", "pixels.png", 2, 2, bytes);
        doc.add_object(SceneObject::new(
            1,
            "Пиксели",
            Transform::new(2.0, 3.0, 4.0, 4.0),
            ObjectKind::Image {
                asset_id: asset,
                crop: None,
                // Smoothing settings must be ignored in pixel-exact mode.
                effects: EffectStack::default(),
                quant: QuantSettings::default(),
                nearest: false,
                paint: Vec::new(),
                pixel_exact: Some(2),
            },
        ));
        let p = params();
        let out = Renderer::new().render(&doc, &p).unwrap();
        let ink = |x: u32, y: u32| {
            // The packed raster is rotated 180° for the print head: paper
            // (x, y) lands at (head - 1 - (offset + x), height - 1 - y).
            let hx = p.head_width_dots - 1 - (p.paper_offset_dots + x);
            let hy = p.height_dots - 1 - y;
            out.packed.row(hy as usize)[hx as usize / 8] & (0x80 >> (hx % 8)) != 0
        };
        let mut expected = Vec::new();
        for y in 0..16u32 {
            for x in 0..16u32 {
                let inside = (2..6).contains(&x) && (3..7).contains(&y);
                let black = inside && (((x - 2) / 2) + ((y - 3) / 2)) % 2 == 0;
                expected.push(black);
                assert_eq!(ink(x, y), black, "dot x={x} y={y}");
                let gray = out.original.get(x as i32, y as i32);
                if inside {
                    assert_eq!(gray, if black { 0 } else { 255 }, "gray x={x} y={y}");
                }
            }
        }
        assert_eq!(expected.iter().filter(|b| **b).count(), 8);
    }

    #[test]
    fn image_asset_is_decoded_cached_and_invalidatable() {
        let img = image::GrayImage::from_raw(2, 2, vec![0, 255, 128, 64]).unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("тест", "test.png", 2, 2, bytes);
        let object = SceneObject::new(
            1,
            "Картинка",
            Transform::new(0.0, 0.0, 4.0, 4.0),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 128 },
                nearest: false,
                paint: Vec::new(),
            },
        );
        let id = doc.add_object(object);
        let mut renderer = Renderer::new();
        let first = renderer.render(&doc, &params()).unwrap();
        let second = renderer.render(&doc, &params()).unwrap();
        assert_eq!(first.packed, second.packed);
        assert_eq!(doc.object(id).unwrap().name, "Картинка");
        renderer.invalidate_asset(asset);
        let third = renderer.render(&doc, &params()).unwrap();
        assert_eq!(first.packed, third.packed);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use cprint_doc::{Document, ObjectKind, SceneObject, Transform};

    fn png(gray: u8) -> Vec<u8> {
        let img = image::GrayImage::from_pixel(2, 2, image::Luma([gray]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn clear_assets_prevents_cross_document_leak() {
        let mut renderer = Renderer::new();
        let params = RenderParams {
            head_width_dots: 16,
            paper_offset_dots: 0,
            paper_width_dots: 16,
            height_dots: 4,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let mut a = Document::new();
        let asset_a = a.add_asset("dark", "a.png", 2, 2, png(0));
        a.add_object(SceneObject::new(
            1,
            "a",
            Transform::new(0.0, 0.0, 2.0, 2.0),
            ObjectKind::Image {
                asset_id: asset_a,
                pixel_exact: None,
                crop: None,
                effects: Default::default(),
                quant: cprint_doc::QuantSettings::Threshold { threshold: 128 },
                nearest: false,
                paint: Vec::new(),
            },
        ));
        let first = renderer.render(&a, &params).unwrap();

        let mut b = Document::new();
        let asset_b = b.add_asset("white", "b.png", 2, 2, png(255));
        b.add_object(SceneObject::new(
            1,
            "b",
            Transform::new(0.0, 0.0, 2.0, 2.0),
            ObjectKind::Image {
                asset_id: asset_b,
                pixel_exact: None,
                crop: None,
                effects: Default::default(),
                quant: cprint_doc::QuantSettings::Threshold { threshold: 128 },
                nearest: false,
                paint: Vec::new(),
            },
        ));
        // Without clearing, the cached asset id 1 would leak the dark image.
        renderer.clear_assets();
        let second = renderer.render(&b, &params).unwrap();
        assert!(!first.packed.is_empty());
        assert!(second.packed.is_empty(), "white image must stay blank");
    }

    #[test]
    fn cache_detects_reused_id_without_clear() {
        let mut renderer = Renderer::new();
        let params = RenderParams {
            head_width_dots: 16,
            paper_offset_dots: 0,
            paper_width_dots: 16,
            height_dots: 4,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let make_doc = |gray: u8, name: &str| {
            let mut doc = Document::new();
            let asset = doc.add_asset(name, name, 2, 2, png(gray));
            doc.add_object(SceneObject::new(
                1,
                name,
                Transform::new(0.0, 0.0, 2.0, 2.0),
                ObjectKind::Image {
                    asset_id: asset,
                    pixel_exact: None,
                    crop: None,
                    effects: Default::default(),
                    quant: cprint_doc::QuantSettings::Threshold { threshold: 128 },
                    nearest: false,
                    paint: Vec::new(),
                },
            ));
            doc
        };
        // Both documents hand out asset id 1. The content-hash check must
        // refuse the stale (dark) cache entry for the white document even
        // when clear_assets was never called (undo id-rollback safety net).
        let dark = renderer.render(&make_doc(0, "dark"), &params).unwrap();
        let white = renderer.render(&make_doc(255, "white"), &params).unwrap();
        assert!(!dark.packed.is_empty());
        assert!(white.packed.is_empty(), "white image must stay blank");
    }

    #[test]
    fn transparent_pixels_flatten_to_white_not_black() {
        // RGBA pixels: transparent black, opaque black, half-transparent
        // black, transparent white. Flattened over white they must become
        // [255, 0, 128, 255] — never opaque black for the transparent ones.
        let img = image::RgbaImage::from_raw(
            4,
            1,
            vec![
                0, 0, 0, 0, //
                0, 0, 0, 255, //
                0, 0, 0, 128, //
                255, 255, 255, 0,
            ],
        )
        .unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();

        let params = RenderParams {
            head_width_dots: 16,
            paper_offset_dots: 0,
            paper_width_dots: 16,
            height_dots: 1,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: false,
        };
        let mut doc = Document::new();
        let asset = doc.add_asset("rgba", "rgba.png", 4, 1, bytes);
        doc.add_object(SceneObject::new(
            1,
            "rgba",
            Transform::new(0.0, 0.0, 4.0, 1.0),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: Default::default(),
                quant: cprint_doc::QuantSettings::Threshold { threshold: 128 },
                nearest: true,
                paint: Vec::new(),
            },
        ));
        let out = Renderer::new().render(&doc, &params).unwrap();
        let row: Vec<u8> = (0i32..4).map(|x| out.original.get(x, 0)).collect();
        // (0*128 + 255*127 + 127) / 255 = 127 for the half-transparent pixel.
        assert_eq!(row, vec![255, 0, 127, 255]);
    }
}

#[cfg(test)]
mod catprinter_render_golden {
    use super::*;
    use cprint_doc::{Document, EffectStack, ObjectKind, QuantSettings, SceneObject, Transform};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn rendered_raster_matches_catprinter_py() {
        let w = 384u32;
        let h = 2u32;
        let mut img = GrayImage::new_white(w, h);
        let black = [
            (0u32, 0u32),
            (2, 0),
            (5, 0),
            (100, 0),
            (376, 0),
            (383, 0),
            (1, 1),
            (200, 1),
            (376, 1),
        ];
        for (x, y) in black {
            img.set(x as i32, y as i32, 0);
        }
        let luma = img.to_luma();
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(luma)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("golden", "golden.png", w, h, png);
        doc.add_object(SceneObject::new(
            1,
            "golden",
            Transform::new(0.0, 0.0, w as f32, h as f32),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 128 },
                nearest: true,
                paint: Vec::new(),
            },
        ));
        let params = RenderParams {
            head_width_dots: 384,
            paper_offset_dots: 0,
            paper_width_dots: 384,
            height_dots: h,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let out = Renderer::new().render(&doc, &params).unwrap();
        let expected = unhex("010000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000002810000000000000000000000000000000000000000000000000000000000000000000010000000000000000000000025");
        assert_eq!(out.packed.data, expected);
    }

    #[test]
    fn area_resize_reaches_the_full_render_pipeline() {
        // 4×4 ramp → 3×3 object with Area sampling. The per-pixel weights
        // must survive resize, transform, effects and packing; a regression
        // in any of those links changes the golden bytes below.
        let mut img = GrayImage::new_white(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                img.set(x, y, (60 * x + 20 * y) as u8);
            }
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img.to_luma())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("ramp", "ramp.png", 4, 4, png);
        doc.add_object(SceneObject::new(
            1,
            "ramp",
            Transform::new(0.0, 0.0, 3.0, 3.0),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 124 },
                nearest: false,
                paint: Vec::new(),
            },
        ));
        let params = RenderParams {
            head_width_dots: 8,
            paper_offset_dots: 0,
            paper_width_dots: 8,
            height_dots: 3,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let out = Renderer::new().render(&doc, &params).unwrap();
        let rows: Vec<Vec<u8>> = (0..3)
            .map(|y| (0..3).map(|x| out.original.get(x, y)).collect())
            .collect();
        assert_eq!(
            rows,
            vec![vec![20, 95, 170], vec![45, 120, 195], vec![70, 145, 220]]
        );
        assert_eq!(out.packed.data, vec![0x01, 0x03, 0x03]);
    }
}

#[cfg(test)]
mod clipping_tests {
    use super::*;
    use cprint_doc::{Document, EffectStack, ObjectKind, QuantSettings, SceneObject, Transform};

    fn doc_with_offset_image() -> Document {
        // 20×10 image: white margins, a black 2×2 square in the middle.
        let mut img = GrayImage::new_white(20, 10);
        for y in 0..2 {
            for x in 10..12 {
                img.set(x, y, 0);
            }
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img.to_luma())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut doc = Document::new();
        let asset = doc.add_asset("margins", "m.png", 20, 10, png);
        doc.add_object(SceneObject::new(
            1,
            "margins",
            Transform::new(-10.0, 0.0, 20.0, 10.0),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 128 },
                nearest: true,
                paint: Vec::new(),
            },
        ));
        doc
    }

    #[test]
    fn ink_clipping_ignores_white_outside_area() {
        let doc = doc_with_offset_image();
        let mut params = RenderParams {
            head_width_dots: 32,
            paper_offset_dots: 0,
            paper_width_dots: 16,
            height_dots: 16,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let out = Renderer::new().render(&doc, &params).unwrap();
        assert!(
            !out.warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::ObjectClipped { .. })),
            "white pixels outside the paper must not count as clipping"
        );
        assert!(!out.packed.is_empty());

        params.clip_check_by_ink = false;
        let out = Renderer::new().render(&doc, &params).unwrap();
        assert!(
            out.warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::ObjectClipped { .. })),
            "bbox mode must still report the object bounds"
        );
    }
}

#[cfg(test)]
mod paint_tests {
    use super::*;
    use cprint_doc::{
        Document, EffectStack, ObjectKind, PaintPoint, PaintStroke, QuantSettings, SceneObject,
        Transform,
    };

    fn png_white(w: u32, h: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(w, h, image::Luma([255])))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn png_luma(w: u32, h: u32, value: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(w, h, image::Luma([value])))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn transparent_pix_to_pix_prints_only_its_strokes() {
        let mut doc = Document::new();
        let background = doc.add_asset("bg", "bg.png", 16, 16, png_luma(16, 16, 0));
        doc.add_object(SceneObject::new(
            0,
            "Фон",
            Transform::new(0.0, 0.0, 100.0, 100.0),
            ObjectKind::Image {
                asset_id: background,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 128 },
                nearest: true,
                paint: Vec::new(),
            },
        ));
        let layer = doc.add_asset("layer", "layer.png", 8, 8, png_luma(8, 8, 255));
        doc.add_object(SceneObject::new(
            1,
            "Слой",
            Transform::new(0.0, 0.0, 64.0, 64.0),
            ObjectKind::PixToPix {
                asset_id: layer,
                scale: 8,
                paint: Vec::new(),
                transparent: true,
            },
        ));
        let out = Renderer::new()
            .render(&doc, &RenderParams::default())
            .unwrap();
        assert_eq!(
            out.original.get(5, 5),
            0,
            "a transparent white layer must not cover the object below"
        );

        // Switching the property to the opaque white background covers it.
        if let ObjectKind::PixToPix { transparent, .. } = &mut doc.objects[1].kind {
            *transparent = false;
        }
        let out = Renderer::new()
            .render(&doc, &RenderParams::default())
            .unwrap();
        assert_eq!(out.original.get(5, 5), 255);
    }

    #[test]
    fn pencil_and_eraser_strokes_change_the_raster() {
        let mut doc = Document::new();
        let asset = doc.add_asset("canvas", "c.png", 16, 16, png_white(16, 16));
        let stroke = PaintStroke {
            points: vec![
                PaintPoint { x: 2.0, y: 8.0 },
                PaintPoint { x: 14.0, y: 8.0 },
            ],
            size: 3.0,
            erase: false,
        };
        let id = doc.add_object(SceneObject::new(
            1,
            "canvas",
            Transform::new(0.0, 0.0, 16.0, 16.0),
            ObjectKind::Image {
                asset_id: asset,
                pixel_exact: None,
                crop: None,
                effects: EffectStack::default(),
                quant: QuantSettings::Threshold { threshold: 128 },
                nearest: true,
                paint: vec![stroke],
            },
        ));
        let params = RenderParams {
            head_width_dots: 16,
            paper_offset_dots: 0,
            paper_width_dots: 16,
            height_dots: 16,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        };
        let out = Renderer::new().render(&doc, &params).unwrap();
        assert!(!out.packed.is_empty(), "pencil stroke must produce ink");

        if let Some(obj) = doc.object_mut(id) {
            if let ObjectKind::Image { paint, .. } = &mut obj.kind {
                paint[0].erase = true;
            }
        }
        let out = Renderer::new().render(&doc, &params).unwrap();
        assert!(out.packed.is_empty(), "eraser must clear the stroke");
    }
}

#[cfg(test)]
mod code_render_tests {
    use super::*;
    use cprint_doc::{
        CodeObject, CodeSymbology, Document, MicroQrVersion, QrEcLevel, SceneObject, Transform,
    };

    fn params() -> RenderParams {
        RenderParams {
            head_width_dots: 384,
            paper_offset_dots: 16,
            paper_width_dots: 384,
            height_dots: 256,
            dpi: 203.0,
            min_text_height_dots: 12.0,
            clip_check_by_ink: true,
        }
    }

    fn doc_with_code(input: &str, bytes: Vec<u8>, module_dots: u32) -> Document {
        let code = CodeObject {
            input: input.into(),
            bytes,
            module_dots,
            ..Default::default()
        };
        let mut doc = Document::new();
        doc.add_object(SceneObject::new(
            1,
            "Код",
            Transform::new(20.0, 20.0, 90.0, 90.0),
            ObjectKind::Code(code),
        ));
        doc
    }

    #[test]
    fn code_reaches_the_shared_packaging_pipeline() {
        let doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(!out.packed.is_empty());
        assert!(raster_is_valid(&out.packed, 384, 256));
        assert!(
            !out.warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })),
            "a valid code must not produce a warning"
        );
        assert!(out.original.data.contains(&0));
    }

    #[test]
    fn code_larger_than_the_paper_is_clipped_not_rejected() {
        // 12 modules + two quiet modules × 40 dots = 560 dots per side,
        // beyond both the 384-dot head and the 256-dot page.
        let doc = doc_with_code("HELLO", b"HELLO".to_vec(), 40);
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(!out.packed.is_empty());
        assert!(raster_is_valid(&out.packed, 384, 256));
        assert!(!out
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
        assert!(
            out.warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::ObjectClipped { .. })),
            "the user must be told the code is partly outside the paper"
        );
        assert!(out.original.data.contains(&0));
    }

    #[test]
    fn rectangular_data_matrix_reaches_the_shared_packaging_pipeline() {
        let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.data_matrix_symbol = cprint_doc::DataMatrixSymbol::Rect8x18;
        }
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(!out.packed.is_empty());
        assert!(raster_is_valid(&out.packed, 384, 256));
        assert!(!out
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
        let raster = crate::code::rasterize_code_with_symbol(
            cprint_doc::CodeSymbology::DataMatrix,
            b"HELLO",
            2,
            1,
            cprint_doc::QrEcLevel::M,
            cprint_doc::MicroQrVersion::Auto,
            cprint_doc::DataMatrixSymbol::Rect8x18,
        )
        .unwrap();
        assert!(raster.width > raster.height);
    }

    #[test]
    fn quarter_turn_of_a_rectangular_code_keeps_all_modules() {
        let mut straight = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        if let ObjectKind::Code(code) = &mut straight.objects[0].kind {
            code.data_matrix_symbol = cprint_doc::DataMatrixSymbol::Rect8x18;
        }
        let base = Renderer::new().render(&straight, &params()).unwrap();
        let ink = |out: &RenderOutput| out.packed.data.iter().map(|b| b.count_ones()).sum::<u32>();
        let ink_base = ink(&base);
        assert!(ink_base > 0);

        for angle in [90.0, 270.0] {
            let mut rotated = straight.clone();
            rotated.objects[0].transform.rotation_deg = angle;
            let out = Renderer::new().render(&rotated, &params()).unwrap();
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
            assert_eq!(ink(&out), ink_base, "{angle}° must not clip modules");
            let mut min_x = u32::MAX;
            let mut max_x = 0;
            let mut min_y = u32::MAX;
            let mut max_y = 0;
            for y in 0..out.original.height {
                for x in 0..out.original.width {
                    if out.original.get(x as i32, y as i32) == 0 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(
                max_y - min_y > max_x - min_x,
                "{angle}° raster must be taller than wide"
            );
        }
    }

    #[test]
    fn arbitrary_rotation_of_a_rectangular_code_keeps_all_modules() {
        let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.data_matrix_symbol = cprint_doc::DataMatrixSymbol::Rect8x18;
        }
        let base = Renderer::new().render(&doc, &params()).unwrap();
        let ink = |out: &RenderOutput| out.packed.data.iter().map(|b| b.count_ones()).sum::<u32>();
        let ink_base = ink(&base);
        assert!(ink_base > 0);

        for angle in [30.0, -30.0, 137.0] {
            let mut rotated = doc.clone();
            rotated.objects[0].transform.rotation_deg = angle;
            let out = Renderer::new().render(&rotated, &params()).unwrap();
            let kept = ink(&out) as f32 / ink_base as f32;
            assert!(
                (0.95..=1.05).contains(&kept),
                "{angle}° kept only {kept:.3} of the ink; the rotated frame clipped modules"
            );
        }
    }

    #[test]
    fn both_pdf417_families_reach_the_shared_packaging_pipeline() {
        for symbology in [
            cprint_doc::CodeSymbology::Pdf417,
            cprint_doc::CodeSymbology::MicroPdf417,
        ] {
            let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
            if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
                code.symbology = symbology;
            }
            let out = Renderer::new().render(&doc, &params()).unwrap();
            assert!(!out.packed.is_empty(), "{symbology:?}");
            assert!(raster_is_valid(&out.packed, 384, 256));
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
            assert!(out.original.data.contains(&0));
        }
    }

    #[test]
    fn non_utf8_pdf417_warns_without_panicking() {
        let mut doc = doc_with_code("", vec![0xff, 0xfe], 2);
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.symbology = cprint_doc::CodeSymbology::Pdf417;
        }
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(out.packed.is_empty());
        assert!(out
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
    }

    #[test]
    fn arbitrary_rotation_keeps_the_code_centred() {
        let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.data_matrix_symbol = cprint_doc::DataMatrixSymbol::Rect8x18;
        }
        let x = doc.objects[0].transform.x;
        let y = doc.objects[0].transform.y;
        // 40×20 raster, so the unrotated frame centre is (x+20, y+10).
        doc.objects[0].transform.w = 40.0;
        doc.objects[0].transform.h = 20.0;
        doc.objects[0].transform.rotation_deg = 30.0;
        let out = Renderer::new().render(&doc, &params()).unwrap();
        let mut min_x = u32::MAX;
        let mut max_x = 0;
        let mut min_y = u32::MAX;
        let mut max_y = 0;
        for row in 0..out.original.height {
            for col in 0..out.original.width {
                if out.original.get(col as i32, row as i32) == 0 {
                    min_x = min_x.min(col);
                    max_x = max_x.max(col);
                    min_y = min_y.min(row);
                    max_y = max_y.max(row);
                }
            }
        }
        assert!(((min_x + max_x) as f32 * 0.5 - (x + 20.0)).abs() <= 1.0);
        assert!(((min_y + max_y) as f32 * 0.5 - (y + 10.0)).abs() <= 1.0);
    }

    #[test]
    fn invalid_draft_keeps_last_valid_raster_and_warns_when_no_bytes() {
        let valid = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
        let first = Renderer::new().render(&valid, &params()).unwrap();
        let mut invalid = doc_with_code("CAF", b"HELLO".to_vec(), 2);
        let second = Renderer::new().render(&invalid, &params()).unwrap();
        // A half-typed draft still prints the last valid bytes, silently.
        assert_eq!(first.packed.data, second.packed.data);
        assert!(!second
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
        invalid = doc_with_code("", Vec::new(), 2);
        let empty = Renderer::new().render(&invalid, &params()).unwrap();
        assert!(empty.packed.is_empty());
        assert!(empty
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
    }

    #[test]
    fn larger_modules_produce_more_ink() {
        let small = Renderer::new()
            .render(&doc_with_code("HELLO", b"HELLO".to_vec(), 1), &params())
            .unwrap();
        let large = Renderer::new()
            .render(&doc_with_code("HELLO", b"HELLO".to_vec(), 3), &params())
            .unwrap();
        let ink = |out: &RenderOutput| out.packed.data.iter().map(|b| b.count_ones()).sum::<u32>();
        assert!(ink(&large) > ink(&small));
    }

    #[test]
    fn qr_and_micro_qr_reach_the_shared_packaging_pipeline() {
        for (symbology, level, version) in [
            (CodeSymbology::Qr, QrEcLevel::M, MicroQrVersion::Auto),
            (CodeSymbology::MicroQr, QrEcLevel::L, MicroQrVersion::M3),
        ] {
            let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
            if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
                code.symbology = symbology;
                code.qr_ec_level = level;
                code.micro_qr_version = version;
            }
            let out = Renderer::new().render(&doc, &params()).unwrap();
            assert!(!out.packed.is_empty(), "{symbology:?} must produce ink");
            assert!(raster_is_valid(&out.packed, 384, 256));
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
        }
    }

    #[test]
    fn code128_and_aztec_reach_the_shared_packaging_pipeline() {
        for symbology in [CodeSymbology::Code128, CodeSymbology::Aztec] {
            let mut doc = doc_with_code("HELLO", b"HELLO".to_vec(), 2);
            if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
                code.symbology = symbology;
            }
            let out = Renderer::new().render(&doc, &params()).unwrap();
            assert!(!out.packed.is_empty(), "{symbology:?} must produce ink");
            assert!(raster_is_valid(&out.packed, 384, 256));
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
        }
    }

    #[test]
    fn non_ascii_code128_warns_without_panicking() {
        let payload = "тест";
        let mut doc = doc_with_code(payload, payload.as_bytes().to_vec(), 2);
        if let ObjectKind::Code(code) = &mut doc.objects[0].kind {
            code.symbology = CodeSymbology::Code128;
        }
        let out = Renderer::new().render(&doc, &params()).unwrap();
        assert!(out.packed.is_empty());
        assert!(out
            .warnings
            .iter()
            .any(|w| matches!(w, RenderWarning::CodeInvalid { .. })));
    }
}
