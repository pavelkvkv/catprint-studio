//! Calibration wizard state and actions.
//!
//! The wizard never touches the document or undo history: measurements are
//! device settings and are saved into the active printer profile.

use std::time::Instant;

use cprint_config::{
    calibration_from_margins, feed_scale_from_measurement, margins_mismatch_mm, DeviceProfile,
    MarginMeasurements, PaperCalibration, StaggerPhase, DEFAULT_SAFETY_MARGIN_MM,
    FEED_TEST_LENGTH_MM,
};
use cprint_doc::PackedRaster;
use cprint_render::PatternGeometry;

use crate::state::{App, Dialog};
use crate::util;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalibrationStage {
    #[default]
    Margins,
    Feed,
    Stagger,
}

impl CalibrationStage {
    pub const ALL: [CalibrationStage; 3] = [
        CalibrationStage::Margins,
        CalibrationStage::Feed,
        CalibrationStage::Stagger,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CalibrationStage::Margins => "Поля и ширина",
            CalibrationStage::Feed => "Прокрутка ленты",
            CalibrationStage::Stagger => "Шахматная печать",
        }
    }
}

pub struct CalibrationWizard {
    /// Identity of the device/paper the inputs were prepared for.
    pub profile_id: String,
    pub paper_id: String,
    pub stage: CalibrationStage,
    /// Physical tape width measured with a ruler, mm.
    pub paper_width_mm: f32,
    /// Tape edge to the printed frame's left edge, mm.
    pub left_mm: f32,
    /// Printed frame's right edge to the tape edge, mm.
    pub right_mm: f32,
    /// Blank margin kept on both sides of the new strip, mm.
    pub safety_mm: f32,
    /// Length measured between the two bold bars of the feed ruler, mm.
    pub measured_feed_mm: f32,
    pub stagger: StaggerPhase,
    /// A sheet was actually sent for each stage in this dialog session. The
    /// apply buttons wait for it: changing the print geometry without seeing
    /// the sample could put ink outside the real tape.
    pub printed: [bool; 3],
}

impl Default for CalibrationWizard {
    fn default() -> Self {
        Self {
            profile_id: String::new(),
            paper_id: String::new(),
            stage: CalibrationStage::Margins,
            paper_width_mm: 57.0,
            left_mm: 4.5,
            right_mm: 4.5,
            safety_mm: DEFAULT_SAFETY_MARGIN_MM,
            measured_feed_mm: FEED_TEST_LENGTH_MM,
            stagger: StaggerPhase::Unknown,
            printed: [false; 3],
        }
    }
}

impl CalibrationWizard {
    /// Prepares the inputs from the current effective geometry so the first
    /// measurements are always relative to something the user can see.
    pub fn from_app(app: &App) -> Self {
        let geometry = app.paper_geometry();
        let dpm = app.dots_per_mm();
        let width_mm = geometry.width_dots as f32 / dpm;
        let saved = app.profile.calibration.paper(&app.paper.id);
        let paper_width_mm = saved
            .filter(|value| value.paper_width_mm > 0.0)
            .map(|value| value.paper_width_mm)
            .unwrap_or(app.paper.paper_width_mm)
            .max(width_mm);
        let (left_mm, right_mm, safety_mm) = match saved {
            Some(value) if value.left_mm + value.right_mm > 0.0 => {
                (value.left_mm, value.right_mm, value.safety_mm)
            }
            _ => {
                let margin = ((paper_width_mm - width_mm) / 2.0).max(0.0);
                (margin, margin, DEFAULT_SAFETY_MARGIN_MM)
            }
        };
        Self {
            profile_id: app.profile.id.clone(),
            paper_id: app.paper.id.clone(),
            stage: CalibrationStage::Margins,
            paper_width_mm,
            left_mm,
            right_mm,
            safety_mm,
            measured_feed_mm: FEED_TEST_LENGTH_MM,
            stagger: app.profile.calibration.stagger,
            printed: [false; 3],
        }
    }

    pub fn stage_index(&self) -> usize {
        match self.stage {
            CalibrationStage::Margins => 0,
            CalibrationStage::Feed => 1,
            CalibrationStage::Stagger => 2,
        }
    }

    pub fn printed_current_stage(&self) -> bool {
        self.printed[self.stage_index()]
    }
}

impl App {
    pub fn open_calibration(&mut self) {
        self.calibration = CalibrationWizard::from_app(self);
        self.calibration_tex = None;
        // A sample from a previous dialog session must not unlock Apply.
        self.pending_calibration_stage = None;
        self.dialog = Dialog::Calibration;
    }

    /// Current strip in millimetres (offset from the head edge, width).
    pub fn current_paper_mm(&self) -> (f32, f32) {
        let geometry = self.paper_geometry();
        let dpm = self.dots_per_mm();
        (
            geometry.offset_dots as f32 / dpm,
            geometry.width_dots as f32 / dpm,
        )
    }

    pub fn head_width_mm(&self) -> f32 {
        self.head_width_dots() as f32 / self.dots_per_mm()
    }

    pub fn margin_measurements(&self) -> MarginMeasurements {
        MarginMeasurements {
            paper_width_mm: self.calibration.paper_width_mm,
            left_mm: self.calibration.left_mm,
            right_mm: self.calibration.right_mm,
            safety_mm: self.calibration.safety_mm,
        }
    }

    /// What the "Применить" button would store for the current measurements.
    pub fn computed_paper_calibration(&self) -> Option<PaperCalibration> {
        let (offset_mm, width_mm) = self.current_paper_mm();
        let mut measured = self.margin_measurements();
        // The preset declares the physical media width; a typo in the ruler
        // input must not silently widen the mask beyond the real tape.
        measured.paper_width_mm = measured
            .paper_width_mm
            .min(self.paper.paper_width_mm.max(0.1));
        calibration_from_margins(offset_mm, width_mm, measured, self.head_width_mm())
    }

    /// Difference between the measured margins and the tape width. A large
    /// value means one of the three ruler readings is inconsistent.
    pub fn margins_mismatch_mm(&self) -> f32 {
        let (_, width_mm) = self.current_paper_mm();
        margins_mismatch_mm(width_mm, self.margin_measurements())
    }

    pub fn calibration_pattern(&self) -> Option<PackedRaster> {
        let geometry = PatternGeometry {
            head_width_dots: self.head_width_dots(),
            paper_offset_dots: self.paper_offset_dots(),
            paper_width_dots: self.paper_width_dots(),
            dpi: self.dpi(),
        };
        match self.calibration.stage {
            CalibrationStage::Margins => cprint_render::margins_pattern(&geometry),
            CalibrationStage::Feed => cprint_render::feed_pattern(&geometry, FEED_TEST_LENGTH_MM),
            CalibrationStage::Stagger => cprint_render::stagger_pattern(&geometry),
        }
    }

    /// Builds the sheet, uploads a preview and prints it *without* the feed
    /// correction, so measuring the result calibrates the raw mechanism.
    pub fn start_calibration_print(&mut self, ctx: &egui::Context) {
        if self.print_progress.is_some() {
            self.toast("Печать уже идёт", false);
            return;
        }
        let Some(raster) = self.calibration_pattern() else {
            self.toast("Не удалось построить образец для текущей бумаги", true);
            return;
        };
        let (texture, _) = util::upload_packed(ctx, "calibration-preview", &raster, 1024);
        self.calibration_tex = Some(texture);

        if self.temperature.map(|t| t > 60.0).unwrap_or(false) {
            self.toast("Головка горячая (>60 °C), подождите", true);
            return;
        }
        if let Some(err) = &self.device_error {
            self.toast(format!("Принтер сообщает ошибку: {err}"), true);
            return;
        }
        if !matches!(self.printer_state, cprint_printer::PrinterState::Ready) {
            self.toast("Подключите принтер, затем напечатайте образец", false);
            return;
        }
        if self.send_raster(raster, true) {
            // The sample only unlocks Apply after a successful job; a
            // cancelled or failed card proves nothing.
            self.pending_calibration_stage = Some(self.calibration.stage_index());
        }
    }

    fn persist_calibration_profile(
        &mut self,
        mut profile: DeviceProfile,
        message: String,
        geometry_changed: bool,
    ) {
        profile.builtin = false;
        let id = profile.id.clone();
        let mut config = self.config.clone();
        config
            .user_profiles
            .retain(|item| !item.id.eq_ignore_ascii_case(&id));
        config.user_profiles.push(profile.clone());
        config.config.active_profile_id = Some(id);
        // Save first: a failed write must not leave the running app and the
        // profile file disagreeing about the printer geometry.
        match config.save() {
            Ok(()) => {
                self.config = config;
                self.profile = profile;
                if geometry_changed {
                    self.render_dirty = true;
                    self.last_change = Instant::now();
                }
                self.toast(message, false);
            }
            Err(err) => self.toast(format!("Не удалось сохранить профиль: {err}"), true),
        }
    }

    pub fn apply_paper_calibration(&mut self) {
        let Some(calibration) = self.computed_paper_calibration() else {
            self.toast("Проверьте замеры: поля не помещаются в ширину ленты", true);
            return;
        };
        let mismatch = self.margins_mismatch_mm();
        let mut profile = self.profile.clone();
        if !profile.calibration.set_paper(&self.paper.id, calibration) {
            self.toast("Не удалось сохранить калибровку полей", true);
            return;
        }
        let message = if mismatch > 2.0 {
            format!(
                "Поля сохранены, но замеры расходятся с лентой на {mismatch:.1} мм — проверьте линейку"
            )
        } else {
            format!(
                "Поля сохранены: ширина {:.1} мм, смещение {:.1} мм",
                calibration.width_mm, calibration.offset_mm
            )
        };
        self.persist_calibration_profile(profile, message, true);
        // The old frame measurements no longer describe the new strip; a
        // second apply without a fresh print would drift the offset. Re-anchor
        // the inputs and require fresh margin/stagger samples.
        self.reanchor_after_geometry_change();
    }

    /// Called whenever the effective paper strip changes: the measurements and
    /// the stagger card belong to the old geometry. The feed ruler is
    /// vertical-only, so its completed sample stays valid.
    fn reanchor_after_geometry_change(&mut self) {
        let stage = self.calibration.stage;
        let stagger = self.calibration.stagger;
        let feed_printed = self.calibration.printed[1];
        let safety_mm = self.calibration.safety_mm;
        let paper_width_mm = self.calibration.paper_width_mm;
        let measured_feed_mm = self.calibration.measured_feed_mm;
        self.calibration = CalibrationWizard::from_app(self);
        self.calibration.stage = stage;
        self.calibration.stagger = stagger;
        self.calibration.printed[1] = feed_printed;
        self.calibration.safety_mm = safety_mm;
        self.calibration.paper_width_mm = paper_width_mm;
        self.calibration.measured_feed_mm = measured_feed_mm;
        // `from_app` restored the stored margins; do not replace them with a
        // symmetric guess — the user may intentionally want an offset strip.
        self.calibration_tex = None;
        self.pending_calibration_stage = None;
    }

    pub fn apply_feed_calibration(&mut self) {
        let Some(scale) =
            feed_scale_from_measurement(FEED_TEST_LENGTH_MM, self.calibration.measured_feed_mm)
        else {
            self.toast("Длина вне допустимого диапазона (80–125 % от 100 мм)", true);
            return;
        };
        let mut profile = self.profile.clone();
        profile.calibration.feed_scale = scale;
        let percent = (scale - 1.0) * 100.0;
        let message = format!("Поправка подачи сохранена: {percent:+.2} %");
        self.persist_calibration_profile(profile, message, false);
    }

    pub fn apply_stagger(&mut self) {
        if matches!(self.calibration.stagger, StaggerPhase::Unknown) {
            self.toast("Выберите, какие столбцы выше (или что смещения нет)", false);
            return;
        }
        let mut profile = self.profile.clone();
        profile.calibration.stagger = self.calibration.stagger;
        let message = format!(
            "Смещение столбцов сохранено: {}",
            self.calibration_stagger_label()
        );
        self.persist_calibration_profile(profile, message, false);
    }

    pub fn reset_paper_calibration(&mut self) {
        let mut profile = self.profile.clone();
        if profile.calibration.remove_paper(&self.paper.id) {
            self.persist_calibration_profile(
                profile,
                "Калибровка полей для этого пресета сброшена".to_string(),
                true,
            );
            self.reanchor_after_geometry_change();
        }
    }

    pub fn reset_feed_calibration(&mut self) {
        let mut profile = self.profile.clone();
        profile.calibration.feed_scale = 1.0;
        self.persist_calibration_profile(profile, "Поправка подачи сброшена".to_string(), false);
    }

    pub fn reset_stagger(&mut self) {
        let mut profile = self.profile.clone();
        profile.calibration.stagger = StaggerPhase::Unknown;
        self.persist_calibration_profile(profile, "Смещение столбцов сброшено".to_string(), false);
    }

    pub fn calibration_stagger_label(&self) -> String {
        match self.calibration.stagger {
            StaggerPhase::Unknown => "не определено".to_string(),
            StaggerPhase::None => "смещения нет".to_string(),
            StaggerPhase::OddHigher => "нечётные столбцы (1,3,5…) выше".to_string(),
            StaggerPhase::EvenHigher => "чётные столбцы (2,4,6…) выше".to_string(),
        }
    }
}
