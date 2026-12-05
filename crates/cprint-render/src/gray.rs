//! Owned 8-bit grayscale image used by the print pipeline.
//!
//! Convention: `0` is black (ink) and `255` is white (no ink). The type is
//! deliberately independent of `image` so the renderer can hand preview code a
//! stable, cheaply clonable buffer.

use image::GrayImage as LumaImage;

use crate::error::RenderError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrayImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl GrayImage {
    /// Creates a white image of the requested size.
    pub fn new_white(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![255; width as usize * height as usize],
        }
    }

    /// Wraps raw grayscale bytes; returns an error when the slice is too short.
    pub fn from_raw(width: u32, height: u32, data: Vec<u8>) -> Result<Self, RenderError> {
        let needed = width as usize * height as usize;
        if data.len() != needed {
            return Err(RenderError::BadParams(format!(
                "ожидалось {} байт grayscale, получено {}",
                needed,
                data.len()
            )));
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Converts an `image` crate luma8 image into a pipeline buffer.
    pub fn from_luma(source: &LumaImage) -> Self {
        Self {
            width: source.width(),
            height: source.height(),
            data: source.as_raw().clone(),
        }
    }

    /// Converts back to an `image` crate luma8 image (for PNG export).
    pub fn to_luma(&self) -> LumaImage {
        LumaImage::from_raw(self.width, self.height, self.data.clone())
            .unwrap_or_else(|| LumaImage::new(self.width, self.height))
    }

    /// Reads a pixel, returning white outside the image.
    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return 255;
        }
        self.data[y as usize * self.width as usize + x as usize]
    }

    /// Writes a pixel, ignoring coordinates outside the image.
    pub fn set(&mut self, x: i32, y: i32, value: u8) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        self.data[y as usize * self.width as usize + x as usize] = value;
    }

    /// Extracts a rectangle; areas outside the source are filled with white.
    pub fn sub_image(&self, x: i32, y: i32, width: u32, height: u32) -> Self {
        let mut out = Self::new_white(width, height);
        if width == 0 || height == 0 {
            return out;
        }
        let sx = x.max(0);
        let sy = y.max(0);
        let ex = (x.saturating_add(width as i32)).min(self.width as i32);
        let ey = (y.saturating_add(height as i32)).min(self.height as i32);
        if sx >= ex || sy >= ey {
            return out;
        }
        for src_y in sy..ey {
            let src_start = src_y as usize * self.width as usize + sx as usize;
            let dst_y = (src_y - y) as usize;
            let dst_start = dst_y * width as usize + (sx - x) as usize;
            let count = (ex - sx) as usize;
            out.data[dst_start..dst_start + count]
                .copy_from_slice(&self.data[src_start..src_start + count]);
        }
        out
    }

    /// Number of pixels darker than `threshold`.
    pub fn count_ink(&self, threshold: u8) -> usize {
        self.data.iter().filter(|v| **v < threshold).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_image_and_bounds() {
        let mut img = GrayImage::new_white(3, 2);
        assert_eq!(img.data, vec![255; 6]);
        assert_eq!(img.get(0, 0), 255);
        assert_eq!(img.get(-1, 0), 255);
        img.set(1, 1, 0);
        assert_eq!(img.get(1, 1), 0);
        img.set(99, 99, 12);
        assert_eq!(img.data.len(), 6);
    }

    #[test]
    fn sub_image_clips_and_pads_with_white() {
        let mut img = GrayImage::new_white(2, 2);
        img.set(0, 0, 10);
        img.set(1, 1, 20);
        let sub = img.sub_image(-1, -1, 3, 3);
        assert_eq!(sub.get(1, 1), 10);
        assert_eq!(sub.get(2, 2), 20);
        assert_eq!(sub.get(0, 0), 255);
        assert_eq!(sub.get(2, 0), 255);
    }

    #[test]
    fn from_raw_rejects_bad_length() {
        assert!(GrayImage::from_raw(2, 2, vec![0; 3]).is_err());
        assert!(GrayImage::from_raw(2, 2, vec![0; 4]).is_ok());
    }
}
