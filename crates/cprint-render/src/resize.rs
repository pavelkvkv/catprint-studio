//! Grayscale resampling and inverse rotation/flip transforms.

use cprint_doc::Transform;

use crate::gray::GrayImage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeMode {
    Nearest,
    Area,
    Bilinear,
}

fn clamp_u8(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// Length of the intersection of the destination window `[start, end)` with
/// source pixel `i`, which covers `[i, i + 1)` in the same coordinates.
fn overlap(start: f32, end: f32, i: i32) -> f32 {
    (end.min((i + 1) as f32) - start.max(i as f32)).max(0.0)
}

/// Bilinear sample at a source coordinate expressed in pixel centres.
/// Coordinates outside the source fade to paper white.
pub fn sample_bilinear(src: &GrayImage, x: f32, y: f32) -> u8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let p00 = src.get(x0 as i32, y0 as i32) as f32;
    let p10 = src.get(x0 as i32 + 1, y0 as i32) as f32;
    let p01 = src.get(x0 as i32, y0 as i32 + 1) as f32;
    let p11 = src.get(x0 as i32 + 1, y0 as i32 + 1) as f32;
    clamp_u8((p00 * (1.0 - fx) + p10 * fx) * (1.0 - fy) + (p01 * (1.0 - fx) + p11 * fx) * fy)
}

/// Resizes a grayscale image to `dw × dh` using the chosen sampler.
/// Zero-sized destinations collapse to a single white pixel.
pub fn resize_gray(src: &GrayImage, dw: u32, dh: u32, mode: ResizeMode) -> GrayImage {
    let dw = dw.max(1);
    let dh = dh.max(1);
    let mut out = GrayImage::new_white(dw, dh);
    if src.width == 0 || src.height == 0 {
        return out;
    }
    if dw == src.width && dh == src.height {
        return src.clone();
    }
    match mode {
        ResizeMode::Nearest => {
            for y in 0..dh {
                let sy = (((y as f32 + 0.5) * src.height as f32 / dh as f32).floor()) as i32;
                for x in 0..dw {
                    let sx = (((x as f32 + 0.5) * src.width as f32 / dw as f32).floor()) as i32;
                    out.set(x as i32, y as i32, src.get(sx, sy));
                }
            }
        }
        ResizeMode::Bilinear => {
            for y in 0..dh {
                let sy = ((y as f32 + 0.5) * src.height as f32 / dh as f32 - 0.5)
                    .clamp(0.0, (src.height - 1) as f32);
                for x in 0..dw {
                    let sx = ((x as f32 + 0.5) * src.width as f32 / dw as f32 - 0.5)
                        .clamp(0.0, (src.width - 1) as f32);
                    out.set(x as i32, y as i32, sample_bilinear(src, sx, sy));
                }
            }
        }
        ResizeMode::Area => {
            for y in 0..dh {
                let sy0 = y as f32 * src.height as f32 / dh as f32;
                let sy1 = (y + 1) as f32 * src.height as f32 / dh as f32;
                for x in 0..dw {
                    let sx0 = x as f32 * src.width as f32 / dw as f32;
                    let sx1 = (x + 1) as f32 * src.width as f32 / dw as f32;
                    let mut sum = 0.0f32;
                    let mut weight = 0.0f32;
                    for sy in sy0.floor() as i32..sy1.ceil() as i32 {
                        let wy = overlap(sy0, sy1, sy);
                        for sx in sx0.floor() as i32..sx1.ceil() as i32 {
                            let wx = overlap(sx0, sx1, sx);
                            let w = wx * wy;
                            if w > 0.0 {
                                sum += src.get(sx, sy) as f32 * w;
                                weight += w;
                            }
                        }
                    }
                    out.set(
                        x as i32,
                        y as i32,
                        if weight > 0.0 {
                            clamp_u8(sum / weight)
                        } else {
                            255
                        },
                    );
                }
            }
        }
    }
    out
}

/// Applies an object's flips and rotation with an inverse mapping around the
/// centre of the destination. `pix_to_pix` selects nearest sampling and integer
/// centres, which keeps 1 source pixel exactly aligned to `scale` dots.
fn transform_gray_impl(
    src: &GrayImage,
    dw: u32,
    dh: u32,
    transform: &Transform,
    pix_to_pix: bool,
    swap_axes: bool,
) -> GrayImage {
    let dw = dw.max(1);
    let dh = dh.max(1);
    let mut out = GrayImage::new_white(dw, dh);
    if src.width == 0 || src.height == 0 {
        return out;
    }
    let rad = -transform.rotation_deg.to_radians();
    let (s, c) = rad.sin_cos();
    if pix_to_pix {
        let dcx = (dw - 1) as f32 * 0.5;
        let dcy = (dh - 1) as f32 * 0.5;
        let scx = (src.width - 1) as f32 * 0.5;
        let scy = (src.height - 1) as f32 * 0.5;
        // A quarter turn maps the source x axis onto the destination y axis.
        // Without swapping the scales the long side falls outside the frame.
        let sx_scale = if swap_axes {
            src.width as f32 / dh.max(1) as f32
        } else {
            src.width as f32 / dw as f32
        };
        let sy_scale = if swap_axes {
            src.height as f32 / dw.max(1) as f32
        } else {
            src.height as f32 / dh as f32
        };
        for y in 0..dh {
            for x in 0..dw {
                let dx = x as f32 - dcx;
                let dy = y as f32 - dcy;
                let mut ux = dx * c - dy * s;
                let mut uy = dx * s + dy * c;
                if transform.flip_h {
                    ux = -ux;
                }
                if transform.flip_v {
                    uy = -uy;
                }
                let sx = (scx + ux * sx_scale).round() as i32;
                let sy = (scy + uy * sy_scale).round() as i32;
                out.set(x as i32, y as i32, src.get(sx, sy));
            }
        }
    } else {
        let dcx = dw as f32 * 0.5;
        let dcy = dh as f32 * 0.5;
        let scx = src.width as f32 * 0.5;
        let scy = src.height as f32 * 0.5;
        let sx_scale = if swap_axes {
            src.width as f32 / dh.max(1) as f32
        } else {
            src.width as f32 / dw as f32
        };
        let sy_scale = if swap_axes {
            src.height as f32 / dw.max(1) as f32
        } else {
            src.height as f32 / dh as f32
        };
        for y in 0..dh {
            for x in 0..dw {
                let dx = x as f32 + 0.5 - dcx;
                let dy = y as f32 + 0.5 - dcy;
                let mut ux = dx * c - dy * s;
                let mut uy = dx * s + dy * c;
                if transform.flip_h {
                    ux = -ux;
                }
                if transform.flip_v {
                    uy = -uy;
                }
                let sx = (scx + ux * sx_scale) - 0.5;
                let sy = (scy + uy * sy_scale) - 0.5;
                out.set(x as i32, y as i32, sample_bilinear(src, sx, sy));
            }
        }
    }
    out
}

/// Rotation inside a same-size frame, as used for images, text and shapes.
pub fn transform_gray(
    src: &GrayImage,
    dw: u32,
    dh: u32,
    transform: &Transform,
    pix_to_pix: bool,
) -> GrayImage {
    transform_gray_impl(src, dw, dh, transform, pix_to_pix, false)
}

/// Quarter-turn rotation into a frame whose sides are swapped, so no module of
/// a rectangular code is clipped. The caller supplies `dw = src.height` and
/// `dh = src.width` and positions the swapped frame around the same centre.
pub fn transform_gray_swapped(
    src: &GrayImage,
    dw: u32,
    dh: u32,
    transform: &Transform,
    pix_to_pix: bool,
) -> GrayImage {
    transform_gray_impl(src, dw, dh, transform, pix_to_pix, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source_2x2() -> GrayImage {
        GrayImage::from_raw(2, 2, vec![0, 255, 255, 0]).unwrap()
    }

    #[test]
    fn area_downscales_by_averaging() {
        let out = resize_gray(&source_2x2(), 1, 1, ResizeMode::Area);
        assert_eq!((out.width, out.height, out.data), (1, 1, vec![128]));
    }

    #[test]
    fn area_downscale_3_to_2_uses_fractional_edge_weights() {
        // Windows [0, 1.5) and [1.5, 3): only half of the bordering pixels
        // contributes to each window: weights [1, 0.5] and [0.5, 1].
        let src = GrayImage::from_raw(1, 3, vec![0, 128, 255]).unwrap();
        let out = resize_gray(&src, 1, 2, ResizeMode::Area);
        assert_eq!(out.data, vec![43, 213]);
    }

    #[test]
    fn area_downscale_4_to_3_uses_exact_overlap_weights() {
        // Windows [0, 4/3), [4/3, 8/3), [8/3, 4) give weights
        // [1, 1/3], [2/3, 2/3] and [1/3, 1].
        let src = GrayImage::from_raw(1, 4, vec![0, 85, 170, 255]).unwrap();
        let out = resize_gray(&src, 1, 3, ResizeMode::Area);
        assert_eq!(out.data, vec![21, 128, 234]);
    }

    #[test]
    fn area_downscale_4_to_3_applies_exact_weights_on_both_axes() {
        // Separable 4→3 windows: weights [1, 1/3], [2/3, 2/3], [1/3, 1]
        // on each axis. A wrong x-window calculation would change the columns.
        let data: Vec<u8> = (0..4)
            .flat_map(|y| (0..4).map(move |x| (60 * x + 20 * y) as u8))
            .collect();
        let src = GrayImage::from_raw(4, 4, data).unwrap();
        let out = resize_gray(&src, 3, 3, ResizeMode::Area);
        assert_eq!(out.data, vec![20, 95, 170, 45, 120, 195, 70, 145, 220]);
    }

    #[test]
    fn area_overlap_is_zero_outside_or_on_an_empty_window() {
        assert!((overlap(0.0, 1.5, 1) - 0.5).abs() < 1e-6);
        assert!((overlap(1.5, 3.0, 1) - 0.5).abs() < 1e-6);
        assert!((overlap(0.2, 0.5, 0) - 0.3).abs() < 1e-6);
        assert_eq!(overlap(1.0, 1.0, 0), 0.0);
        assert_eq!(overlap(2.0, 1.0, 0), 0.0);
    }

    #[test]
    fn area_overlap_weights_sum_to_window_width() {
        // Each destination window is partitioned exactly by the overlaps;
        // counting a border pixel twice would inflate the sum.
        for (src, dst) in [(3u32, 2u32), (4, 3), (5, 3), (7, 4), (8, 3)] {
            for y in 0..dst {
                let start = y as f32 * src as f32 / dst as f32;
                let end = (y + 1) as f32 * src as f32 / dst as f32;
                let sum: f32 = (start.floor() as i32..end.ceil() as i32)
                    .map(|i| overlap(start, end, i))
                    .sum();
                assert!(
                    (sum - (end - start)).abs() < 1e-5,
                    "{src}->{dst}, row {y}: sum {sum} != width {}",
                    end - start
                );
            }
        }
    }

    #[test]
    fn bilinear_and_nearest_downscale_2x2_to_1x1() {
        let bilinear = resize_gray(&source_2x2(), 1, 1, ResizeMode::Bilinear);
        assert_eq!(bilinear.get(0, 0), 128);
        let nearest = resize_gray(&source_2x2(), 1, 1, ResizeMode::Nearest);
        assert_eq!(nearest.get(0, 0), 0);
    }

    #[test]
    fn upscale_1x1_to_2x2_repeats_the_pixel() {
        let src = GrayImage::from_raw(1, 1, vec![64]).unwrap();
        for mode in [ResizeMode::Nearest, ResizeMode::Area, ResizeMode::Bilinear] {
            let out = resize_gray(&src, 2, 2, mode);
            assert_eq!(out.data, vec![64; 4], "failed for {mode:?}");
        }
    }

    #[test]
    fn flip_rotation_and_pix_mode() {
        let src = GrayImage::from_raw(2, 1, vec![0, 255]).unwrap();
        let mut t = Transform::new(0.0, 0.0, 2.0, 1.0);
        t.flip_h = true;
        let flipped = transform_gray(&src, 2, 1, &t, true);
        assert_eq!(flipped.data, vec![255, 0]);
        t.flip_h = false;
        t.rotation_deg = 180.0;
        let rotated = transform_gray(&src, 2, 1, &t, true);
        assert_eq!(rotated.data, vec![255, 0]);
    }

    #[test]
    fn quarter_turn_into_a_swapped_frame_keeps_every_source_pixel() {
        // 4×2 source; no pixel is white, so any white in the result would be
        // clipping from the old same-size frame.
        let src = GrayImage::from_raw(4, 2, vec![0, 60, 120, 200, 10, 70, 130, 210]).unwrap();
        let mut t = Transform::new(0.0, 0.0, 4.0, 2.0);
        for (angle, expected) in [
            (90.0, vec![10, 0, 70, 60, 130, 120, 210, 200]),
            (270.0, vec![200, 210, 120, 130, 60, 70, 0, 10]),
        ] {
            t.rotation_deg = angle;
            let out = transform_gray_swapped(&src, 2, 4, &t, true);
            assert_eq!((out.width, out.height), (2, 4), "{angle}°");
            assert_eq!(out.data, expected, "{angle}° must rotate the right way");
            assert!(out.data.iter().all(|v| *v != 255));
        }
    }
}
