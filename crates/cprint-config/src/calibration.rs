//! Per-device calibration stored in the printer profile.
//!
//! Horizontal values are kept per paper preset (a roll sits differently in the
//! head), in millimetres, so a DPI change never invalidates them. The vertical
//! feed scale is a property of the mechanism and is applied once, immediately
//! before a job is sent. The stagger phase records which interleaved nozzle
//! row is higher; it is measured on paper and used by future
//! interlace-aware preview work.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::paper::PaperProfile;

/// Vertical stagger of the print head: the head has two interleaved nozzle
/// rows, so adjacent *columns* are printed half a dot apart in the feed
/// direction. Vertical lines stay straight; horizontal lines become a fine
/// wave. The phase is needed by the future interlace-aware preview.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StaggerPhase {
    /// Not measured yet.
    #[default]
    Unknown,
    /// Both column groups print at the same height (measured, no stagger).
    None,
    /// Columns 1,3,5,… (1-based; `x % 2 == 0` in zero-based code) are half a
    /// dot higher.
    OddHigher,
    /// Columns 2,4,6,… (`x % 2 == 1` in zero-based code) are half a dot
    /// higher.
    EvenHigher,
}

/// Unknown strings degrade to [`StaggerPhase::Unknown`] instead of making
/// serde reject the whole `device_profiles.toml` and silently dropping every
/// user profile.
impl<'de> Deserialize<'de> for StaggerPhase {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(match value.as_str() {
            "none" => Self::None,
            "odd_higher" => Self::OddHigher,
            "even_higher" => Self::EvenHigher,
            _ => Self::Unknown,
        })
    }
}

/// Measured horizontal geometry for one paper preset on one device.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct PaperCalibration {
    /// Left edge of the printable strip relative to the print head, mm.
    pub offset_mm: f32,
    /// Width of the printable strip, mm.
    pub width_mm: f32,
    /// Physical tape width measured with a ruler, mm. `0` means "unknown; use
    /// the paper preset". Persisted so the wizard reopens with the value the
    /// user actually entered instead of the preset default.
    pub paper_width_mm: f32,
    /// Entered margins and safety inset, mm. Stored verbatim so the fields
    /// reappear unchanged after a restart or a re-apply.
    pub left_mm: f32,
    pub right_mm: f32,
    pub safety_mm: f32,
}

impl Default for PaperCalibration {
    fn default() -> Self {
        Self {
            offset_mm: 0.0,
            width_mm: 0.0,
            paper_width_mm: 0.0,
            left_mm: 0.0,
            right_mm: 0.0,
            safety_mm: 0.0,
        }
    }
}

impl PaperCalibration {
    pub fn new(offset_mm: f32, width_mm: f32) -> Self {
        Self::default().sanitized_with(offset_mm, width_mm)
    }

    fn sanitized_with(mut self, offset_mm: f32, width_mm: f32) -> Self {
        self.offset_mm = offset_mm;
        self.width_mm = width_mm;
        self.sanitized()
    }

    pub fn sanitized(&self) -> Self {
        Self {
            offset_mm: if self.offset_mm.is_finite() {
                self.offset_mm.clamp(0.0, 1000.0)
            } else {
                0.0
            },
            width_mm: if self.width_mm.is_finite() {
                self.width_mm.clamp(1.0, 1000.0)
            } else {
                1.0
            },
            paper_width_mm: if self.paper_width_mm.is_finite() {
                self.paper_width_mm.clamp(0.0, 1000.0)
            } else {
                0.0
            },
            left_mm: if self.left_mm.is_finite() {
                self.left_mm.clamp(0.0, 1000.0)
            } else {
                0.0
            },
            right_mm: if self.right_mm.is_finite() {
                self.right_mm.clamp(0.0, 1000.0)
            } else {
                0.0
            },
            safety_mm: if self.safety_mm.is_finite() {
                self.safety_mm.clamp(0.0, 1000.0)
            } else {
                0.0
            },
        }
    }

    /// Records the measured physical tape width. Values outside a sane range
    /// are ignored, keeping the calibration usable with the preset width.
    pub fn with_paper_width(mut self, paper_width_mm: f32) -> Self {
        if paper_width_mm.is_finite() && (5.0..=500.0).contains(&paper_width_mm) {
            self.paper_width_mm = paper_width_mm;
        }
        self
    }

    /// Records the entered margins and safety inset verbatim.
    pub fn with_margins(mut self, left_mm: f32, right_mm: f32, safety_mm: f32) -> Self {
        if left_mm.is_finite() && right_mm.is_finite() && safety_mm.is_finite() {
            self.left_mm = left_mm;
            self.right_mm = right_mm;
            self.safety_mm = safety_mm;
        }
        self
    }

    pub fn is_valid(&self) -> bool {
        self.offset_mm.is_finite()
            && self.width_mm.is_finite()
            && self.width_mm >= 1.0
            && self.offset_mm >= 0.0
    }
}

/// Resolved printable strip inside the head, in printer dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperGeometry {
    pub width_dots: u32,
    pub offset_dots: u32,
}

/// Measurements entered after printing the margin sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarginMeasurements {
    /// Physical tape width, mm.
    pub paper_width_mm: f32,
    /// Paper edge to the printed frame's left edge, mm.
    pub left_mm: f32,
    /// Printed frame's right edge to the paper edge, mm.
    pub right_mm: f32,
    /// Desired blank margin on both sides of the new printable strip, mm.
    pub safety_mm: f32,
}

/// Calibration persisted in `DeviceProfile`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct CalibrationConfig {
    /// Vertical row-count multiplier: `1.0` sends rows unchanged; `1.04`
    /// duplicates ~4 % of rows so the physical length matches millimetres.
    pub feed_scale: f32,
    pub stagger: StaggerPhase,
    /// Per paper-profile id horizontal measurements.
    pub papers: BTreeMap<String, PaperCalibration>,
}

impl Default for CalibrationConfig {
    fn default() -> Self {
        Self {
            feed_scale: 1.0,
            stagger: StaggerPhase::Unknown,
            papers: BTreeMap::new(),
        }
    }
}

pub const FEED_SCALE_MIN: f32 = 0.8;
pub const FEED_SCALE_MAX: f32 = 1.25;
/// Nominal length of the feed calibration ruler.
pub const FEED_TEST_LENGTH_MM: f32 = 100.0;
pub const DEFAULT_SAFETY_MARGIN_MM: f32 = 1.0;

pub fn sanitize_feed_scale(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(FEED_SCALE_MIN, FEED_SCALE_MAX)
    } else {
        1.0
    }
}

impl CalibrationConfig {
    /// Defensive copy for hand-edited TOML: non-finite values never reach the
    /// printer or the render geometry.
    pub fn sanitized(&self) -> Self {
        let mut papers = BTreeMap::new();
        for (id, value) in &self.papers {
            if id.trim().is_empty() || !value.is_valid() {
                continue;
            }
            papers.insert(id.clone(), value.sanitized());
        }
        Self {
            feed_scale: sanitize_feed_scale(self.feed_scale),
            stagger: self.stagger,
            papers,
        }
    }

    /// Effective feed multiplier; always finite and within safe bounds.
    pub fn feed_scale(&self) -> f32 {
        sanitize_feed_scale(self.feed_scale)
    }

    /// Paper ids are compared case-insensitively, like every other profile id.
    pub fn paper(&self, paper_id: &str) -> Option<PaperCalibration> {
        self.papers.get(paper_id).copied().or_else(|| {
            self.papers
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(paper_id))
                .map(|(_, value)| *value)
        })
    }

    /// Replaces a case-variant duplicate so the map has one entry per paper.
    pub fn set_paper(&mut self, paper_id: &str, value: PaperCalibration) -> bool {
        let value = value.sanitized();
        if paper_id.trim().is_empty() || !value.is_valid() {
            return false;
        }
        self.papers
            .retain(|id, _| !id.eq_ignore_ascii_case(paper_id));
        self.papers.insert(paper_id.to_string(), value);
        true
    }

    pub fn remove_paper(&mut self, paper_id: &str) -> bool {
        let before = self.papers.len();
        self.papers
            .retain(|id, _| !id.eq_ignore_ascii_case(paper_id));
        self.papers.len() != before
    }
}

fn dots_per_mm(dpi: f32) -> f32 {
    if dpi.is_finite() && dpi > 1.0 {
        dpi / 25.4
    } else {
        8.0
    }
}

/// Resolves the effective printable strip: a measured calibration wins over
/// the generic paper preset. The fallback reproduces the historical preset
/// behaviour exactly (centred unless `offset_dots` is set).
pub fn paper_geometry(
    calibration: &CalibrationConfig,
    paper: &PaperProfile,
    head_width_dots: u32,
    dpi: f32,
) -> PaperGeometry {
    let head = (head_width_dots.max(8)) & !7;
    let dpm = dots_per_mm(dpi);
    let measured = calibration.paper(&paper.id);
    // The ruler measurement of the tape wins over the preset declaration when
    // it exists; otherwise the preset is the safety bound.
    let declared_mm = measured
        .filter(|value| value.paper_width_mm > 0.0)
        .map(|value| value.paper_width_mm)
        .unwrap_or(paper.paper_width_mm);
    // Never let a preset or a hand-edited calibration put ink beyond the tape.
    let declared = (declared_mm.max(0.1) * dpm).round() as i64;
    let max_width = declared.clamp(8, head as i64) as u32;

    if let Some(measured) = measured {
        if measured.is_valid() {
            let width =
                ((measured.width_mm * dpm).round() as i64).clamp(8, max_width as i64) as u32;
            let max_offset = head.saturating_sub(width);
            let offset =
                ((measured.offset_mm * dpm).round() as i64).clamp(0, max_offset as i64) as u32;
            return PaperGeometry {
                width_dots: width,
                offset_dots: offset,
            };
        }
    }

    let width = paper.print_area_dots.clamp(8, max_width);
    let offset = match paper.offset_dots {
        Some(offset) => (offset.max(0) as u32).min(head.saturating_sub(width)),
        None => head.saturating_sub(width) / 2,
    };
    PaperGeometry {
        width_dots: width,
        offset_dots: offset,
    }
}

/// Turns ruler measurements into calibrated millimetres.
///
/// `current_offset_mm`/`current_width_mm` describe the frame that was printed
/// (the current effective geometry). The entered margins are kept as the
/// margins of the new strip: its width is `tape - left - right - 2*safety`,
/// and its left edge is placed `left + safety` from the measured tape edge.
/// If the tape overhangs the head, the strip is clipped to the intersection.
pub fn calibration_from_margins(
    current_offset_mm: f32,
    current_width_mm: f32,
    measured: MarginMeasurements,
    head_width_mm: f32,
) -> Option<PaperCalibration> {
    let values = [
        current_offset_mm,
        current_width_mm,
        measured.paper_width_mm,
        measured.left_mm,
        measured.right_mm,
        measured.safety_mm,
        head_width_mm,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    if current_width_mm <= 0.0
        || head_width_mm <= 0.0
        || !(5.0..=500.0).contains(&measured.paper_width_mm)
        || measured.left_mm < 0.0
        || measured.right_mm < 0.0
        || measured.safety_mm < 0.0
        || measured.left_mm + measured.right_mm >= measured.paper_width_mm
    {
        return None;
    }

    let paper_left_mm = current_offset_mm - measured.left_mm;
    let paper_right_mm = paper_left_mm + measured.paper_width_mm;
    // The strip must fit both the head and the measured tape. If the tape
    // overhangs the head on one side, clipping the offset alone would push the
    // other edge off the tape, so the width is reduced to the intersection.
    let visible_left = paper_left_mm.max(0.0);
    let visible_right = paper_right_mm.min(head_width_mm);
    if visible_right - visible_left < 1.0 {
        return None;
    }
    let width_mm =
        (measured.paper_width_mm - measured.left_mm - measured.right_mm - 2.0 * measured.safety_mm)
            .min(head_width_mm)
            .min(visible_right - visible_left);
    if width_mm < 1.0 {
        return None;
    }
    let desired_left_mm = paper_left_mm + measured.left_mm + measured.safety_mm;
    let offset_mm = desired_left_mm.clamp(visible_left, visible_right - width_mm);
    Some(
        PaperCalibration::new(offset_mm, width_mm)
            .with_paper_width(measured.paper_width_mm)
            .with_margins(measured.left_mm, measured.right_mm, measured.safety_mm),
    )
}

/// How far the measured margins disagree with the tape width, mm. A value
/// above ~2 mm means one of the ruler readings is likely wrong.
pub fn margins_mismatch_mm(current_width_mm: f32, measured: MarginMeasurements) -> f32 {
    (measured.left_mm + measured.right_mm + current_width_mm - measured.paper_width_mm).abs()
}

/// `expected / measured`: printing an `expected`-long ruler produced
/// `measured` millimetres, so rows must be stretched by that ratio.
pub fn feed_scale_from_measurement(expected_mm: f32, measured_mm: f32) -> Option<f32> {
    if !expected_mm.is_finite()
        || !measured_mm.is_finite()
        || expected_mm <= 0.0
        || measured_mm <= 0.0
    {
        return None;
    }
    let raw = expected_mm / measured_mm;
    if !(FEED_SCALE_MIN..=FEED_SCALE_MAX).contains(&raw) {
        return None;
    }
    Some(raw.clamp(FEED_SCALE_MIN, FEED_SCALE_MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paper::{builtin_paper_profiles, PaperProfile};

    fn paper(id: &str) -> PaperProfile {
        builtin_paper_profiles()
            .into_iter()
            .find(|paper| paper.id == id)
            .expect("builtin paper")
    }

    #[test]
    fn defaults_are_neutral() {
        let calibration = CalibrationConfig::default();
        assert_eq!(calibration.feed_scale(), 1.0);
        assert_eq!(calibration.stagger, StaggerPhase::Unknown);
        assert!(calibration.papers.is_empty());
    }

    #[test]
    fn unknown_stagger_phase_does_not_discard_the_profile() {
        let calibration: CalibrationConfig =
            serde_json::from_str(r#"{"stagger": "future-mode"}"#).unwrap();
        assert_eq!(calibration.stagger, StaggerPhase::Unknown);
    }

    #[test]
    fn legacy_json_without_calibration_uses_neutral_defaults() {
        let calibration: CalibrationConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(calibration, CalibrationConfig::default());
        let json = serde_json::to_string(&calibration).unwrap();
        let back: CalibrationConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, calibration);
    }

    #[test]
    fn fallback_geometry_matches_the_old_preset_behaviour() {
        let calibration = CalibrationConfig::default();
        let geometry = paper_geometry(&calibration, &paper("paper-30"), 384, 203.0);
        assert_eq!(geometry.width_dots, 192);
        assert_eq!(geometry.offset_dots, 96);

        let mut offset = paper("paper-30");
        offset.offset_dots = Some(4);
        let geometry = paper_geometry(&calibration, &offset, 384, 203.0);
        assert_eq!(geometry.offset_dots, 4);
    }

    #[test]
    fn calibrated_millimetres_override_the_preset() {
        let mut calibration = CalibrationConfig::default();
        assert!(calibration.set_paper("paper-30", PaperCalibration::new(10.0, 28.0)));
        let geometry = paper_geometry(&calibration, &paper("paper-30"), 384, 203.0);
        assert_eq!(geometry.width_dots, 224); // 28 mm * 8 dots/mm
        assert_eq!(geometry.offset_dots, 80); // 10 mm * 8 dots/mm
    }

    #[test]
    fn calibration_in_millimetres_survives_a_dpi_change() {
        let mut calibration = CalibrationConfig::default();
        calibration.set_paper("paper-30", PaperCalibration::new(10.0, 28.0));
        let at_203 = paper_geometry(&calibration, &paper("paper-30"), 384, 203.0);
        let at_300 = paper_geometry(&calibration, &paper("paper-30"), 576, 300.0);
        assert_eq!(at_203.width_dots, 224);
        assert_eq!(at_203.offset_dots, 80);
        // 28 mm and 10 mm are preserved, only the dot grid changes.
        assert_eq!(at_300.width_dots, 331);
        assert_eq!(at_300.offset_dots, 118);
    }

    #[test]
    fn calibrated_width_never_exceeds_the_declared_tape_width() {
        let mut calibration = CalibrationConfig::default();
        calibration.set_paper("paper-30", PaperCalibration::new(0.0, 35.0));
        let geometry = paper_geometry(&calibration, &paper("paper-30"), 384, 203.0);
        // A 30 mm preset may not be widened to 35 mm by a hand-edited profile.
        assert_eq!(geometry.width_dots, 240);
        assert_eq!(geometry.offset_dots, 0);
    }

    #[test]
    fn calibrated_geometry_is_clamped_to_the_head() {
        let mut calibration = CalibrationConfig::default();
        calibration.set_paper("paper-57", PaperCalibration::new(50.0, 60.0));
        let geometry = paper_geometry(&calibration, &paper("paper-57"), 384, 203.0);
        assert_eq!(geometry.width_dots, 384);
        assert_eq!(geometry.offset_dots, 0);
    }

    #[test]
    fn paper_lookup_is_case_insensitive_and_replaces_duplicates() {
        let mut calibration = CalibrationConfig::default();
        calibration.set_paper("Paper-30", PaperCalibration::new(1.0, 2.0));
        calibration.set_paper("paper-30", PaperCalibration::new(3.0, 4.0));
        assert_eq!(calibration.papers.len(), 1);
        assert_eq!(
            calibration.paper("PAPER-30"),
            Some(PaperCalibration::new(3.0, 4.0))
        );
        assert!(calibration.remove_paper("paper-30"));
        assert!(calibration.paper("paper-30").is_none());
    }

    #[test]
    fn symmetric_margins_are_kept_with_the_safety_inset() {
        // 30 mm tape, 24 mm frame at 12 mm from the head edge: 3 mm margins.
        let measured = MarginMeasurements {
            paper_width_mm: 30.0,
            left_mm: 3.0,
            right_mm: 3.0,
            safety_mm: 1.0,
        };
        let calibration =
            calibration_from_margins(12.0, 24.0, measured, 48.0).expect("calibration");
        assert!((calibration.offset_mm - 13.0).abs() < 0.001);
        assert!((calibration.width_mm - 22.0).abs() < 0.001);
        assert_eq!(calibration.left_mm, 3.0);
        assert_eq!(calibration.right_mm, 3.0);
        assert_eq!(calibration.safety_mm, 1.0);
    }

    #[test]
    fn entered_asymmetric_margins_are_preserved() {
        // The user wants 4.9 mm on the left and 3.1 mm on the right; the
        // calibrated strip must keep that asymmetry instead of being centred.
        let measured = MarginMeasurements {
            paper_width_mm: 56.1,
            left_mm: 4.9,
            right_mm: 3.1,
            safety_mm: 0.0,
        };
        let calibration = calibration_from_margins(0.0, 48.0, measured, 48.0).expect("calibration");
        assert!((calibration.width_mm - 48.0).abs() < 0.001); // head cap
        assert!((calibration.offset_mm - 0.0).abs() < 0.001);
        assert!((calibration.left_mm - 4.9).abs() < 0.001);
        assert!((calibration.right_mm - 3.1).abs() < 0.001);
        assert_eq!(calibration.safety_mm, 0.0);
    }

    #[test]
    fn strip_is_clipped_to_the_tape_when_it_overhangs_the_head() {
        // 40 mm tape starts 3 mm left of the head; the strip must stay inside
        // both the tape and the head even after applying the entered margins.
        let measured = MarginMeasurements {
            paper_width_mm: 40.0,
            left_mm: 3.0,
            right_mm: 21.0,
            safety_mm: 1.0,
        };
        let calibration = calibration_from_margins(0.0, 16.0, measured, 48.0).expect("calibration");
        assert!((calibration.width_mm - 14.0).abs() < 0.001);
        assert!((calibration.offset_mm - 1.0).abs() < 0.001);
    }

    #[test]
    fn tape_outside_the_head_is_rejected() {
        let measured = MarginMeasurements {
            paper_width_mm: 10.0,
            left_mm: 0.0,
            right_mm: 9.0,
            safety_mm: 1.0,
        };
        // Paper begins exactly at the right head edge: there is no visible
        // strip to print on.
        assert!(calibration_from_margins(48.0, 10.0, measured, 48.0).is_none());
    }

    #[test]
    fn requested_width_never_exceeds_the_head() {
        let measured = MarginMeasurements {
            paper_width_mm: 57.0,
            left_mm: 0.0,
            right_mm: 0.0,
            safety_mm: 0.0,
        };
        let calibration = calibration_from_margins(0.0, 48.0, measured, 48.0).expect("calibration");
        assert!((calibration.width_mm - 48.0).abs() < 0.001);
        assert!((calibration.offset_mm - 0.0).abs() < 0.001);
    }

    #[test]
    fn impossible_measurements_are_rejected() {
        let bad = MarginMeasurements {
            paper_width_mm: 30.0,
            left_mm: 20.0,
            right_mm: 20.0,
            safety_mm: 1.0,
        };
        assert!(calibration_from_margins(12.0, 24.0, bad, 48.0).is_none());
        let nan = MarginMeasurements {
            paper_width_mm: f32::NAN,
            left_mm: 1.0,
            right_mm: 1.0,
            safety_mm: 1.0,
        };
        assert!(calibration_from_margins(12.0, 24.0, nan, 48.0).is_none());
        let too_wide = MarginMeasurements {
            paper_width_mm: 30.0,
            left_mm: 1.0,
            right_mm: 1.0,
            safety_mm: 20.0,
        };
        assert!(calibration_from_margins(12.0, 24.0, too_wide, 48.0).is_none());
    }

    #[test]
    fn feed_scale_is_expected_over_measured() {
        let scale = feed_scale_from_measurement(100.0, 96.0).unwrap();
        assert!((scale - 100.0 / 96.0).abs() < 1e-4);
        let scale = feed_scale_from_measurement(100.0, 104.0).unwrap();
        assert!((scale - 100.0 / 104.0).abs() < 1e-4);
        assert!(feed_scale_from_measurement(100.0, 0.0).is_none());
        assert!(feed_scale_from_measurement(100.0, f32::NAN).is_none());
        assert!(feed_scale_from_measurement(100.0, 60.0).is_none());
        assert!(feed_scale_from_measurement(100.0, 140.0).is_none());
    }

    #[test]
    fn sanitize_rejects_non_finite_calibration() {
        let mut calibration = CalibrationConfig {
            feed_scale: f32::NAN,
            stagger: StaggerPhase::OddHigher,
            papers: BTreeMap::new(),
        };
        calibration.papers.insert(
            "paper-30".to_string(),
            PaperCalibration {
                offset_mm: f32::INFINITY,
                width_mm: 28.0,
                paper_width_mm: 30.0,
                left_mm: 1.0,
                right_mm: 1.0,
                safety_mm: 0.0,
            },
        );
        let clean = calibration.sanitized();
        assert_eq!(clean.feed_scale, 1.0);
        assert_eq!(clean.stagger, StaggerPhase::OddHigher);
        assert!(clean.papers.is_empty());
    }
}
