//! Render pipeline errors.

use thiserror::Error;

/// Failures that can happen while turning a document into a printable raster.
#[derive(Debug, Error)]
pub enum RenderError {
    /// Image decoding or pixel access failed.
    #[error("ошибка изображения: {0}")]
    Image(#[from] image::ImageError),
    /// A font could not be found or rasterized.
    #[error("ошибка шрифта: {0}")]
    Font(String),
    /// An asset could not be decoded.
    #[error("не удалось декодировать ассет: {0}")]
    Decode(String),
    /// Rendering parameters are unusable (zero size, no paper area, …).
    #[error("некорректные параметры рендера: {0}")]
    BadParams(String),
    /// A barcode could not be encoded.
    #[error("ошибка кодирования кода: {0}")]
    Code(String),
}
