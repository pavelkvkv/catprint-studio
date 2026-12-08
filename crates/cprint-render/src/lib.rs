//! Render pipeline for CatPrint Studio.
//!
//! The same code produces the grayscale "original" preview and the packed
//! 1-bit raster sent to the printer. The printable paper strip is masked at the
//! last step, so no object can ever leak dots outside the head's safe area.

pub mod calibration;
pub mod code;
pub mod dither;
pub mod effects;
pub mod error;
pub mod gray;
pub mod pack;
pub mod render;
pub mod resize;
pub mod shape;
pub mod stagger;
pub mod text;

pub use calibration::{feed_pattern, margins_pattern, stagger_pattern, PatternGeometry};
pub use code::{
    code_grid, code_modules, data_matrix_modules, rasterize_code, rasterize_code_rect,
    rasterize_code_with_symbol, rasterize_data_matrix, MAX_CODE_SIDE_DOTS, MAX_QUIET_ZONE_MODULES,
};
pub use dither::{quantize, quantize_at};
pub use effects::apply_effects;
pub use error::RenderError;
pub use gray::GrayImage;
pub use pack::{pack_raster, unpack_paper_bits};
pub use render::{raster_is_valid, RenderOutput, RenderParams, RenderWarning, Renderer};
pub use resize::{resize_gray, ResizeMode};
pub use stagger::{stagger_gray, stagger_paper_bits, stagger_preview_allowed, StaggerPreview};
pub use text::{FontBook, TextRaster};

pub use cprint_doc::PackedRaster;
