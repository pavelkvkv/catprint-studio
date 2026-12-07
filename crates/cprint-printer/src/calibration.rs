//! Device-level raster calibration applied immediately before a job.
//!
//! The preview is always the logical page in printer dots. A real mechanism
//! can advance the paper slightly more or less than one dot pitch per row, so
//! the row count is corrected at send time: duplicating rows stretches the
//! physical image, dropping rows shrinks it. Width, content and the paper mask
//! are untouched.

use cprint_doc::PackedRaster;

/// Safe range accepted from a profile. Values outside are clamped before use.
pub const FEED_SCALE_MIN: f32 = 0.8;
pub const FEED_SCALE_MAX: f32 = 1.25;

/// Resamples rows by `scale` (`1.0` = unchanged). `None` for a non-finite or
/// non-positive scale; the caller should then send the original raster.
pub fn resample_rows(raster: &PackedRaster, scale: f32) -> Option<PackedRaster> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let scale = scale.clamp(FEED_SCALE_MIN, FEED_SCALE_MAX);
    if (scale - 1.0).abs() < 1e-4 {
        return Some(raster.clone());
    }

    let old_rows = raster.height_rows as u32;
    let new_rows = ((old_rows as f32 * scale).round() as i64).clamp(1, u16::MAX as i64) as u32;
    if new_rows == old_rows {
        return Some(raster.clone());
    }

    let stride = raster.width_bytes as usize;
    let mut data = Vec::with_capacity(stride * new_rows as usize);
    for out_row in 0..new_rows {
        // Rows are stored bottom-up in printer order; sample in logical order
        // so the correction is symmetric with the 180° rotation.
        let out_logical = new_rows - 1 - out_row;
        let src_logical = ((out_logical as f32) / scale).floor() as u32;
        let src_logical = src_logical.min(old_rows - 1);
        let src_row = (old_rows - 1 - src_logical) as usize;
        data.extend_from_slice(raster.row(src_row));
    }
    PackedRaster::new(raster.width_bytes, new_rows as u16, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows in top-down logical order, as the user sees them.
    fn logical_rows(raster: &PackedRaster) -> Vec<Vec<u8>> {
        (0..raster.height_rows as usize)
            .rev()
            .map(|row| raster.row(row).to_vec())
            .collect()
    }

    fn raster(rows: &[u8]) -> PackedRaster {
        // One byte wide; the argument is in top-down logical order while the
        // raster stores printer order (bottom-up after the 180° rotation).
        let printer_order: Vec<u8> = rows.iter().rev().copied().collect();
        PackedRaster::new(1, rows.len() as u16, printer_order).unwrap()
    }

    #[test]
    fn identity_is_unchanged() {
        let source = raster(&[0x01, 0x02, 0x04]);
        let scaled = resample_rows(&source, 1.0).unwrap();
        assert_eq!(scaled, source);
    }

    #[test]
    fn upscaling_duplicates_rows_in_logical_order() {
        let source = raster(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let scaled = resample_rows(&source, 1.25).unwrap();
        assert_eq!(scaled.height_rows, 10);
        assert_eq!(
            logical_rows(&scaled),
            vec![
                vec![1],
                vec![1],
                vec![2],
                vec![3],
                vec![4],
                vec![5],
                vec![5],
                vec![6],
                vec![7],
                vec![8]
            ]
        );
    }

    #[test]
    fn downscaling_drops_rows_evenly() {
        let source = raster(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let scaled = resample_rows(&source, 0.8).unwrap();
        assert_eq!(scaled.height_rows, 6);
        assert_eq!(
            logical_rows(&scaled),
            vec![vec![1], vec![2], vec![3], vec![4], vec![6], vec![7]]
        );
    }

    #[test]
    fn width_and_data_length_are_preserved() {
        let wide = PackedRaster::new(2, 3, vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66]).unwrap();
        let scaled = resample_rows(&wide, 1.25).unwrap();
        assert_eq!(scaled.width_bytes, 2);
        assert_eq!(
            scaled.data.len(),
            2 * scaled.height_rows as usize,
            "stride stays constant"
        );
    }

    #[test]
    fn invalid_scale_is_rejected() {
        let source = raster(&[0x01]);
        assert!(resample_rows(&source, f32::NAN).is_none());
        assert!(resample_rows(&source, 0.0).is_none());
        assert!(resample_rows(&source, -1.0).is_none());
    }

    #[test]
    fn out_of_range_scale_is_clamped_instead_of_exploding() {
        let source = raster(&[0x01, 0x02]);
        let scaled = resample_rows(&source, 100.0).unwrap();
        // Clamped to +25 %: two rows become two or three, never hundreds.
        assert!(scaled.height_rows <= 3);
        assert!(scaled.height_rows >= 2);
    }
}
