//! Paper mask and 180°-rotated MSB-first raster packing.
//!
//! The renderer keeps a logical head-width buffer: content lives at
//! `paper_offset_dots`, and no bit outside the printable paper strip may ever
//! reach the printer. [`pack_raster`] builds that logical buffer from a
//! paper-local 1-bit image, applies the mask, then reverses each row and the
//! row order, as required by the ESC/POS `GS v 0` command in `catprinter.py`.

use cprint_doc::PackedRaster;

use crate::dither::bytes_per_row;

const MAX_ROWS: u32 = u16::MAX as u32;
const MAX_HEAD_DOTS: u32 = (u16::MAX as u32 / 8) * 8;

fn bit(value: u8, x: u32) -> bool {
    (value & (0x80 >> (x % 8))) != 0
}

/// Clears every bit of a logical head-width raster outside the paper strip.
/// Works on packed rows of `stride = ceil(head_width_dots / 8)` bytes.
pub fn mask_bits(
    bits: &mut [u8],
    stride: usize,
    height: u32,
    head_width_dots: u32,
    paper_offset_dots: u32,
    paper_width_dots: u32,
) {
    if stride == 0 || height == 0 {
        return;
    }
    let end = paper_offset_dots
        .saturating_add(paper_width_dots.min(head_width_dots.saturating_sub(paper_offset_dots)))
        .min(head_width_dots);
    for y in 0..height as usize {
        let base = y * stride;
        if base >= bits.len() {
            break;
        }
        let row_len = stride.min(bits.len() - base);
        for b in 0..row_len {
            let first = (b * 8) as u32;
            let last = first + 7;
            if first >= paper_offset_dots && last < end {
                continue;
            }
            if last < paper_offset_dots || first >= end {
                bits[base + b] = 0;
                continue;
            }
            let mut keep = 0u8;
            for k in 0..8 {
                let pos = first + k;
                if pos >= paper_offset_dots && pos < end {
                    keep |= 0x80 >> k;
                }
            }
            bits[base + b] &= keep;
        }
    }
}

/// Packs a paper-local 1-bit raster into a full-head printer raster.
///
/// `bits` has `ceil(width / 8)` bytes per row and `height` rows, MSB first,
/// `1 = ink`. The returned raster is `ceil(head_width_dots / 8)` bytes wide and
/// contains the logical page rotated by 180°; bits outside the paper strip are
/// always zero.
pub fn pack_raster(
    bits: &[u8],
    width: u32,
    height: u32,
    head_width_dots: u32,
    paper_offset_dots: u32,
    paper_width_dots: u32,
) -> PackedRaster {
    let head = head_width_dots.clamp(1, MAX_HEAD_DOTS);
    let rows = height.clamp(1, MAX_ROWS);
    let head_bytes = bytes_per_row(head);
    let in_stride = bytes_per_row(width);
    let mut logical = vec![0u8; head_bytes * rows as usize];

    let paper_end = paper_offset_dots.saturating_add(paper_width_dots).min(head);
    let copy_w = paper_width_dots
        .min(width)
        .min(head.saturating_sub(paper_offset_dots));
    for y in 0..rows.min(height) as usize {
        for x in 0..copy_w as usize {
            if y * in_stride + x / 8 >= bits.len() {
                continue;
            }
            if bit(bits[y * in_stride + x / 8], x as u32) {
                let pos = paper_offset_dots + x as u32;
                if pos < paper_end {
                    logical[y * head_bytes + pos as usize / 8] |= 0x80 >> (pos % 8);
                }
            }
        }
    }
    mask_bits(
        &mut logical,
        head_bytes,
        rows,
        head,
        paper_offset_dots.min(head),
        paper_width_dots,
    );

    let mut packed = vec![0u8; head_bytes * rows as usize];
    for r in 0..rows as usize {
        let source_y = rows as usize - 1 - r;
        for x in 0..head {
            if bit(logical[source_y * head_bytes + x as usize / 8], x) {
                let pos = head - 1 - x;
                packed[r * head_bytes + pos as usize / 8] |= 0x80 >> (pos % 8);
            }
        }
    }
    // Sizes are clamped above, so construction is guaranteed; keep a safe
    // fallback rather than an unwrap in a library path.
    PackedRaster::new(head_bytes as u16, rows as u16, packed).unwrap_or(PackedRaster {
        width_bytes: 1,
        height_rows: 1,
        data: vec![0],
    })
}

/// Extracts paper-local 1-bit dots from an already packed printer raster.
///
/// This is the inverse of [`pack_raster`]: it undoes the 180° rotation and the
/// paper offset so preview post-processing can work in paper coordinates.
pub fn unpack_paper_bits(
    raster: &PackedRaster,
    head_width_dots: u32,
    paper_offset_dots: u32,
    paper_width_dots: u32,
) -> Vec<u8> {
    // `raster.width_dots()` is padded to whole bytes, so the original head
    // width must be supplied explicitly to undo the 180° rotation.
    let head = head_width_dots.clamp(1, MAX_HEAD_DOTS);
    let height = raster.height_rows as u32;
    let stride = bytes_per_row(paper_width_dots);
    let mut bits = vec![0u8; stride * height as usize];
    let copy_w = paper_width_dots
        .min(head)
        .min(head.saturating_sub(paper_offset_dots));
    for y in 0..height {
        let row = raster.row((height - 1 - y) as usize);
        for x in 0..copy_w {
            let px = head - 1 - (paper_offset_dots + x);
            if px as usize / 8 >= row.len() {
                continue; // a raster from older geometry must never crash the UI
            }
            if bit(row[px as usize / 8], px) {
                bits[y as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_8x2_template_with_offset_and_180_rotation() {
        // Paper rows: x0,x2 on the first row; x3 on the second row.
        let bits = vec![0b1010_0000, 0b0001_0000];
        let packed = pack_raster(&bits, 8, 2, 16, 4, 8);
        assert_eq!(packed.width_bytes, 2);
        assert_eq!(packed.height_rows, 2);
        // Logical row 1 has a dot at x=7 -> output row 0 has a dot at x=8
        // (MSB of the second byte).
        assert_eq!(packed.row(0), &[0x00, 0x80]);
        // Logical row 0 has dots at x=4 and x=6 -> output x=11 and x=9.
        assert_eq!(packed.row(1), &[0x00, 0x50]);
    }

    #[test]
    fn unpack_recovers_paper_bits_for_any_offset_parity() {
        for offset in [0u32, 1, 3, 48] {
            let head = offset + 8;
            let bits = vec![0b1010_0000, 0b0001_0000];
            let packed = pack_raster(&bits, 8, 2, head, offset, 8);
            assert_eq!(unpack_paper_bits(&packed, head, offset, 8), bits);
        }
    }

    #[test]
    fn unpack_with_stale_geometry_never_panics() {
        let packed = pack_raster(&[0b1010_0000, 0b0001_0000], 8, 2, 8, 0, 8);
        let stale = unpack_paper_bits(&packed, 768, 192, 8);
        assert_eq!(stale.len(), 2);
        assert_eq!(stale, vec![0, 0]);
    }

    #[test]
    fn full_head_without_offset_rotates_byte_order_too() {
        let bits = vec![0b1000_0001];
        let packed = pack_raster(&bits, 8, 1, 8, 0, 8);
        assert_eq!(packed.row(0), &[0b1000_0001]);
        let bits = vec![0b0100_0000];
        let packed = pack_raster(&bits, 8, 1, 8, 0, 8);
        assert_eq!(packed.row(0), &[0b0000_0010]);
    }

    #[test]
    fn non_multiple_of_eight_head_is_zero_padded() {
        // All 12 paper dots are set; the four padding bits stay zero.
        let packed = pack_raster(&[0xff, 0xf0], 12, 1, 12, 0, 12);
        assert_eq!(packed.width_bytes, 2);
        assert_eq!(packed.row(0), &[0xff, 0xf0]);
    }

    #[test]
    fn mask_never_leaks_bits_outside_the_paper() {
        // Deterministic sweep of offsets, widths and head sizes, including
        // paper strips that are narrower than the source and misaligned bytes.
        for head in [8u32, 12, 16, 24, 32, 384] {
            for offset in [0u32, 1, 3, 5, head / 2] {
                let width = (head - offset).max(1);
                let height = 5u32;
                let stride = bytes_per_row(width);
                let mut bits = vec![0xffu8; stride * height as usize];
                let packed = pack_raster(&bits, width, height, head, offset, width);
                let paper_end = offset + width;
                let lo = head.saturating_sub(paper_end);
                let hi = head.saturating_sub(offset);
                for y in 0..height as usize {
                    for x in 0..head {
                        let on = bit(packed.row(y)[x as usize / 8], x);
                        if x < lo || x >= hi {
                            assert!(!on, "leak at head={head} offset={offset} x={x}");
                        } else {
                            assert!(on, "lost paper bit at head={head} offset={offset} x={x}");
                        }
                    }
                }
                bits[0] = 0;
            }
        }
    }

    #[test]
    fn degenerate_sizes_still_yield_a_valid_raster() {
        let packed = pack_raster(&[], 0, 0, 0, 0, 0);
        assert_eq!(packed.width_bytes, 1);
        assert_eq!(packed.height_rows, 1);
        assert_eq!(packed.data.len(), 1);
        assert!(packed.is_empty());
    }
}

#[cfg(test)]
mod catprinter_golden {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Pattern: black pixels at (0,0),(2,0),(5,0),(100,0),(376,0),(383,0),
    /// (1,1),(200,1),(376,1) on a 384×2 page.
    fn expected() -> Vec<u8> {
        unhex("010000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000002810000000000000000000000000000000000000000000000000000000000000000000010000000000000000000000025")
    }

    #[test]
    fn packing_matches_catprinter_py() {
        let w = 384u32;
        let h = 2u32;
        let mut bits = vec![0u8; (w / 8) as usize * h as usize];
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
            bits[(y * (w / 8) + x / 8) as usize] |= 0x80 >> (x % 8);
        }
        let packed = pack_raster(&bits, w, h, 384, 0, 384);
        assert_eq!(packed.data, expected());
    }
}
