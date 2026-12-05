//! Ink-only rasterization of rectangles, frames and lines.

use cprint_doc::{ShapeKind, ShapeObject};

use crate::gray::GrayImage;

/// Renders a shape into a local grayscale raster: `0` = ink, `255` = paper.
pub fn rasterize(shape: &ShapeObject, width: u32, height: u32) -> GrayImage {
    let width = width.max(1);
    let height = height.max(1);
    let mut img = GrayImage::new_white(width, height);
    let stroke = shape.stroke_dots.round().max(1.0) as u32;
    match shape.shape {
        ShapeKind::Rect if shape.filled => {
            img.data.fill(0);
        }
        ShapeKind::Rect | ShapeKind::Frame => {
            for y in 0..height.min(stroke) {
                paint_row(&mut img, y, width);
                paint_row(&mut img, height - 1 - y, width);
            }
            for x in 0..width.min(stroke) {
                for y in 0..height {
                    img.set(x as i32, y as i32, 0);
                    img.set((width - 1 - x) as i32, y as i32, 0);
                }
            }
        }
        ShapeKind::Line => {
            let start = ((height as i32 - stroke as i32) / 2).max(0) as u32;
            let end = start.saturating_add(stroke).min(height);
            for y in start..end {
                paint_row(&mut img, y, width);
            }
        }
    }
    img
}

fn paint_row(img: &mut GrayImage, y: u32, width: u32) {
    let start = y as usize * width as usize;
    img.data[start..start + width as usize].fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filled_rect_covers_every_pixel() {
        let shape = ShapeObject {
            shape: ShapeKind::Rect,
            stroke_dots: 1.0,
            filled: true,
        };
        let img = rasterize(&shape, 3, 2);
        assert_eq!(img.data, vec![0; 6]);
    }

    #[test]
    fn frame_draws_only_the_border() {
        let shape = ShapeObject {
            shape: ShapeKind::Frame,
            stroke_dots: 1.0,
            filled: false,
        };
        let img = rasterize(&shape, 4, 3);
        let rows: Vec<Vec<u8>> = (0..3)
            .map(|y| (0..4).map(|x| img.get(x, y)).collect())
            .collect();
        assert_eq!(rows[0], vec![0, 0, 0, 0]);
        assert_eq!(rows[1], vec![0, 255, 255, 0]);
        assert_eq!(rows[2], vec![0, 0, 0, 0]);
    }

    #[test]
    fn line_is_a_centered_horizontal_band() {
        let shape = ShapeObject {
            shape: ShapeKind::Line,
            stroke_dots: 1.0,
            filled: false,
        };
        let img = rasterize(&shape, 4, 5);
        let rows: Vec<Vec<u8>> = (0..5)
            .map(|y| (0..4).map(|x| img.get(x, y)).collect())
            .collect();
        assert_eq!(rows[2], vec![0, 0, 0, 0]);
        assert!(rows[0].iter().all(|v| *v == 255));
        assert!(rows[4].iter().all(|v| *v == 255));
    }
}
