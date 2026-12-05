//! Output encoders (R-26): the 1-bit BW path used today and the grayscale
//! `1D 78` path prepared for future firmware.
//!
//! The grayscale encoder is intentionally **not** reachable from the UI unless
//! `PrinterCaps::gray_1d78` is set for the active profile. On the YHK-E19A
//! V1.01 the command is silently ignored, so activating it would produce blank
//! paper.

use cprint_doc::PackedRaster;

use crate::error::JobError;
use crate::proto::{build_job, JobOptions};

/// Row command for one grayscale line: `GS 78 80 01` followed by `width` bytes.
pub const GRAY_ROW_CMD: [u8; 4] = [0x1D, 0x78, 0x80, 0x01];
/// Number of white lines flushed after a grayscale image.
pub const GRAY_FLUSH_ROWS: u32 = 100;
/// End marker used by WalkPrint's `ImageUtil.toGaryMode`.
pub const GRAY_END_MARKER: &[u8] = b"##CLEN";

/// Input accepted by an [`OutputEncoder`].
#[derive(Clone, Copy)]
pub enum EncoderInput<'a> {
    /// One byte per dot, 0 = black, 255 = white.
    Gray {
        data: &'a [u8],
        width: u32,
        height: u32,
    },
    /// Already-quantised 1-bit printer raster.
    Packed(&'a PackedRaster),
}

/// Pluggable output encoding selected from `PrinterCaps`.
pub trait OutputEncoder {
    fn name(&self) -> &'static str;
    fn encode(&self, input: EncoderInput<'_>) -> Result<Vec<u8>, JobError>;
}

/// Current production path: density → init → `GS v 0` raster → feed.
pub struct BwEncoder {
    pub opts: JobOptions,
}

impl OutputEncoder for BwEncoder {
    fn name(&self) -> &'static str {
        "bw"
    }

    fn encode(&self, input: EncoderInput<'_>) -> Result<Vec<u8>, JobError> {
        match input {
            EncoderInput::Packed(raster) => build_job(raster, &self.opts),
            EncoderInput::Gray { .. } => Err(JobError::Invalid(
                "BW-энкодер принимает только упакованный 1-битный растр".into(),
            )),
        }
    }
}

/// Future grayscale path (`1D 78` per row + flush + `##CLEN`).
///
/// Byte format follows the WalkPrint `ImageUtil.toGaryMode` description in the
/// spec (§7.3). It is covered by unit tests but must stay disabled while
/// `PrinterCaps::gray_1d78 == false`.
pub struct GrayEncoder {
    pub width_dots: u32,
    pub flush_rows: u32,
}

impl GrayEncoder {
    pub fn new(width_dots: u32) -> Self {
        Self {
            width_dots: width_dots.max(1),
            flush_rows: GRAY_FLUSH_ROWS,
        }
    }
}

impl OutputEncoder for GrayEncoder {
    fn name(&self) -> &'static str {
        "gray"
    }

    fn encode(&self, input: EncoderInput<'_>) -> Result<Vec<u8>, JobError> {
        let (data, width, height) = match input {
            EncoderInput::Gray {
                data,
                width,
                height,
            } => (data, width, height),
            EncoderInput::Packed(_) => {
                return Err(JobError::Invalid(
                    "Gray-энкодер принимает grayscale-буфер, не 1-битный растр".into(),
                ))
            }
        };
        let expected = width as usize * height as usize;
        if data.len() < expected {
            return Err(JobError::Invalid(format!(
                "grayscale-буфер короче ожидаемого: {} < {expected}",
                data.len()
            )));
        }
        if width != self.width_dots {
            return Err(JobError::Invalid(format!(
                "ширина grayscale-буфера {width} не совпадает с шириной профиля {}",
                self.width_dots
            )));
        }

        let mut out = Vec::with_capacity((self.width_dots as usize + 4) * height as usize);
        for row in 0..height as usize {
            out.extend_from_slice(&GRAY_ROW_CMD);
            out.extend_from_slice(&data[row * width as usize..(row + 1) * width as usize]);
        }
        // Flush 100 white lines (255 = no ink) so the head leaves the paper.
        for _ in 0..self.flush_rows {
            out.extend_from_slice(&GRAY_ROW_CMD);
            out.extend(std::iter::repeat_n(0xFF, self.width_dots as usize));
        }
        out.extend_from_slice(GRAY_END_MARKER);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_encoder_row_and_flush_format() {
        let enc = GrayEncoder::new(4);
        let data = [0u8, 64, 128, 255, 10, 20, 30, 40];
        let out = enc
            .encode(EncoderInput::Gray {
                data: &data,
                width: 4,
                height: 2,
            })
            .unwrap();
        assert_eq!(&out[..4], &GRAY_ROW_CMD);
        assert_eq!(&out[4..8], &[0, 64, 128, 255]);
        let second = 8;
        assert_eq!(&out[second..second + 4], &GRAY_ROW_CMD);
        assert_eq!(&out[second + 4..second + 8], &[10, 20, 30, 40]);
        let flush_start = 16;
        assert_eq!(&out[flush_start..flush_start + 4], &GRAY_ROW_CMD);
        assert_eq!(&out[flush_start + 4..flush_start + 8], &[0xFF; 4]);
        assert!(out.ends_with(GRAY_END_MARKER));
    }

    #[test]
    fn gray_encoder_rejects_wrong_width() {
        let enc = GrayEncoder::new(8);
        let data = [0u8; 4];
        assert!(enc
            .encode(EncoderInput::Gray {
                data: &data,
                width: 4,
                height: 1
            })
            .is_err());
    }

    #[test]
    fn bw_encoder_rejects_gray_input() {
        let enc = BwEncoder {
            opts: JobOptions::default(),
        };
        let data = [0u8; 4];
        assert!(enc
            .encode(EncoderInput::Gray {
                data: &data,
                width: 2,
                height: 2
            })
            .is_err());
    }
}
