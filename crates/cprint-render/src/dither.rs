//! 1-bit quantisation: threshold, Floyd–Steinberg, Atkinson and Bayer.
//!
//! The output has one bit per pixel in row-major order, MSB first, `1 = ink`.
//! A byte row is padded with zero bits up to the next byte boundary.

use cprint_doc::{BayerSize, QuantSettings};
use rayon::prelude::*;

use crate::gray::GrayImage;

pub fn bytes_per_row(width: u32) -> usize {
    (width as usize).div_ceil(8)
}

fn set_bit(row: &mut [u8], x: usize) {
    row[x / 8] |= 0x80 >> (x % 8);
}

const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn bayer_value(size: BayerSize, x: usize, y: usize) -> f32 {
    match size {
        BayerSize::N4 => BAYER4[y % 4][x % 4] as f32,
        BayerSize::N8 => {
            let small = [[0u8, 2], [3, 1]][(y / 4) % 2][(x / 4) % 2] as f32;
            BAYER4[y % 4][x % 4] as f32 * 4.0 + small
        }
    }
}

/// Bayer threshold in grayscale units. `strength = 0` is a plain 128 threshold.
pub fn bayer_threshold(size: BayerSize, x: usize, y: usize, strength: f32) -> f32 {
    let n = size.n() as f32;
    let matrix = (bayer_value(size, x, y) + 0.5) / (n * n) * 255.0;
    128.0 + (matrix - 128.0) * strength.clamp(0.0, 1.0)
}

fn threshold_row(img: &GrayImage, y: usize, threshold: u8, row: &mut [u8]) {
    let base = y * img.width as usize;
    for x in 0..img.width as usize {
        if img.data[base + x] < threshold {
            set_bit(row, x);
        }
    }
}

fn bayer_row(
    img: &GrayImage,
    y: usize,
    size: BayerSize,
    strength: f32,
    row: &mut [u8],
    offset_x: i32,
    offset_y: i32,
) {
    let base = y * img.width as usize;
    let n = size.n() as i32;
    let gy = (y as i32 + offset_y).rem_euclid(n) as usize;
    for x in 0..img.width as usize {
        let gx = (x as i32 + offset_x).rem_euclid(n) as usize;
        if (img.data[base + x] as f32) < bayer_threshold(size, gx, gy, strength) {
            set_bit(row, x);
        }
    }
}

/// Diffusion-based quantisation shared by Floyd–Steinberg and Atkinson.
fn diffuse(img: &GrayImage, strength: f32, atkinson: bool) -> Vec<u8> {
    let w = img.width as usize;
    let h = img.height as usize;
    let stride = bytes_per_row(img.width);
    let mut bits = vec![0u8; stride * h];
    let strength = strength.clamp(0.0, 1.0);
    // Error accumulators carry deltas; the base image is read separately so a
    // row shift can never discard the source pixels.
    // Extra margin keeps the atkinson 2-pixel lookahead and diagonal diffusion in bounds.
    let margin = w + 5;
    let mut current = vec![0f32; margin];
    let mut next = vec![0f32; margin];
    let mut next2 = vec![0f32; margin];

    for y in 0..h {
        let row = &mut bits[y * stride..(y + 1) * stride];
        let base = y * w;
        for x in 0..w {
            let value = img.data[base + x] as f32 + current[x + 1];
            let ink = value < 128.0;
            if ink {
                set_bit(row, x);
            }
            let new_value = if ink { 0.0f32 } else { 255.0f32 };
            let error = (value - new_value) * strength;
            if !atkinson {
                current[x + 2] += error * 7.0 / 16.0;
                next[x] += error * 3.0 / 16.0;
                next[x + 1] += error * 5.0 / 16.0;
                next[x + 2] += error * 1.0 / 16.0;
            } else {
                let e = error / 8.0;
                current[x + 2] += e;
                current[x + 3] += e;
                next[x] += e;
                next[x + 1] += e;
                next[x + 2] += e;
                next2[x + 1] += e;
            }
        }
        current.fill(0.0);
        std::mem::swap(&mut current, &mut next);
        if atkinson {
            next.fill(0.0);
            std::mem::swap(&mut next, &mut next2);
        }
    }
    bits
}

/// Quantises a grayscale image to packed 1-bit ink data (MSB first).
pub fn quantize(img: &GrayImage, q: &QuantSettings) -> Vec<u8> {
    quantize_at(img, q, 0, 0)
}

/// Like [`quantize`], but the Bayer matrix is phase-aligned to the canvas so
/// adjacent objects share one continuous pattern (no visible seams).
pub fn quantize_at(img: &GrayImage, q: &QuantSettings, offset_x: i32, offset_y: i32) -> Vec<u8> {
    if img.width == 0 || img.height == 0 {
        return Vec::new();
    }
    let stride = bytes_per_row(img.width);
    match *q {
        QuantSettings::Threshold { threshold } => {
            let threshold = threshold.clamp(1, 254);
            let mut bits = vec![0u8; stride * img.height as usize];
            bits.par_chunks_mut(stride)
                .enumerate()
                .for_each(|(y, row)| threshold_row(img, y, threshold, row));
            bits
        }
        QuantSettings::Bayer { size, strength } => {
            let mut bits = vec![0u8; stride * img.height as usize];
            bits.par_chunks_mut(stride)
                .enumerate()
                .for_each(|(y, row)| {
                    bayer_row(
                        img,
                        y,
                        size,
                        strength.clamp(0.0, 1.0),
                        row,
                        offset_x,
                        offset_y,
                    )
                });
            bits
        }
        QuantSettings::FloydSteinberg { strength } => diffuse(img, strength, false),
        QuantSettings::Atkinson { strength } => diffuse(img, strength, true),
    }
}

/// Reads one quantised pixel.
pub fn bit_at(bits: &[u8], stride: usize, x: usize, y: usize) -> bool {
    if stride == 0 {
        return false;
    }
    y < bits.len() / stride && (bits[y * stride + x / 8] & (0x80 >> (x % 8))) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient() -> GrayImage {
        GrayImage::from_raw(8, 1, vec![0, 32, 64, 96, 128, 160, 192, 224]).unwrap()
    }

    #[test]
    fn threshold_is_exact() {
        let bits = quantize(&gradient(), &QuantSettings::Threshold { threshold: 128 });
        assert_eq!(bits, vec![0xf0]);
    }

    #[test]
    fn floyd_steinberg_is_exact() {
        let bits = quantize(
            &gradient(),
            &QuantSettings::FloydSteinberg { strength: 1.0 },
        );
        assert_eq!(bits, vec![0xe8]);
    }

    #[test]
    fn atkinson_is_exact() {
        let bits = quantize(&gradient(), &QuantSettings::Atkinson { strength: 1.0 });
        assert_eq!(bits, vec![0xf0]);
    }

    #[test]
    fn bayer_matrices_are_exact() {
        let flat = GrayImage::from_raw(4, 4, vec![128; 16]).unwrap();
        for size in [BayerSize::N4, BayerSize::N8] {
            let bits = quantize(
                &flat,
                &QuantSettings::Bayer {
                    size,
                    strength: 1.0,
                },
            );
            if size == BayerSize::N4 {
                // One byte per row: the high nibble is row 0, low nibble row 1.
                assert_eq!(&bits[..4], &[0x50, 0xa0, 0x50, 0xa0], "matrix N4");
            } else {
                let flat8 = GrayImage::from_raw(8, 8, vec![128; 64]).unwrap();
                let bits8 = quantize(
                    &flat8,
                    &QuantSettings::Bayer {
                        size: BayerSize::N8,
                        strength: 1.0,
                    },
                );
                assert_eq!(&bits8[..4], &[0x55, 0xaa, 0x55, 0xaa], "matrix N8");
            }
        }
        let dim = GrayImage::from_raw(4, 1, vec![100; 4]).unwrap();
        let bits = quantize(
            &dim,
            &QuantSettings::Bayer {
                size: BayerSize::N4,
                strength: 1.0,
            },
        );
        assert_eq!(bits, vec![0x50]);
        let bits = quantize(
            &gradient(),
            &QuantSettings::Bayer {
                size: BayerSize::N4,
                strength: 1.0,
            },
        );
        assert_eq!(bits, vec![0xd0]);
    }

    #[test]
    fn zero_strength_is_plain_threshold() {
        let flat = GrayImage::from_raw(4, 4, vec![128; 16]).unwrap();
        let threshold = quantize(&flat, &QuantSettings::Threshold { threshold: 128 });
        for size in [BayerSize::N4, BayerSize::N8] {
            let bayer = quantize(
                &flat,
                &QuantSettings::Bayer {
                    size,
                    strength: 0.0,
                },
            );
            assert_eq!(bayer, threshold);
        }
        let fs = quantize(&flat, &QuantSettings::FloydSteinberg { strength: 0.0 });
        assert_eq!(fs, threshold);
        let atkinson = quantize(&flat, &QuantSettings::Atkinson { strength: 0.0 });
        assert_eq!(atkinson, threshold);
    }

    #[test]
    #[ignore = "release-only performance check"]
    fn full_page_diffusion_is_faster_than_200ms_in_release() {
        use std::time::Instant;
        let mut data = Vec::with_capacity(384 * 4000);
        for y in 0..4000u32 {
            for x in 0..384u32 {
                data.push(((x * 7 + y * 13) % 256) as u8);
            }
        }
        let img = GrayImage::from_raw(384, 4000, data).unwrap();
        let start = Instant::now();
        let bits = quantize(&img, &QuantSettings::FloydSteinberg { strength: 1.0 });
        let elapsed = start.elapsed();
        eprintln!("FS 384x4000: {elapsed:?}");
        assert_eq!(bits.len(), 48 * 4000);
        assert!(elapsed.as_millis() < 200);
    }

    #[test]
    fn rows_are_padded_to_whole_bytes_msb_first() {
        let img = GrayImage::from_raw(3, 2, vec![0, 255, 0, 255, 0, 255]).unwrap();
        let bits = quantize(&img, &QuantSettings::Threshold { threshold: 128 });
        assert_eq!(bits, vec![0xa0, 0x40]);
        assert!(bit_at(&bits, 1, 0, 0));
        assert!(!bit_at(&bits, 1, 1, 0));
    }
}
