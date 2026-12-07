//! Calibration test patterns.
//!
//! Patterns are built as paper-local 1-bit bitmaps and packed through
//! [`crate::pack::pack_raster`], so they inherit the same paper mask and
//! 180-degree rotation as normal content. Nothing here bypasses the mask: a
//! calibration sheet can never put ink outside the configured paper strip.

use cprint_doc::PackedRaster;

use crate::pack::pack_raster;

/// Geometry used to lay out a calibration sheet on the current paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternGeometry {
    pub head_width_dots: u32,
    pub paper_offset_dots: u32,
    pub paper_width_dots: u32,
    pub dpi: f32,
}

impl PatternGeometry {
    fn dots_per_mm(&self) -> f32 {
        if self.dpi.is_finite() && self.dpi > 1.0 {
            self.dpi / 25.4
        } else {
            8.0
        }
    }

    pub fn mm_to_dots(&self, mm: f32) -> u32 {
        (mm.max(0.0) * self.dots_per_mm()).round() as u32
    }

    fn paper_width(&self) -> u32 {
        let head = self.head_width_dots.max(8);
        let available = head.saturating_sub(self.paper_offset_dots);
        self.paper_width_dots.min(available).min(head).max(1)
    }
}

struct Bitmap {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Bitmap {
    fn new(width: u32, height: u32) -> Self {
        let stride = width.div_ceil(8) as usize;
        Self {
            width,
            height,
            data: vec![0u8; stride * height as usize],
        }
    }

    fn set(&mut self, x: i32, y: i32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let stride = self.width.div_ceil(8) as usize;
        let index = y as usize * stride + x as usize / 8;
        self.data[index] |= 0x80 >> (x as usize % 8);
    }

    fn horizontal(&mut self, x0: u32, x1: u32, y: u32, thickness: u32) {
        if x1 <= x0 {
            return;
        }
        for dy in 0..thickness {
            for x in x0..x1 {
                self.set(x as i32, (y + dy) as i32);
            }
        }
    }

    fn vertical(&mut self, x: u32, y0: u32, y1: u32, thickness: u32) {
        if y1 <= y0 {
            return;
        }
        for dx in 0..thickness {
            for y in y0..y1 {
                self.set((x + dx) as i32, y as i32);
            }
        }
    }

    fn frame(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, thickness: u32) {
        self.horizontal(x0, x1, y0, thickness);
        self.horizontal(x0, x1, y1.saturating_sub(thickness), thickness);
        self.vertical(x0, y0, y1, thickness);
        self.vertical(x1.saturating_sub(thickness), y0, y1, thickness);
    }

    fn pack(&self, geometry: &PatternGeometry) -> Option<PackedRaster> {
        if self.width < 8 || self.height < 2 {
            return None;
        }
        Some(pack_raster(
            &self.data,
            self.width,
            self.height,
            geometry.head_width_dots,
            geometry.paper_offset_dots,
            self.width,
        ))
    }
}

/// Stage 1 sheet: a full-width frame with a millimetre scale. The tape edge to
/// frame distance is what the user measures on the left and on the right.
pub fn margins_pattern(geometry: &PatternGeometry) -> Option<PackedRaster> {
    let width = geometry.paper_width();
    let height = geometry.mm_to_dots(36.0).clamp(64, 2000);
    let mut bitmap = Bitmap::new(width, height);

    let edge = (width / 32).clamp(1, 4);
    let top = geometry.mm_to_dots(4.0).max(6).min(height / 3);
    let bottom = height.saturating_sub(top);
    bitmap.frame(0, top, width, bottom, edge);

    // 5 mm ticks along both inner edges; 10 mm ticks are twice as long.
    let step = geometry.mm_to_dots(5.0).max(8);
    let mut x = 0;
    let mut index = 0;
    while x < width {
        let tick = if index % 2 == 0 { edge * 4 } else { edge * 2 };
        bitmap.vertical(x.min(width.saturating_sub(edge)), top, top + tick, edge);
        bitmap.vertical(
            x.min(width.saturating_sub(edge)),
            bottom.saturating_sub(tick),
            bottom,
            edge,
        );
        x = x.saturating_add(step);
        index += 1;
    }

    // Centre cross for orientation and a visible middle of the frame.
    let centre = width / 2;
    bitmap.vertical(centre, top, bottom, edge);
    bitmap.pack(geometry)
}

/// Stage 2 sheet: two bold bars exactly `length_mm` apart.
/// Measure between the bar centres and enter the result in the dialog.
pub fn feed_pattern(geometry: &PatternGeometry, length_mm: f32) -> Option<PackedRaster> {
    let width = geometry.paper_width();
    if width < 16 {
        return None;
    }
    let length_mm = length_mm.clamp(20.0, 200.0);
    let span = geometry.mm_to_dots(length_mm).max(8);
    let top = geometry.mm_to_dots(3.0).max(6);
    let bottom = top + span;
    let height = bottom + top + 2;
    let mut bitmap = Bitmap::new(width, height);

    let half = (width / 4).max(4);
    let centre = width / 2;
    let bar = geometry.mm_to_dots(0.5).clamp(2, 6);
    bitmap.horizontal(centre - half, centre + half, top, bar);
    bitmap.horizontal(centre - half, centre + half, bottom, bar);

    // 10 mm ticks between the bars; the 50 mm tick is longer.
    let step = geometry.mm_to_dots(10.0).max(8);
    let mut offset = 0u32;
    while offset < span {
        let y = top + offset;
        let long = offset >= span / 2;
        let tick = if long { half / 2 } else { half / 4 };
        bitmap.horizontal(centre - tick.max(2), centre + tick.max(2), y, 1);
        offset = offset.saturating_add(step);
    }
    bitmap.pack(geometry)
}

/// One horizontal dotted line made of a single column parity. Such a line is
/// straight: every dot shares the same half-dot vertical offset.
fn parity_line(bitmap: &mut Bitmap, x0: u32, x1: u32, y: u32, odd_display: bool, thickness: u32) {
    for dy in 0..thickness {
        for x in x0..x1 {
            // Display columns are 1-based: column 1 is zero-based x == 0.
            let is_odd_display = x.is_multiple_of(2);
            if is_odd_display == odd_display {
                bitmap.set(x as i32, (y + dy) as i32);
            }
        }
    }
}

/// Stage 3 sheet: two vertically adjacent pairs of straight single-parity
/// lines.
///
/// Upper pair: odd columns above even columns. Lower pair: even above odd.
/// If odd columns are physically higher, the upper gap becomes one dot tighter
/// than the lower gap (and vice versa). Comparing two nearby gaps needs no
/// absolute measurement; a loupe or a macro photo is enough.
pub fn stagger_pattern(geometry: &PatternGeometry) -> Option<PackedRaster> {
    let width = geometry.paper_width();
    let margin = geometry.mm_to_dots(2.0).max(4);
    let usable = width.checked_sub(2 * margin)?;
    if usable < 24 {
        return None;
    }
    let top = geometry.mm_to_dots(2.0).max(6);
    let spacing = 4u32;
    let pair_gap = 10u32;
    let thickness = 1u32;
    let height = top + spacing + pair_gap + spacing + thickness + top;
    let mut bitmap = Bitmap::new(width, height);
    let x0 = margin;
    let x1 = width - margin;

    // Upper pair: odd on top, even below.
    parity_line(&mut bitmap, x0, x1, top, true, thickness);
    parity_line(&mut bitmap, x0, x1, top + spacing, false, thickness);
    // Lower pair: even on top, odd below.
    let lower = top + spacing + pair_gap;
    parity_line(&mut bitmap, x0, x1, lower, false, thickness);
    parity_line(&mut bitmap, x0, x1, lower + spacing, true, thickness);
    bitmap.pack(geometry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry() -> PatternGeometry {
        PatternGeometry {
            head_width_dots: 384,
            paper_offset_dots: 48,
            paper_width_dots: 240,
            dpi: 203.0,
        }
    }

    /// Paper-local logical bit, undoing the packer's 180-degree rotation.
    fn logical_bit(raster: &PackedRaster, geometry: &PatternGeometry, x: u32, y: u32) -> bool {
        let head = raster.width_dots();
        let px = head
            .saturating_sub(1)
            .saturating_sub(geometry.paper_offset_dots + x);
        let py = raster.height_rows as u32 - 1 - y;
        if py >= raster.height_rows as u32 || px >= head {
            return false;
        }
        let byte = raster.row(py as usize)[px as usize / 8];
        (byte >> (7 - (px % 8))) & 1 == 1
    }

    #[test]
    fn patterns_are_full_head_width_and_keep_ink_inside_the_paper() {
        let geometry = geometry();
        for raster in [
            margins_pattern(&geometry).unwrap(),
            feed_pattern(&geometry, 100.0).unwrap(),
            stagger_pattern(&geometry).unwrap(),
        ] {
            assert_eq!(raster.width_dots(), geometry.head_width_dots);
            let left = geometry.paper_offset_dots as usize;
            let right = left + geometry.paper_width_dots as usize;
            for r in 0..raster.height_rows as usize {
                let row = raster.row(r);
                for bit in 0..raster.width_dots() as usize {
                    // Packed bits are 180°-rotated: map back to a logical x.
                    let logical_x = raster.width_dots() as usize - 1 - bit;
                    if logical_x < left || logical_x >= right {
                        assert_eq!(
                            (row[bit / 8] >> (7 - (bit % 8))) & 1,
                            0,
                            "ink outside paper at logical x={logical_x}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn margins_pattern_has_ink_on_both_strip_edges() {
        let geometry = geometry();
        let raster = margins_pattern(&geometry).unwrap();
        let height = raster.height_rows as u32;
        for x in [0u32, geometry.paper_width_dots - 1] {
            assert!(
                (0..height).any(|y| logical_bit(&raster, &geometry, x, y)),
                "no ink at edge x={x}"
            );
        }
    }

    #[test]
    fn feed_bars_are_exactly_the_requested_distance_apart() {
        let geometry = geometry();
        let raster = feed_pattern(&geometry, 50.0).unwrap();
        let head = geometry.head_width_dots;
        let mut rows = Vec::new();
        for y in 0..raster.height_rows as u32 {
            let ink = (0..geometry.paper_width_dots)
                .filter(|x| logical_bit(&raster, &geometry, *x, y))
                .count();
            if ink as u32 > head / 8 {
                rows.push(y);
            }
        }
        let mut groups: Vec<(u32, u32)> = Vec::new();
        for row in rows {
            match groups.last_mut() {
                Some((_, last)) if row == *last + 1 => *last = row,
                _ => groups.push((row, row)),
            }
        }
        assert!(groups.len() >= 2, "two bold bars, got {groups:?}");
        let top_centre = (groups[0].0 + groups[0].1) / 2;
        let bottom_centre = (groups[groups.len() - 1].0 + groups[groups.len() - 1].1) / 2;
        let expected = geometry.mm_to_dots(50.0);
        let distance = bottom_centre - top_centre;
        assert!(
            distance >= expected.saturating_sub(2) && distance <= expected + 2,
            "bar centre distance {distance} vs expected {expected}"
        );
    }

    #[test]
    fn stagger_pairs_use_opposite_column_parities() {
        let geometry = geometry();
        let raster = stagger_pattern(&geometry).unwrap();
        let margin = geometry.mm_to_dots(2.0).max(4);
        let top = geometry.mm_to_dots(2.0).max(6);
        let spacing = 4;
        let lower = top + spacing + 10;
        let odd_x = margin; // 0-based even = display-odd column
        let even_x = margin + 1; // 0-based odd = display-even column

        // Upper pair: odd above even.
        assert!(logical_bit(&raster, &geometry, odd_x, top));
        assert!(logical_bit(&raster, &geometry, even_x, top + spacing));
        assert!(!logical_bit(&raster, &geometry, even_x, top));
        assert!(!logical_bit(&raster, &geometry, odd_x, top + spacing));

        // Lower pair is reversed so the two gaps differ by one dot once the
        // half-dot head stagger is applied.
        assert!(logical_bit(&raster, &geometry, even_x, lower));
        assert!(logical_bit(&raster, &geometry, odd_x, lower + spacing));
        assert!(!logical_bit(&raster, &geometry, odd_x, lower));
        assert!(!logical_bit(&raster, &geometry, even_x, lower + spacing));
    }

    #[test]
    fn degenerate_geometry_is_rejected() {
        let tiny = PatternGeometry {
            head_width_dots: 8,
            paper_offset_dots: 0,
            paper_width_dots: 4,
            dpi: 203.0,
        };
        assert!(margins_pattern(&tiny).is_none());
        assert!(feed_pattern(&tiny, 100.0).is_none());
        assert!(stagger_pattern(&tiny).is_none());
    }
}
