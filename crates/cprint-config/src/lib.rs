//! Configuration for CatPrint Studio: device profiles, paper presets,
//! battery estimation and XDG-backed persistence.
//!
//! All hardware-dependent values live in [`DeviceProfile`] rather than in code.
//! Built-in profiles are always available; user entries override them by id.

pub mod battery;
pub mod calibration;
pub mod config;
pub mod error;
pub mod paper;
pub mod profile;
pub mod xdg;

pub use battery::{
    battery_level, cell_voltage_mv, corrected_voltage_v, soc_for_voltage, soc_percent, BatteryLevel,
};
pub use calibration::{
    calibration_from_margins, feed_scale_from_measurement, margins_mismatch_mm, paper_geometry,
    sanitize_feed_scale, CalibrationConfig, MarginMeasurements, PaperCalibration, PaperGeometry,
    StaggerPhase, DEFAULT_SAFETY_MARGIN_MM, FEED_SCALE_MAX, FEED_SCALE_MIN, FEED_TEST_LENGTH_MM,
};
pub use config::{AppConfig, ConfigStore, ConnectConfig, EditorConfig, PrintConfig, UpdateConfig};
pub use error::ConfigError;
pub use paper::{
    builtin_paper_profiles, default_paper_profile, papers_for_device, print_area_mm, PaperProfile,
};
pub use profile::{
    builtin_device_profiles, default_1s_curve, default_device_profile, match_device, normalize_mac,
    BatteryConfig, DeviceIdentity, DeviceProfile, HeadConfig, MatchRule, MatchSource, PrinterCaps,
    ProfileMatch, TransportConfig,
};
pub use xdg::{
    atomic_write, config_dir, config_path, device_profiles_path, paper_profiles_path, state_dir,
    state_path, CONFIG_FILE, DEVICE_PROFILES_FILE, PAPER_PROFILES_FILE, STATE_FILE,
};
