//! Non-destructive tonal adjustments applied in a fixed order:
//! brightness → contrast → gamma → invert.

use cprint_doc::EffectStack;
use rayon::prelude::*;

use crate::gray::GrayImage;

fn clamp_u8(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// Applies one pixel of the effect stack. Exposed for tests and reuse.
pub fn apply_pixel(value: u8, fx: &EffectStack) -> u8 {
    let fx = fx.sanitized();
    let mut v = value as f32 + fx.brightness * 255.0;
    let factor = 1.0 + fx.contrast;
    v = (v - 127.5) * factor + 127.5;
    v = if v <= 0.0 {
        0.0
    } else {
        255.0 * (v / 255.0).powf(1.0 / fx.gamma)
    };
    if fx.invert {
        v = 255.0 - v;
    }
    clamp_u8(v)
}

/// Applies the effect stack to every pixel of `img` in place.
pub fn apply_effects(img: &mut GrayImage, fx: &EffectStack) {
    if fx.is_neutral() {
        return;
    }
    let fx = fx.sanitized();
    img.data
        .par_chunks_mut(4096)
        .for_each(|chunk| chunk.iter_mut().for_each(|v| *v = apply_pixel(*v, &fx)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(brightness: f32, contrast: f32, gamma: f32, invert: bool) -> EffectStack {
        EffectStack {
            brightness,
            contrast,
            gamma,
            invert,
        }
    }

    #[test]
    fn brightness_is_additive_offset_scaled_by_255() {
        let mut img = GrayImage::from_raw(3, 1, vec![0, 128, 255]).unwrap();
        apply_effects(&mut img, &stack(0.1, 0.0, 1.0, false));
        assert_eq!(img.data, vec![26, 154, 255]);
        apply_effects(&mut img, &stack(-0.1, 0.0, 1.0, false));
        assert_eq!(img.data, vec![1, 129, 230]);
    }

    #[test]
    fn contrast_uses_factor_one_plus_value() {
        let mut img = GrayImage::from_raw(3, 1, vec![0, 128, 255]).unwrap();
        apply_effects(&mut img, &stack(0.0, -0.5, 1.0, false));
        assert_eq!(img.data, vec![64, 128, 191]);
    }

    #[test]
    fn gamma_uses_inverse_exponent() {
        let mut img = GrayImage::from_raw(2, 1, vec![64, 255]).unwrap();
        apply_effects(&mut img, &stack(0.0, 0.0, 2.0, false));
        assert_eq!(img.data, vec![128, 255]);
    }

    #[test]
    fn invert_and_fixed_order() {
        let mut img = GrayImage::from_raw(1, 1, vec![64]).unwrap();
        apply_effects(&mut img, &stack(0.0, 0.0, 1.0, true));
        assert_eq!(img.data, vec![191]);
        // brightness is applied before inversion: 64 + 51 = 115, inverted = 140.
        let mut second = GrayImage::from_raw(1, 1, vec![64]).unwrap();
        apply_effects(&mut second, &stack(0.2, 0.0, 1.0, true));
        assert_eq!(second.data, vec![140]);
    }

    #[test]
    fn neutral_stack_is_a_noop() {
        let mut img = GrayImage::from_raw(1, 1, vec![77]).unwrap();
        apply_effects(&mut img, &EffectStack::default());
        assert_eq!(img.data, vec![77]);
    }
}
