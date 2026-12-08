//! Core document model for CatPrint Studio.
//!
//! This crate is UI- and transport-agnostic: it owns the scene graph, the
//! undo history and the `.cprint` (ZIP) project container. The only contract
//! shared with the printer is [`PackedRaster`].

pub mod code;
pub mod document;
pub mod error;
pub mod project;
pub mod types;
pub mod undo;

pub use code::{
    decode_input, expand_prefix, micro_qr_incompatible_ec, vertical_quiet_zone_modules,
    CodeInputError, CodeInputFormat, CodeObject, CodePrefix, CodeSymbology, DataMatrixSymbol,
    MicroQrVersion, ModuleGrid, QrCodeOption, QrEcLevel,
};
pub use document::{
    Document, ImageAsset, DEFAULT_CANVAS_HEIGHT_DOTS, DEFAULT_PAPER_PROFILE_ID, FORMAT_VERSION,
    MAX_CANVAS_HEIGHT_DOTS, MIN_CANVAS_HEIGHT_DOTS,
};
pub use error::ProjectError;
pub use project::{load_project, project_from_bytes, project_to_bytes, save_project_atomic};
pub use types::{
    Align, AssetId, BayerSize, Crop, EffectStack, FontStyle, Guide, GuideAxis, ObjectId,
    ObjectKind, OutputMode, PackedRaster, PaintPoint, PaintStroke, QuantSettings, SceneObject,
    ShapeKind, ShapeObject, TextObject, Transform, DEFAULT_MIN_TEXT_HEIGHT_DOTS,
};
pub use undo::{CoalesceKey, EditorHistory, COALESCE_WINDOW, HISTORY_CAPACITY};
