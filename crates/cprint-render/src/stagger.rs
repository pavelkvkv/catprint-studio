//! Half-dot preview of interlaced printer columns.
//!
//! The head prints two interleaved column groups at slightly different
//! heights. Those half-dots cannot be expressed in the 1-bit raster sent to
//! the printer, so this module only builds *preview* buffers on a 2× vertical
//! subrow grid. Machine output stays in nominal dots.
//!
//! Columns are counted from the left edge of the paper, not from the edge of
//! the print head: the calibrated pattern uses the same paper-local parity.

use crate::dither::bytes_per_row;
use crate::gray::GrayImage;

/// Which column group sits higher on the physical print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaggerPreview {
    Off,
    /// Display columns 1, 3, 5… (`x % 2 == 0`) are higher.
    OddHigher,
    /// Display columns 2, 4, 6… (`x % 2 == 1`) are higher.
    EvenHigher,
}

impl StaggerPreview {
    /// Vertical offset in subrows: 0 for the higher group, 1 for the lower.
    fn subrow_shift(self, x: u32) -> u32 {
        match self {
            Self::Off => 0,
            Self::OddHigher => u32::from(!x.is_multiple_of(2)),
            Self::EvenHigher => u32::from(x.is_multiple_of(2)),
        }
    }

    /// Stable suffix for texture ids: changing it forces an egui texture swap.
    pub fn variant(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::OddHigher => 1,
            Self::EvenHigher => 2,
        }
    }
}

/// A tall canvas cannot be expanded into `2 × height` subrows: the packed
/// raster is limited to `u16` rows, and downscaling a texture would sample
/// only one of the two subrows. In that case preview stays nominal.
pub fn stagger_preview_allowed(height_dots: u32, max_texture_side: u32) -> bool {
    let Some(doubled) = height_dots.checked_mul(2) else {
        return false;
    };
    doubled <= u16::MAX as u32 && doubled <= max_texture_side
}

/// Lifts the grayscale page onto the subrow grid.
///
/// A dot at row `y` has its centre at subrow `2y + shift(x)`. Values between
/// two rows are interpolated, so a uniform fill stays uniform and only slanted
/// or horizontal boundaries differ between neighbouring column parities.
pub fn stagger_gray(source: &GrayImage, mode: StaggerPreview) -> GrayImage {
    let height = source.height;
    let mut out = GrayImage::new_white(source.width, height.saturating_mul(2));
    if source.width == 0 || height == 0 {
        return out;
    }
    let last = height - 1;
    for t in 0..out.height {
        for x in 0..source.width {
            if mode == StaggerPreview::Off {
                out.set(x as i32, t as i32, source.get(x as i32, (t / 2) as i32));
                continue;
            }
            let subrow = t as i32 - mode.subrow_shift(x) as i32;
            let y0 = subrow.div_euclid(2).clamp(0, last as i32) as u32;
            let y1 = (y0 + 1).min(last);
            let value = if subrow.rem_euclid(2) == 0 {
                source.get(x as i32, y0 as i32)
            } else {
                let a = u16::from(source.get(x as i32, y0 as i32));
                let b = u16::from(source.get(x as i32, y1 as i32));
                (a + b).div_ceil(2) as u8
            };
            out.set(x as i32, t as i32, value);
        }
    }
    out
}

/// Leaves a two-subrow footprint for every ink dot so the preview keeps the
/// same ink area. A dot in row `y` covers subrows `2y+shift(x)` and the one
/// after it; the last subrow of the lowest row is clipped.
pub fn stagger_paper_bits(bits: &[u8], width: u32, height: u32, mode: StaggerPreview) -> Vec<u8> {
    let stride = bytes_per_row(width);
    let out_height = height.saturating_mul(2);
    let mut out = vec![0u8; stride * out_height as usize];
    if width == 0 || height == 0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let byte = bits[y as usize * stride + x as usize / 8];
            if byte & (0x80 >> (x % 8)) == 0 {
                continue;
            }
            let first = 2 * y + mode.subrow_shift(x);
            for t in first..=(first + 1).min(out_height - 1) {
                out[t as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(rows: &[&[u8]]) -> GrayImage {
        let width = rows[0].len() as u32;
        let mut img = GrayImage::new_white(width, rows.len() as u32);
        for (y, row) in rows.iter().enumerate() {
            for (x, value) in row.iter().enumerate() {
                img.set(x as i32, y as i32, *value);
            }
        }
        img
    }

    #[test]
    fn off_doubles_gray_rows_without_moving_them() {
        let src = gray(&[&[0, 255], &[255, 0]]);
        let out = stagger_gray(&src, StaggerPreview::Off);
        assert_eq!(out.height, 4);
        for y in 0..2 {
            let a = src.get(0, y);
            assert_eq!(out.get(0, 2 * y), a);
            assert_eq!(out.get(0, 2 * y + 1), a);
        }
        assert_eq!(out.get(1, 0), 255);
        assert_eq!(out.get(1, 2), 0);
    }

    #[test]
    fn gray_parities_differ_by_one_subrow_and_uniform_fill_is_unchanged() {
        let src = gray(&[&[0, 0], &[255, 255]]);
        let odd = stagger_gray(&src, StaggerPreview::OddHigher);
        let even = stagger_gray(&src, StaggerPreview::EvenHigher);
        // Upper half of the first dot: the lower group has already started
        // blending into the white row, the higher group has not.
        assert_eq!(odd.get(0, 1), 128);
        assert_eq!(odd.get(1, 1), 0);
        assert_eq!(even.get(0, 1), 0);
        assert_eq!(even.get(1, 1), 128);

        let solid = gray(&[&[17, 17], &[17, 17]]);
        for mode in [
            StaggerPreview::Off,
            StaggerPreview::OddHigher,
            StaggerPreview::EvenHigher,
        ] {
            let out = stagger_gray(&solid, mode);
            assert!(out.data.iter().all(|v| *v == 17));
        }
    }

    #[test]
    fn bits_keep_area_and_move_the_lower_parity_one_subrow_down() {
        let stride = bytes_per_row(2);
        let mut bits = vec![0u8; stride * 2];
        bits[0] = 0b1100_0000; // y=0, both columns inked
        let odd = stagger_paper_bits(&bits, 2, 2, StaggerPreview::OddHigher);
        let even = stagger_paper_bits(&bits, 2, 2, StaggerPreview::EvenHigher);
        assert_eq!(odd.len(), stride * 4);
        let both = 0b1100_0000;
        assert_eq!(odd[0], 0b1000_0000);
        assert_eq!(odd[1] & both, both);
        assert_eq!(odd[2], 0b0100_0000);
        assert_eq!(even[0], 0b0100_0000);
        assert_eq!(even[1] & both, both);
        assert_eq!(even[2], 0b1000_0000);
        assert_eq!(odd.iter().filter(|b| **b != 0).count(), 3);
    }

    #[test]
    fn vertical_line_is_continuous_except_for_the_first_subrow_of_the_lower_group() {
        let bits = vec![0x80; 3];
        let high = stagger_paper_bits(&bits, 1, 3, StaggerPreview::OddHigher);
        assert_eq!(high[0], 0x80); // x=0 is the higher group
        assert!(high[..6].iter().all(|b| *b == 0x80));
        let low = stagger_paper_bits(&bits, 1, 3, StaggerPreview::EvenHigher);
        assert_eq!(low[0], 0); // first subrow is outside the shifted footprint
        assert!(low[1..6].iter().all(|b| *b == 0x80));
    }

    #[test]
    fn paper_local_parity_is_independent_of_head_offset() {
        // One dot at paper x=0 must stay in the same column group after
        // packing/unpacking with either an even or an odd paper offset.
        let bits = vec![0b1000_0000];
        for offset in [0u32, 1, 3, 48] {
            let head = offset + 8;
            let packed = crate::pack_raster(&bits, 8, 1, head, offset, 8);
            let back = crate::unpack_paper_bits(&packed, head, offset, 8);
            assert_eq!(back, bits);
            // Two subrows per dot: 4 bytes for an 8-dot paper strip.
            let odd = stagger_paper_bits(&back, 8, 1, StaggerPreview::OddHigher);
            let even = stagger_paper_bits(&back, 8, 1, StaggerPreview::EvenHigher);
            assert_eq!(odd[0], 0b1000_0000, "offset={offset}");
            assert_eq!(odd[1], 0b1000_0000, "offset={offset}");
            assert_eq!(even[0], 0, "offset={offset}");
            assert_eq!(even[1], 0b1000_0000, "offset={offset}");
        }
    }

    #[test]
    fn tall_pages_keep_the_nominal_preview() {
        assert!(stagger_preview_allowed(1000, 8192));
        assert!(!stagger_preview_allowed(32768, 8192));
        assert!(!stagger_preview_allowed(1000, 128));
    }
}
