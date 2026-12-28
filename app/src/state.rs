//! Application state, profile/paper selection and persistence glue.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cprint_config::{
    default_device_profile, default_paper_profile, match_device, paper_geometry, soc_percent,
    BatteryLevel, ConfigStore, DeviceIdentity, DeviceProfile, MatchSource, PaperGeometry,
    PaperProfile, ProfileMatch,
};
use cprint_doc::{CoalesceKey, Document, EditorHistory, ObjectId, ObjectKind, PackedRaster};
use cprint_printer::{
    DiscoveredDevice, PrinterEvent, PrinterService, PrinterState, RfcommTransport, StatusInfo,
};
use cprint_render::{FontBook, RenderOutput, RenderParams, StaggerPreview};
use egui::TextureHandle;

use crate::clipboard::{ClipboardAccess, OsClipboard};
use crate::fonts::FontPreview;
use crate::render_worker::RenderWorker;
use crate::updater;

pub const ZOOM_MIN: f32 = 0.05;
pub const ZOOM_MAX: f32 = 16.0;
pub const RENDER_DEBOUNCE: Duration = Duration::from_millis(100);
/// Upper bound between two renders while the user keeps editing (drag/slider).
pub const RENDER_LIVE_INTERVAL: Duration = Duration::from_millis(80);
pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Original,
    Print,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Original => "Оригинал",
            ViewMode::Print => "Печать",
        }
    }
}

/// Paper presence as reported by the printer.
///
/// `PossiblyOut` covers a profile whose firmware does not answer the
/// error-status query reliably. `CoverOrNoPaper` is the measured E19A state:
/// its paper photo-interrupter reports one code (`0x02`) for both an open
/// cover and a missing tape, so the UI must not pretend to know which.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PaperState {
    #[default]
    Unknown,
    Ok,
    PossiblyOut,
    CoverOrNoPaper,
}

impl PaperState {
    pub fn label(self) -> &'static str {
        match self {
            PaperState::Unknown => "Бумага: ?",
            PaperState::Ok => "Бумага: OK",
            PaperState::PossiblyOut => "Бумага: возможно нет",
            PaperState::CoverOrNoPaper => "Крышка/бумага: НЕТ",
        }
    }
}

/// Classify the answer to the error-status query.
///
/// An explicit zero code means "no fault". On the E19A codes `0x01`/`0x02`
/// come from the paper photo-interrupter (no tape / cover open). Silence and
/// unparsable frames leave the state unknown; an ambiguous profile keeps
/// treating silence as a possible paper-out.
pub fn classify_paper_reply(code: Option<u8>, replied: bool, ambiguous: bool) -> PaperState {
    if !replied {
        return if ambiguous {
            PaperState::PossiblyOut
        } else {
            PaperState::Unknown
        };
    }
    match code {
        Some(0) => PaperState::Ok,
        // Bit 0 = no tape, bit 1 = cover open (measured `0x02` on the E19A).
        // Only the documented low bits are trusted; other codes stay unknown.
        Some(0x01..=0x03) => PaperState::CoverOrNoPaper,
        _ => PaperState::Unknown,
    }
}

/// Human-readable fault text for a nonzero error code.
fn fault_text(code: u8) -> String {
    if matches!(code, 0x01..=0x03) {
        "Крышка открыта или нет бумаги".to_string()
    } else {
        format!("неизвестный код ошибки 0x{code:02X}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Units {
    Mm,
    Dots,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrawTool {
    Select,
    Pencil,
    /// One source pixel = one printer dot, no brush width.
    PixelPencil,
    Eraser,
    /// Drag the canvas with the left mouse button instead of selecting/moving.
    Hand,
    /// Left click zooms in around the cursor; Alt+click zooms out.
    Zoom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RightTab {
    Object,
    Paper,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    General,
    Connection,
    Printer,
    Paper,
    Printing,
    Editor,
    Updates,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialog {
    None,
    Print,
    Settings,
    Calibration,
    ConfirmDiscard,
    ConfirmQuit,
    About,
    Update,
}

/// Progress of the GitHub auto-update flow. The available release itself
/// lives in `App::update_info` and stays known across download/install
/// attempts so failures can be retried without another API request.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateStage {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Failed(String),
}

pub enum UpdateActionEvent {
    Downloaded(Result<updater::DownloadedPackage, updater::DownloadError>),
    Installed(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PendingAction {
    New,
    Open,
    Quit,
}

/// Backoff state for automatic reconnection to the remembered printer.
pub struct AutoConnect {
    started: Instant,
    next_at: Instant,
    delay: f32,
    attempts: u32,
    gave_up: bool,
    /// A connect attempt is in flight; the next `Disconnected`/`Error`
    /// transition settles it (see `note_failed_attempt`).
    awaiting_outcome: bool,
}

impl AutoConnect {
    pub fn start(delay: f32) -> Self {
        let now = Instant::now();
        Self {
            started: now,
            next_at: now,
            delay,
            attempts: 0,
            gave_up: false,
            awaiting_outcome: false,
        }
    }
}

fn next_retry_delay(prev: f32, min: f32, max: f32) -> f32 {
    let lo = min.max(0.0);
    let hi = max.max(lo);
    (prev * 2.0).clamp(lo, hi)
}

pub struct Toast {
    pub text: String,
    pub created: Instant,
    pub error: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct PersistedState {
    #[serde(default)]
    pub last_mac: Option<String>,
    #[serde(default)]
    pub recent_files: Vec<String>,
    #[serde(default)]
    pub window_size: Option<[f32; 2]>,
    #[serde(default)]
    pub last_dir: Option<String>,
    /// Unix timestamp (seconds) of the last GitHub update check (automatic or
    /// manual), used to enforce the weekly schedule.
    #[serde(default)]
    pub last_update_check: Option<u64>,
    /// Release tag the user asked to skip, e.g. `v0.5.0+12`.
    #[serde(default)]
    pub skipped_update: Option<String>,
}

pub struct App {
    pub doc: Document,
    pub history: EditorHistory,
    pub selection: Vec<ObjectId>,

    pub mode: ViewMode,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub visible_dots: egui::Rect,
    /// Canvas view rect (inside the rulers) from the last frame; lets tests
    /// map dots to screen points without hard-coding panel widths.
    pub canvas_view: egui::Rect,
    pub fit_pending: bool,
    /// Height (dots) for which the viewport was last clamped; ephemeral UI state.
    pub viewport_height_dots: u32,
    pub units: Units,

    pub config: ConfigStore,
    pub profile: DeviceProfile,
    pub profile_auto: Option<MatchSource>,
    pub paper: PaperProfile,

    pub renderer: RenderWorker,
    pub render_generation: u64,
    pub doc_epoch: u64,
    pub rendered: Option<RenderOutput>,
    pub rendered_generation: u64,
    pub rendered_packed: Option<PackedRaster>,
    /// Geometry (head, offset, width) of the render that produced `rendered`.
    pub rendered_geometry: Option<(u32, u32, u32)>,
    /// Paper height in dots for the installed texture pair; 0 = none yet.
    pub rendered_height_dots: u32,
    pub render_dirty: bool,
    pub render_busy: bool,
    pub last_change: Instant,
    /// Last time a render was actually dispatched (live-input cadence).
    pub last_dispatch: Instant,
    /// `last_change` observed on the previous frame; detects ongoing edits.
    pub last_seen_change: Instant,
    /// Newest state to render as soon as the worker finishes the current job.
    pub queued_render: Option<(Document, RenderParams)>,
    pub last_render_sig: Option<(u32, u32, u32, u32, u32)>,
    pub original_tex: Option<TextureHandle>,
    pub print_tex: Option<TextureHandle>,
    pub original_tex_step: u32,
    pub print_tex_step: u32,
    /// Last requested stagger mode; a change regenerates both preview
    /// textures from the cached render without touching print bytes.
    pub applied_stagger_preview: StaggerPreview,
    /// Bumped when the stagger mode changes so egui swaps texture ids.
    pub preview_texture_revision: u32,
    pub render_error: Option<String>,

    pub printer: Option<PrinterService>,
    pub transport_timeouts: Arc<Mutex<(u64, u64)>>,
    pub printer_state: PrinterState,
    pub status: Option<StatusInfo>,
    pub status_at: Option<Instant>,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub temperature: Option<f32>,
    pub device_error: Option<String>,
    pub paper_state: PaperState,
    pub last_activity: Instant,
    pub last_mac: Option<String>,
    pub discovered: Vec<DiscoveredDevice>,
    pub scanning: bool,
    pub discovery_rx: Option<crossbeam_channel::Receiver<Vec<DiscoveredDevice>>>,
    pub connect_pending: Option<String>,
    pub last_status_query: Option<Instant>,
    pub pending_print: bool,
    pub auto_connect: Option<AutoConnect>,
    pub prevent_sleep_at: Option<Instant>,
    pub wake_disconnect_at: Option<Instant>,

    pub dialog: Dialog,
    pub settings_tab: SettingsTab,
    pub toasts: Vec<Toast>,
    pub pending_action: Option<PendingAction>,
    pub pending_path: Option<PathBuf>,
    pub font_search: String,
    pub snap_to_dots: bool,
    pub saved_fingerprint: Option<u64>,

    pub file_path: Option<PathBuf>,
    pub dirty: bool,
    pub last_autosave: Instant,
    pub autosave_path: PathBuf,
    pub startup_recovery: Option<PathBuf>,
    pub persisted: PersistedState,
    pub state_path: PathBuf,

    pub fonts: FontPreview,
    pub font_families: Vec<String>,
    pub print_font_families: Vec<String>,
    pub text_book: FontBook,

    pub clipboard: Vec<cprint_doc::SceneObject>,
    /// True when copying objects replaced the OS clipboard with an empty text
    /// marker. If the OS clipboard later changes or is cleared, the internal
    /// object clipboard is stale and must not be pasted.
    pub clipboard_owned: bool,
    /// OS clipboard backend. Tests replace it with a fake so no real clipboard
    /// is read or overwritten.
    pub clipboard_access: Box<dyn ClipboardAccess>,
    /// Cached capacity probe for the selected code (signature, usage).
    pub code_usage: Option<(u64, crate::util::CodeUsage)>,
    pub canvas_drag: Option<crate::canvas::CanvasDrag>,
    pub marquee: Option<(egui::Pos2, egui::Pos2)>,
    pub renaming: Option<ObjectId>,
    pub rename_buf: String,
    pub focus_text_request: bool,

    pub show_left: bool,
    pub show_right: bool,
    pub right_tab: RightTab,
    pub tool: DrawTool,
    pub brush_dots: f32,
    pub show_grid: bool,
    pub snap_enabled: bool,
    pub show_help: bool,
    pub min_text_warn_until: Option<Instant>,

    pub print_progress: Option<(u32, u32)>,
    pub print_cancellable: bool,
    pub last_job_summary: Option<String>,
    /// Logical page rows; the physical length is derived from this, because
    /// corrected rows are printed at the mechanism's real row pitch.
    pub print_design_rows: u32,
    pub print_is_calibration: bool,
    /// Stage whose calibration sample is in flight; marked as printed only
    /// after the job completes successfully.
    pub pending_calibration_stage: Option<usize>,
    pub calibration: crate::calibration::CalibrationWizard,
    pub calibration_tex: Option<TextureHandle>,

    pub exit_after_save: bool,
    pub window_size_applied: bool,
    pub tick_logged: bool,
    pub frame_done_logged: bool,
    pub pending_tab_toggle: bool,
    pub last_title: String,

    pub update_info: Option<updater::UpdateInfo>,
    pub update_stage: UpdateStage,
    pub update_check_error: Option<String>,
    pub update_check_rx:
        Option<crossbeam_channel::Receiver<Result<Option<updater::UpdateInfo>, String>>>,
    pub update_check_manual: bool,
    pub update_action_rx: Option<crossbeam_channel::Receiver<UpdateActionEvent>>,
    pub update_cancel: Option<Arc<AtomicBool>>,
    pub update_cancel_requested: bool,
    pub update_downloaded: Option<updater::DownloadedPackage>,
    pub update_popup_pending: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_ctx(&cc.egui_ctx)
    }

    /// UI-facing constructor, also used by headless smoke tests.
    pub fn new_with_ctx(ctx: &egui::Context) -> Self {
        configure_style(ctx);
        let config = ConfigStore::load();
        let profiles = config.all_profiles();
        let papers = config.all_papers();
        let profile = profiles
            .iter()
            .find(|p| Some(&p.id) == config.config.active_profile_id.as_ref())
            .or_else(|| profiles.iter().find(|p| p.id == "yhk-e19a"))
            .cloned()
            .unwrap_or_else(default_device_profile);
        let paper = papers
            .iter()
            .find(|p| Some(&p.id) == config.config.active_paper_profile_id.as_ref())
            .cloned()
            .unwrap_or_else(default_paper_profile);

        let state_path = state_file_path();
        let persisted: PersistedState = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let autosave_path = state_dir().join("autosave.cprint");
        let startup_recovery = if autosave_path.exists() {
            Some(autosave_path.clone())
        } else {
            None
        };

        let units = if config.config.editor.units == "dots" {
            Units::Dots
        } else {
            Units::Mm
        };
        let snap_enabled = config.config.editor.snapping;
        let light_theme = config.config.editor.theme == "light";

        let mut doc = Document::new();
        doc.paper_profile_id = paper.id.clone();
        doc.set_printer_snapshot(
            Some(profile.id.clone()),
            profile.head.dpi,
            profile.head.width_dots,
        );
        let saved_fingerprint = Some(fingerprint(&doc));
        let history = EditorHistory::new(doc.clone());

        tracing::info!("config loaded, scanning fonts");
        let fonts = FontPreview::new();
        tracing::info!(families = fonts.families().len(), "fonts scanned");
        let font_families = fonts.families().to_vec();

        tracing::info!("starting printer service");
        let transport_timeouts = Arc::new(Mutex::new((10_000u64, 5_000u64)));
        let timeouts_for_factory = Arc::clone(&transport_timeouts);
        let printer = PrinterService::spawn(move |mac, channel| {
            let (connect_ms, write_ms) = *timeouts_for_factory
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            Box::new(RfcommTransport::with_timeouts(
                mac,
                channel,
                Duration::from_millis(connect_ms),
                Duration::from_millis(write_ms),
            ))
        });

        let render_start = Instant::now() - RENDER_DEBOUNCE;
        let mut app = Self {
            doc,
            history,
            selection: Vec::new(),
            mode: ViewMode::Original,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            visible_dots: egui::Rect::NOTHING,
            canvas_view: egui::Rect::NOTHING,
            fit_pending: true,
            viewport_height_dots: 0,
            units,
            config,
            profile,
            profile_auto: None,
            paper,
            renderer: RenderWorker::spawn(),
            render_generation: 0,
            doc_epoch: 0,
            rendered: None,
            rendered_generation: 0,
            rendered_packed: None,
            rendered_geometry: None,
            rendered_height_dots: 0,
            render_dirty: true,
            render_busy: false,
            last_change: render_start,
            last_dispatch: render_start
                .checked_sub(RENDER_LIVE_INTERVAL)
                .unwrap_or(render_start),
            last_seen_change: render_start,
            queued_render: None,
            last_render_sig: None,
            original_tex: None,
            print_tex: None,
            original_tex_step: 1,
            print_tex_step: 1,
            applied_stagger_preview: StaggerPreview::Off,
            preview_texture_revision: 0,
            render_error: None,
            printer: Some(printer),
            transport_timeouts,
            printer_state: PrinterState::Disconnected,
            status: None,
            status_at: None,
            serial: None,
            product: None,
            temperature: None,
            device_error: None,
            paper_state: PaperState::Unknown,
            last_activity: Instant::now(),
            last_mac: persisted.last_mac.clone(),
            discovered: Vec::new(),
            scanning: false,
            discovery_rx: None,
            connect_pending: None,
            last_status_query: None,
            pending_print: false,
            auto_connect: None,
            prevent_sleep_at: None,
            wake_disconnect_at: None,
            dialog: Dialog::None,
            settings_tab: SettingsTab::General,
            toasts: Vec::new(),
            pending_action: None,
            pending_path: None,
            font_search: String::new(),
            snap_to_dots: false,
            saved_fingerprint,
            file_path: None,
            dirty: false,
            last_autosave: Instant::now(),
            autosave_path,
            startup_recovery,
            persisted,
            state_path,
            fonts,
            font_families,
            print_font_families: Vec::new(),
            text_book: FontBook::new(),
            clipboard: Vec::new(),
            clipboard_owned: false,
            clipboard_access: Box::new(OsClipboard::new()),
            code_usage: None,
            canvas_drag: None,
            marquee: None,
            renaming: None,
            rename_buf: String::new(),
            focus_text_request: false,
            show_left: true,
            show_right: true,
            right_tab: RightTab::Paper,
            tool: DrawTool::Select,
            brush_dots: 8.0,
            show_grid: false,
            snap_enabled,
            show_help: false,
            min_text_warn_until: None,
            print_progress: None,
            print_cancellable: false,
            last_job_summary: None,
            print_design_rows: 0,
            print_is_calibration: false,
            pending_calibration_stage: None,
            calibration: crate::calibration::CalibrationWizard::default(),
            calibration_tex: None,
            exit_after_save: false,
            window_size_applied: false,
            tick_logged: false,
            frame_done_logged: false,
            pending_tab_toggle: false,
            last_title: String::new(),
            update_info: None,
            update_stage: UpdateStage::Idle,
            update_check_error: None,
            update_check_rx: None,
            update_check_manual: false,
            update_action_rx: None,
            update_cancel: None,
            update_cancel_requested: false,
            update_downloaded: None,
            update_popup_pending: false,
        };
        if app.config.config.connect.auto_connect && app.preferred_mac().is_some() {
            app.arm_auto_connect("запуск");
        }
        // Font list from the print pipeline (same families, sorted).
        let book = FontBook::new();
        app.print_font_families = book.families();
        if light_theme {
            apply_theme(ctx, false);
        }
        tracing::info!("app constructed");
        app
    }

    /// Re-measures a text object after a content/font/height change and syncs
    /// its canvas bounds (glyph size is driven by `height_dots`, never by
    /// stretching the transform).
    pub fn sync_text_bounds(&mut self, id: ObjectId) {
        let dpi = self.dpi();
        let Some(obj) = self.doc.object(id) else {
            return;
        };
        let ObjectKind::Text(t) = &obj.kind else {
            return;
        };
        let t = t.clone();
        if let Ok(r) = self.text_book.rasterize(&t, dpi) {
            if let Some(obj) = self.doc.object_mut(id) {
                obj.transform.w = r.image.width.max(1) as f32;
                obj.transform.h = r.image.height.max(1) as f32;
            }
        }
    }

    /// Re-measures a code object: one module is a whole number of printer
    /// dots, so each axis is derived from the symbol, never stretched.
    pub fn sync_code_bounds(&mut self, id: ObjectId) {
        let Some(obj) = self.doc.object(id) else {
            return;
        };
        let ObjectKind::Code(code) = &obj.kind else {
            return;
        };
        let bytes = code.resolve().unwrap_or_else(|_| code.bytes.clone());
        let Ok(grid) = crate::util::code_grid(code, &bytes) else {
            return;
        };
        let Some((width, height)) = code.extent_dots(grid.cols, grid.rows) else {
            return;
        };
        if let Some(obj) = self.doc.object_mut(id) {
            obj.transform.w = width as f32;
            obj.transform.h = height as f32;
        }
    }

    // ------------------------------------------------------------------
    // Geometry / active profile
    // ------------------------------------------------------------------
    pub fn dpi(&self) -> f32 {
        let d = self.profile.head.dpi;
        if d.is_finite() && d > 1.0 {
            d
        } else {
            203.0
        }
    }

    pub fn dots_per_mm(&self) -> f32 {
        crate::util::dots_per_mm(self.dpi())
    }

    pub fn head_width_dots(&self) -> u32 {
        self.profile.head.width_dots.max(8) & !7
    }

    /// Effective printable strip: a measured per-device calibration wins over
    /// the generic paper preset.
    pub fn paper_geometry(&self) -> PaperGeometry {
        paper_geometry(
            &self.profile.calibration,
            &self.paper,
            self.head_width_dots(),
            self.dpi(),
        )
    }

    pub fn paper_width_dots(&self) -> u32 {
        self.paper_geometry().width_dots
    }

    pub fn paper_offset_dots(&self) -> u32 {
        self.paper_geometry().offset_dots
    }

    pub fn paper_width_mm(&self) -> f32 {
        crate::util::dots_to_mm(self.paper_width_dots() as f32, self.dpi())
    }

    pub fn canvas_height_mm(&self) -> f32 {
        crate::util::dots_to_mm(self.doc.canvas_height_dots as f32, self.dpi())
    }

    /// Calibration phase translated into a preview-only mode. Unknown and
    /// None never guess a phase, and the editor toggle can disable it.
    pub fn stagger_preview_mode(&self) -> StaggerPreview {
        if !self.config.config.editor.show_stagger_preview {
            return StaggerPreview::Off;
        }
        match self.profile.calibration.stagger {
            cprint_config::StaggerPhase::OddHigher => StaggerPreview::OddHigher,
            cprint_config::StaggerPhase::EvenHigher => StaggerPreview::EvenHigher,
            _ => StaggerPreview::Off,
        }
    }

    pub fn render_params(&self) -> RenderParams {
        RenderParams {
            head_width_dots: self.head_width_dots(),
            paper_offset_dots: self.paper_offset_dots(),
            paper_width_dots: self.paper_width_dots(),
            height_dots: self.doc.canvas_height_dots,
            dpi: self.dpi(),
            min_text_height_dots: self.config.config.editor.min_text_height_dots,
            clip_check_by_ink: self.config.config.editor.clip_check_ink,
        }
    }

    // ------------------------------------------------------------------
    // Mutations / history
    // ------------------------------------------------------------------
    /// Single owner of interactive canvas-height changes: keeps the paper's
    /// top edge visually fixed while zoom and the rest of the viewport stay
    /// unchanged. Refit paths (`fit_pending`) keep their own reset behaviour.
    pub fn set_canvas_height(&mut self, dots: u32) -> u32 {
        let old_h = self.doc.canvas_height_dots;
        let new_h = self.doc.set_canvas_height(dots);
        self.reconcile_viewport_height(old_h);
        new_h
    }

    /// Re-anchor the paper top after any height change that bypassed
    /// `set_canvas_height` (undo/redo, loading a project).
    pub fn reconcile_viewport_height(&mut self, old_h: u32) {
        let new_h = self.doc.canvas_height_dots;
        if new_h != old_h && !self.fit_pending {
            self.pan.y = crate::canvas::pan_y_keep_top(old_h, new_h, self.pan.y, self.zoom);
        }
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.render_dirty = true;
        self.last_change = Instant::now();
    }

    pub fn record_edit(&mut self, key: Option<CoalesceKey>) {
        self.history.record(&self.doc, key);
        self.dirty = true;
        self.render_dirty = true;
        self.last_change = Instant::now();
    }

    /// Guides are an editor overlay: they enter undo/autosave but must not
    /// invalidate the raster, which is byte-identical with or without them.
    pub fn record_guide_edit(&mut self, key: Option<CoalesceKey>) {
        self.history.record(&self.doc, key);
        self.dirty = true;
    }

    pub fn object(&self, id: ObjectId) -> Option<&cprint_doc::SceneObject> {
        self.doc.object(id)
    }

    pub fn primary_selection(&self) -> Option<ObjectId> {
        self.selection.last().copied()
    }

    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.selection.contains(&id)
    }

    pub fn select_only(&mut self, id: ObjectId) {
        self.selection.clear();
        self.selection.push(id);
        self.right_tab = RightTab::Object;
    }

    pub fn toggle_selection(&mut self, id: ObjectId) {
        if let Some(pos) = self.selection.iter().position(|x| *x == id) {
            self.selection.remove(pos);
        } else {
            self.selection.push(id);
            self.right_tab = RightTab::Object;
        }
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            created: Instant::now(),
            error,
        });
        if self.toasts.len() > 6 {
            self.toasts.remove(0);
        }
    }

    // ------------------------------------------------------------------
    // Profile & paper switching
    // ------------------------------------------------------------------
    pub fn switch_profile(&mut self, profile_id: &str) {
        let Some(new_profile) = self
            .config
            .all_profiles()
            .into_iter()
            .find(|p| p.id == profile_id)
        else {
            return;
        };
        let old_dpi = self.dpi();
        let min_text_mm = if old_dpi > 0.0 {
            self.config.config.editor.min_text_height_dots / crate::util::dots_per_mm(old_dpi)
        } else {
            1.5
        };
        self.profile = new_profile;
        self.config.config.active_profile_id = Some(self.profile.id.clone());
        if (self.dpi() - old_dpi).abs() > 0.01 {
            let scale = self.dpi() / old_dpi;
            // The editor limit is defined in millimetres (spec §2.4).
            self.config.config.editor.min_text_height_dots =
                min_text_mm * crate::util::dots_per_mm(self.dpi());
            for obj in &mut self.doc.objects {
                obj.transform.x *= scale;
                obj.transform.y *= scale;
                match &mut obj.kind {
                    cprint_doc::ObjectKind::Text(t) => {
                        t.height_dots *= scale;
                        if let Some(w) = &mut t.block_width_dots {
                            *w *= scale;
                        }
                    }
                    cprint_doc::ObjectKind::Shape(shape) => {
                        obj.transform.w *= scale;
                        obj.transform.h *= scale;
                        shape.stroke_dots *= scale;
                    }
                    cprint_doc::ObjectKind::PixToPix {
                        asset_id,
                        scale: px,
                        ..
                    } => {
                        // Pixel art stays 1 source pixel = 1 printer dot.
                        if let Some(asset) = self.doc.assets.get(asset_id) {
                            obj.transform.w = (asset.width * *px) as f32;
                            obj.transform.h = (asset.height * *px) as f32;
                        }
                    }
                    cprint_doc::ObjectKind::Image {
                        asset_id,
                        pixel_exact: Some(px),
                        ..
                    } => {
                        // "Пиксель в точку" keeps k dots per source pixel.
                        let (asset_id, px) = (*asset_id, *px);
                        if let Some(asset) = self.doc.assets.get(&asset_id) {
                            let (sw, sh) = obj.pixel_source_size(asset.width, asset.height);
                            obj.transform.w = (sw * px) as f32;
                            obj.transform.h = (sh * px) as f32;
                        }
                    }
                    cprint_doc::ObjectKind::Image { .. } => {
                        obj.transform.w *= scale;
                        obj.transform.h *= scale;
                    }
                    cprint_doc::ObjectKind::Code(code) => {
                        // Modules stay an integer number of *printer dots*:
                        // DPI changes position, not the module grid.
                        let bytes = code.resolve().unwrap_or_else(|_| code.bytes.clone());
                        if let Ok(grid) = crate::util::code_grid(code, &bytes) {
                            if let Some((width, height)) = code.extent_dots(grid.cols, grid.rows) {
                                obj.transform.w = width as f32;
                                obj.transform.h = height as f32;
                            }
                        }
                    }
                }
            }
            self.doc.scale_guides(scale);
            self.doc.canvas_height_dots =
                (self.doc.canvas_height_dots as f32 * scale).round().clamp(
                    cprint_doc::MIN_CANVAS_HEIGHT_DOTS as f32,
                    cprint_doc::MAX_CANVAS_HEIGHT_DOTS as f32,
                ) as u32;
            self.toast(
                format!(
                    "DPI профиля изменился ({} -> {}), объекты пересчитаны в мм",
                    old_dpi.round(),
                    self.dpi().round()
                ),
                false,
            );
        }
        // Keep the printable width in millimetres when the head DPI changes.
        {
            let mut p = self.paper.clone();
            let head = self.head_width_dots();
            let dots = (p.print_area_mm * crate::util::dots_per_mm(self.dpi())).round() as u32;
            p.print_area_dots = dots.clamp(8, head);
            p.print_area_mm = crate::util::dots_to_mm(p.print_area_dots as f32, self.dpi());
            self.paper = p;
        }
        // Keep the active paper valid for the new device.
        let papers = self.papers_for_active();
        if !papers.iter().any(|p| p.id == self.paper.id) {
            if let Some(first) = papers.first() {
                self.paper = first.clone();
                self.config.config.active_paper_profile_id = Some(self.paper.id.clone());
            }
        }
        self.doc.set_printer_snapshot(
            Some(self.profile.id.clone()),
            self.dpi(),
            self.head_width_dots(),
        );
        let _ = self.config.save();
        self.fit_pending = true;
        self.record_edit(Some(CoalesceKey::document("profile")));
    }

    pub fn switch_paper(&mut self, paper_id: &str) {
        let Some(new_paper) = self
            .config
            .all_papers()
            .into_iter()
            .find(|p| p.id == paper_id)
        else {
            return;
        };
        self.paper = new_paper;
        self.doc.paper_profile_id = self.paper.id.clone();
        self.config.config.active_paper_profile_id = Some(self.paper.id.clone());
        let _ = self.config.save();
        self.fit_pending = true;
        let outside = self.doc.objects_outside(
            self.paper_width_dots() as f32,
            self.doc.canvas_height_dots as f32,
        );
        if !outside.is_empty() {
            self.toast(
                format!(
                    "{} объект(ов) выходит за новую область бумаги",
                    outside.len()
                ),
                false,
            );
        }
        self.record_edit(Some(CoalesceKey::document("paper")));
    }

    pub fn papers_for_active(&self) -> Vec<PaperProfile> {
        cprint_config::papers_for_device(
            &self.config.all_profiles(),
            &self.config.all_papers(),
            &self.profile.id,
        )
    }

    // ------------------------------------------------------------------
    // Battery / status
    // ------------------------------------------------------------------
    pub fn battery_soc(&self) -> Option<f32> {
        let raw = self.status.as_ref()?.volt_mv?;
        Some(soc_percent(&self.profile.battery, raw))
    }

    pub fn battery_level(&self) -> BatteryLevel {
        match self.status.as_ref().and_then(|s| s.volt_mv) {
            Some(raw) => cprint_config::battery_level(&self.profile.battery, raw),
            None => BatteryLevel::Ok,
        }
    }

    pub fn cell_voltage_v(&self) -> Option<f32> {
        let raw = self.status.as_ref()?.volt_mv?;
        Some(cprint_config::cell_voltage_mv(raw, &self.profile.battery) / 1000.0)
    }

    // ------------------------------------------------------------------
    // Printer actions
    // ------------------------------------------------------------------
    pub fn connect_to(&mut self, mac: &str, name: Option<String>) {
        let identity = DeviceIdentity {
            mac: Some(mac.to_string()),
            name: name.clone(),
            public_id: None,
            sv: None,
        };
        let profiles = self.config.all_profiles();
        if let Some(ProfileMatch { profile_id, .. }) = match_device(&profiles, &identity) {
            if profile_id != self.profile.id && !matches!(self.dialog, Dialog::Calibration) {
                self.switch_profile(&profile_id);
            }
        }
        self.connect_pending = Some(mac.to_string());
        self.last_activity = Instant::now();
        if let Ok(mut slot) = self.transport_timeouts.lock() {
            *slot = (
                self.profile.transport.connect_timeout_ms,
                self.profile.transport.write_timeout_ms,
            );
        }
        self.printer_state = PrinterState::Connecting;
        if let Some(svc) = &self.printer {
            svc.send(cprint_printer::PrinterCommand::Connect {
                mac: mac.to_string(),
                channel: self.profile.transport.rfcomm_channel,
            });
        }
        self.toast(format!("Подключаюсь к {mac}…"), false);
    }

    /// MAC to try for a connection: last successful, discovered, or the MAC
    /// rule of the active profile (so printing can wake a known printer).
    pub fn preferred_mac(&self) -> Option<String> {
        self.last_mac
            .clone()
            .or_else(|| {
                self.discovered
                    .iter()
                    .find(|d| self.device_matches(d))
                    .map(|d| d.mac.clone())
            })
            .or_else(|| {
                self.profile.match_rules.iter().find_map(|rule| match rule {
                    cprint_config::MatchRule::Mac { mac } if !mac.trim().is_empty() => {
                        Some(mac.clone())
                    }
                    _ => None,
                })
            })
    }

    /// Auto-connect / anti-sleep bookkeeping; runs at the top of every tick,
    /// before printer events are processed. The retry cycle is a small state
    /// machine driven by *fresh failures*, not by wall-clock scheduling:
    ///
    /// - Arming (startup with `auto_connect`, opening the print dialog, a due
    ///   anti-sleep wake) fires the first attempt immediately, or restarts
    ///   an exhausted cycle from scratch.
    /// - Every failed attempt (state falls back to `Disconnected`/`Error`)
    ///   schedules the next attempt `delay` seconds later, doubling the delay
    ///   up to `retry_max_secs`. Attempts stop once `retry_total_secs` have
    ///   elapsed since arming — congestion in the radio link no longer
    ///   matters, because the budget is measured in attempt outcomes.
    /// - A successful connection clears the cycle entirely.
    ///
    /// A `None` auto-connect is never (re)armed by the retry branch here;
    /// only startup, the print dialog, or the anti-sleep wake below re-arms
    /// it. A manual disconnect therefore stays disconnected until the next
    /// anti-sleep poll (by design: the wake is the user's opt-in poke).
    pub fn auto_connect_tick(&mut self) {
        let now = Instant::now();
        if matches!(self.printer_state, PrinterState::Ready) {
            self.auto_connect = None;
            if self.wake_disconnect_at.is_some_and(|at| now >= at) {
                self.wake_disconnect_at = None;
                self.disconnect();
                return;
            }
            return;
        }
        if self.scanning {
            return;
        }
        if !matches!(
            self.printer_state,
            PrinterState::Disconnected | PrinterState::Error
        ) {
            return;
        }
        let cfg = self.config.config.connect.clone();

        // Anti-sleep: briefly wake the printer so its sleep timer resets.
        // Never steal the immediate first attempt at startup: the wake is
        // only *due* once the retry cycle is idle (exhausted or absent) AND
        // the poll interval has passed since the last wake. Its own result
        // (success → brief hold → disconnect; failure → backoff) then flows
        // through the same cycle as a normal attempt.
        if cfg.prevent_sleep {
            let cycle_idle = self
                .auto_connect
                .as_ref()
                .is_none_or(|ac| ac.gave_up || ac.awaiting_outcome);
            let poll_due = self
                .prevent_sleep_at
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(cfg.sleep_poll_mins * 60));
            if cycle_idle && poll_due {
                if let Some(mac) = self.preferred_mac() {
                    // Re-arm a fresh cycle so outcomes feed the backoff.
                    self.arm_auto_connect("анти-сон");
                    tracing::info!(
                        mac = %mac,
                        poll_mins = cfg.sleep_poll_mins,
                        "анти-сон: кратковременное пробуждающее подключение"
                    );
                    self.connect_to(&mac, None);
                    // Count the wake as a normal attempt so its outcome
                    // feeds the backoff (failure) or clears the cycle
                    // (success via Ready).
                    if let Some(ac) = self.auto_connect.as_mut() {
                        ac.attempts += 1;
                        ac.awaiting_outcome = true;
                    }
                    self.prevent_sleep_at = Some(now);
                    self.wake_disconnect_at = Some(now + Duration::from_secs(2));
                    return;
                }
            }
        }

        let due = self
            .auto_connect
            .as_ref()
            .is_some_and(|ac| !ac.gave_up && !ac.awaiting_outcome && now >= ac.next_at);
        if !due {
            return;
        }
        let Some(mac) = self.preferred_mac() else {
            return;
        };
        let (attempt, elapsed, delay) = self
            .auto_connect
            .as_ref()
            .map(|ac| (ac.attempts, ac.started.elapsed(), ac.delay))
            .unwrap_or((0, Duration::ZERO, cfg.retry_min_secs));
        tracing::info!(
            mac = %mac,
            attempt,
            elapsed_secs = elapsed.as_secs(),
            delay_secs = delay,
            "автоподключение: попытка"
        );
        self.connect_to(&mac, None);
        if let Some(ac) = self.auto_connect.as_mut() {
            ac.attempts += 1;
            ac.awaiting_outcome = true;
        }
    }

    /// (Re)starts the retry cycle: fresh budget, initial delay, immediate
    /// first attempt. Used at startup, when the print dialog opens, and by
    /// the anti-sleep wake.
    pub fn arm_auto_connect(&mut self, reason: &str) {
        let delay = self.config.config.connect.retry_min_secs;
        tracing::info!(reason, delay_secs = delay, "цикл автоподключения запущен");
        self.auto_connect = Some(AutoConnect::start(delay));
    }

    /// Bookkeeping for one finished connect attempt. Called from
    /// `apply_printer_event` when the state settles to `Disconnected` or
    /// `Error` while an attempt is outstanding. Schedules the next attempt
    /// with doubled (clamped) delay, or exhausts the cycle once the total
    /// budget has been spent and reports it once.
    fn note_failed_attempt(&mut self) {
        let cfg = self.config.config.connect.clone();
        let Some(ac) = self.auto_connect.as_mut() else {
            return;
        };
        if !ac.awaiting_outcome || ac.gave_up {
            return;
        }
        let now = Instant::now();
        ac.awaiting_outcome = false;
        let next_delay = next_retry_delay(ac.delay, cfg.retry_min_secs, cfg.retry_max_secs);
        let total = cfg.retry_total_secs;
        let exhausted = ac.started.elapsed() >= Duration::from_secs(total);
        ac.delay = next_delay;
        ac.next_at = now + Duration::from_secs_f32(next_delay.max(0.0));
        if exhausted {
            ac.gave_up = true;
        }
        tracing::info!(
            attempts = ac.attempts,
            next_attempt_in_secs = next_delay,
            budget_secs = total,
            elapsed_secs = ac.started.elapsed().as_secs(),
            give_up = exhausted,
            "автоподключение: попытка не удалась"
        );
        if exhausted {
            self.toast(
                format!("Не удалось подключиться за {total} с — проверьте, что принтер включён"),
                true,
            );
        }
    }

    pub fn connect_last(&mut self) {
        let mac = self.preferred_mac();
        if let Some(mac) = mac {
            let name = self
                .discovered
                .iter()
                .find(|d| d.mac == mac)
                .map(|d| d.name.clone());
            self.connect_to(&mac, name);
        } else {
            self.start_scan();
        }
    }

    pub fn device_matches(&self, device: &DiscoveredDevice) -> bool {
        let identity = DeviceIdentity {
            mac: Some(device.mac.clone()),
            name: Some(device.name.clone()),
            public_id: None,
            sv: None,
        };
        match_device(&self.config.all_profiles(), &identity).is_some()
    }

    pub fn start_scan(&mut self) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let found = cprint_printer::scan_devices(Duration::from_secs(8));
            let _ = tx.send(found);
        });
        self.discovery_rx = Some(rx);
    }

    pub fn disconnect(&mut self) {
        tracing::info!("отключение от принтера (автоподключение отменено)");
        self.auto_connect = None;
        // A manual disconnect also cancels a pending anti-sleep wake hold;
        // the wake itself only fires while no attempt is outstanding and
        // the poll interval has passed, re-arming from scratch (see tick).
        self.wake_disconnect_at = None;
        if let Some(svc) = &self.printer {
            svc.send(cprint_printer::PrinterCommand::Disconnect);
        }
        self.printer_state = PrinterState::Disconnected;
        self.print_progress = None;
    }

    pub fn query_status(&mut self) {
        if let Some(svc) = &self.printer {
            if matches!(self.printer_state, PrinterState::Ready) {
                svc.send(cprint_printer::PrinterCommand::QueryStatus);
                svc.send(cprint_printer::PrinterCommand::QueryTemperature);
                svc.send(cprint_printer::PrinterCommand::QueryError);
                self.last_status_query = Some(Instant::now());
            }
        }
    }

    pub fn request_print(&mut self) -> bool {
        if self.temperature.map(|t| t > 60.0).unwrap_or(false) {
            self.toast("Головка горячая (>60 °C), печать заблокирована", true);
            return false;
        }
        if let Some(err) = &self.device_error {
            self.toast(format!("Принтер сообщает ошибку: {err}"), true);
            return false;
        }
        if self.render_dirty || self.render_busy {
            self.toast("Предпросмотр ещё пересчитывается, подождите", false);
            return false;
        }
        if !matches!(self.printer_state, PrinterState::Ready) {
            // Network-printer UX: a print request first tries to reconnect.
            if let Some(mac) = self.preferred_mac() {
                self.pending_print = true;
                self.connect_to(&mac, None);
                self.toast("Подключаюсь к принтеру для печати…", false);
            } else {
                self.toast("Принтер не подключён и его MAC неизвестен", true);
            }
            return false;
        }
        let Some(raster) = self.rendered_packed.clone() else {
            self.toast("Нет готового растра для печати", true);
            return false;
        };
        if raster.is_empty()
            || self
                .rendered
                .as_ref()
                .map(|r| {
                    r.warnings
                        .iter()
                        .any(|w| matches!(w, cprint_render::RenderWarning::EmptyCanvas))
                })
                .unwrap_or(false)
        {
            self.toast("Холст пуст — печатать нечего", true);
            return false;
        }
        if self.rendered_generation != self.render_generation {
            self.toast("Предпросмотр ещё пересчитывается, подождите", false);
            return false;
        }
        let raster = self.calibrated_raster(&raster);
        self.send_raster(raster, false)
    }

    pub(crate) fn job_options(&self, disconnect_after: bool) -> cprint_printer::JobOptions {
        cprint_printer::JobOptions {
            density: self.config.config.print.density,
            feed_lines: self.config.config.print.feed_lines,
            chunk_bytes: self.profile.transport.chunk_bytes,
            chunk_pause: Duration::from_millis(self.profile.transport.chunk_pause_ms),
            width_dots: self.head_width_dots(),
            disconnect_after,
        }
    }

    /// Applies the measured feed correction. The preview stays in nominal
    /// printer dots; the correction only compensates the mechanism's physical
    /// row pitch when bytes are produced.
    pub(crate) fn calibrated_raster(&self, raster: &PackedRaster) -> PackedRaster {
        let corrected =
            cprint_printer::resample_rows(raster, self.profile.calibration.feed_scale());
        match corrected {
            Some(corrected) if corrected.is_empty() && !raster.is_empty() => {
                // A pathological downscale must not turn a printable page into
                // an empty raster (the validator would refuse it).
                raster.clone()
            }
            Some(corrected) => corrected,
            None => raster.clone(),
        }
    }

    /// Sends an already validated raster. Callers own the semantic checks
    /// (temperature, device error, an empty document); this only enforces a
    /// connected, ready printer and reports progress against the real rows.
    pub(crate) fn send_raster(&mut self, raster: PackedRaster, calibration: bool) -> bool {
        if !matches!(self.printer_state, PrinterState::Ready) {
            self.toast("Принтер не готов к печати", true);
            return false;
        }
        let Some(service) = self.printer.as_ref() else {
            return false;
        };
        let disconnect_after = if calibration {
            false
        } else {
            self.config.config.print.disconnect_after_job
        };
        let opts = self.job_options(disconnect_after);
        let rows = raster.height_rows as u32;
        service.send(cprint_printer::PrinterCommand::QueryStatus);
        service.send(cprint_printer::PrinterCommand::Print { raster, opts });
        self.last_activity = Instant::now();
        self.last_job_summary = None;
        self.print_design_rows = if calibration {
            rows
        } else {
            self.doc.canvas_height_dots
        };
        self.print_is_calibration = calibration;
        if !calibration {
            self.pending_calibration_stage = None;
        }
        self.print_progress = Some((0, rows));
        self.print_cancellable = true;
        true
    }

    /// Object ids currently clipped by the paper area, honouring the editor
    /// setting (real ink pixels vs bounding box).
    pub fn clipped_object_ids(&self) -> Vec<ObjectId> {
        if self.config.config.editor.clip_check_ink
            && self.rendered_generation == self.render_generation
        {
            if let Some(rendered) = &self.rendered {
                return rendered
                    .warnings
                    .iter()
                    .filter_map(|w| match w {
                        cprint_render::RenderWarning::ObjectClipped { id, .. } => Some(*id),
                        _ => None,
                    })
                    .collect();
            }
        }
        self.doc.objects_outside(
            self.paper_width_dots() as f32,
            self.doc.canvas_height_dots as f32,
        )
    }

    /// The print dialog may be opened and the job requested when the printer is
    /// disconnected, as long as we know how to reconnect (network-printer UX).
    pub fn can_request_print(&self) -> bool {
        !self.render_dirty
            && !self.render_busy
            && self.temperature.map(|t| t <= 60.0).unwrap_or(true)
            && self.device_error.is_none()
            && self
                .rendered_packed
                .as_ref()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
            && (matches!(self.printer_state, PrinterState::Ready) || self.preferred_mac().is_some())
    }

    pub fn can_print_now(&self) -> bool {
        matches!(self.printer_state, PrinterState::Ready)
            && !self.render_dirty
            && !self.render_busy
            && self.temperature.map(|t| t <= 60.0).unwrap_or(true)
            && self.device_error.is_none()
            && self
                .rendered_packed
                .as_ref()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
    }

    pub fn cancel_print(&mut self) {
        if let Some(svc) = &self.printer {
            svc.cancel();
        }
        self.print_cancellable = false;
    }

    /// Drains printer events; called once per frame.
    pub fn handle_printer_events(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.printer.as_ref().and_then(|s| s.try_recv()) {
            self.apply_printer_event(event);
            ctx.request_repaint();
        }
        // Handle the background discovery result.
        if let Some(rx) = &self.discovery_rx {
            if let Ok(found) = rx.try_recv() {
                self.discovered = found;
                self.scanning = false;
                self.discovery_rx = None;
                if self.discovered.is_empty() {
                    self.toast("Принтеры не найдены", true);
                } else if let Some(dev) = self.discovered.iter().find(|d| self.device_matches(d)) {
                    let mac = dev.mac.clone();
                    let name = dev.name.clone();
                    self.toast(format!("Найден {} ({})", name, mac), false);
                    self.connect_to(&mac, Some(name));
                } else {
                    self.toast(
                        format!("Найдено устройств: {}", self.discovered.len()),
                        false,
                    );
                }
            }
        }
        // Free the printer after the configured idle period (spec: printer
        // sleeps by itself, but we release the link explicitly).
        if matches!(self.printer_state, PrinterState::Ready) {
            let idle = self.config.config.print.idle_disconnect_secs;
            let keep = self.config.config.connect.keep_connected;
            if !keep && idle > 0 && self.last_activity.elapsed() >= Duration::from_secs(idle) {
                self.disconnect();
                self.toast(
                    format!(
                        "Принтер освобождён после {} мин простоя (настройки → Печать)",
                        idle / 60
                    ),
                    false,
                );
            }
        }
        // Periodic status refresh in idle (not more often than 1/10 s).
        if matches!(self.printer_state, PrinterState::Ready) {
            let due = self
                .last_status_query
                .map(|t| t.elapsed() >= Duration::from_secs(10))
                .unwrap_or(false);
            if due {
                self.query_status();
            }
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn apply_printer_event(&mut self, event: PrinterEvent) {
        match event {
            PrinterEvent::State(state) => {
                self.printer_state = state;
                if state == PrinterState::Ready {
                    self.last_activity = Instant::now();
                    // Never block a fresh connection with stale error/thermal data.
                    self.device_error = None;
                    self.temperature = None;
                    self.paper_state = PaperState::Unknown;
                    if let Some(mac) = self.connect_pending.clone() {
                        self.last_mac = Some(mac.clone());
                        self.persisted.last_mac = Some(mac);
                        self.save_state_file();
                    }
                    self.connect_pending = None;
                    if self.pending_print {
                        self.pending_print = false;
                        self.request_print();
                    }
                    if let Some(svc) = &self.printer {
                        svc.send(cprint_printer::PrinterCommand::QuerySerial);
                        svc.send(cprint_printer::PrinterCommand::QueryProduct);
                        svc.send(cprint_printer::PrinterCommand::QueryTemperature);
                        svc.send(cprint_printer::PrinterCommand::QueryError);
                    }
                    self.query_status();
                }
                if state == PrinterState::Disconnected || state == PrinterState::Error {
                    self.print_progress = None;
                    self.print_cancellable = false;
                    // Settles an outstanding auto-connect attempt: schedules
                    // the next retry or exhausts the cycle. A wake-up hold
                    // that just ended also lands here, but it has already
                    // cleared `awaiting_outcome` via Ready, so it is a no-op.
                    self.note_failed_attempt();
                }
            }
            PrinterEvent::Status(info) => {
                self.status = Some(info);
                self.status_at = Some(Instant::now());
                let sv = self.status.as_ref().and_then(|s| s.sv.clone());
                let pid = self.product.clone();
                if let (Some(sv), Some(pid)) = (sv, pid) {
                    let identity = DeviceIdentity {
                        mac: self.last_mac.clone(),
                        name: None,
                        public_id: Some(pid),
                        sv: Some(sv),
                    };
                    let profiles = self.config.all_profiles();
                    if let Some(ProfileMatch { profile_id, .. }) =
                        match_device(&profiles, &identity)
                    {
                        if profile_id != self.profile.id
                            && !matches!(self.dialog, Dialog::Calibration)
                        {
                            self.switch_profile(&profile_id);
                            self.profile_auto = Some(MatchSource::Mac);
                            self.toast(
                                format!("Профиль выбран автоматически: {}", self.profile.name),
                                false,
                            );
                        }
                    }
                }
            }
            PrinterEvent::Serial(s) => self.serial = Some(s),
            PrinterEvent::Product(p) => {
                self.product = Some(p.clone());
                let identity = DeviceIdentity {
                    mac: self.last_mac.clone(),
                    name: None,
                    public_id: Some(p),
                    sv: self.status.as_ref().and_then(|s| s.sv.clone()),
                };
                let profiles = self.config.all_profiles();
                if let Some(ProfileMatch { profile_id, .. }) = match_device(&profiles, &identity) {
                    if profile_id != self.profile.id && !matches!(self.dialog, Dialog::Calibration)
                    {
                        self.switch_profile(&profile_id);
                    }
                }
            }
            PrinterEvent::Progress {
                sent_rows,
                total_rows,
            } => {
                self.print_progress = Some((sent_rows, total_rows));
            }
            PrinterEvent::JobFinished(outcome) => {
                self.last_activity = Instant::now();
                self.print_progress = None;
                self.print_cancellable = false;
                let calibration_stage = self.pending_calibration_stage.take();
                match outcome {
                    cprint_printer::JobOutcome::Completed => {
                        if self.print_is_calibration {
                            if let Some(index) = calibration_stage {
                                if let Some(flag) = self.calibration.printed.get_mut(index) {
                                    *flag = true;
                                }
                            }
                        }
                        let rows = if self.print_design_rows > 0 {
                            self.print_design_rows
                        } else {
                            self.doc.canvas_height_dots
                        };
                        let summary = if self.print_is_calibration {
                            // Calibration cards print without the feed
                            // correction, so their nominal millimetres would be
                            // misleading.
                            "Образец отпечатан".to_string()
                        } else {
                            format!(
                                "Напечатано: {:.1} см",
                                crate::util::tape_length_mm(rows, self.dpi()) / 10.0
                            )
                        };
                        self.last_job_summary = Some(summary.clone());
                        self.toast(summary, false);
                    }
                    cprint_printer::JobOutcome::Cancelled => {
                        self.toast("Печать отменена", false);
                    }
                    cprint_printer::JobOutcome::Failed(msg) => {
                        self.toast(format!("Печать прервана: {msg}"), true);
                    }
                }
            }
            PrinterEvent::Error { message, detail } => {
                tracing::warn!(?detail, "{message}");
                self.toast(message, true);
            }
            PrinterEvent::Info(msg) => {
                tracing::info!("{msg}");
            }
            PrinterEvent::DeviceError { code, replied } => {
                let ambiguous = self.profile.caps.paper_error_ambiguous;
                let previous = self.paper_state;
                let state = classify_paper_reply(code, replied, ambiguous);
                self.paper_state = state;
                match (replied, code) {
                    (true, Some(0)) => self.device_error = None,
                    (true, Some(c)) => {
                        let text = fault_text(c);
                        // The status poll repeats every 10 s; toast only when
                        // the fault first appears or changes.
                        if previous != state || self.device_error.as_deref() != Some(text.as_str())
                        {
                            self.toast(format!("Ошибка принтера: {text}"), true);
                        }
                        self.device_error = Some(text);
                    }
                    // Silence or a garbled frame proves nothing: keep the last
                    // known fault and only relax the paper indicator.
                    _ => {}
                }
            }
            PrinterEvent::Temperature(t) => {
                self.temperature = Some(t);
                if t > 60.0 {
                    self.toast(
                        format!("Головка горячая ({t:.0} °C), подождите перед печатью"),
                        true,
                    );
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Auto-update (GitHub Releases)
    // ------------------------------------------------------------------
    /// True while a check, download or installation is in flight; the UI
    /// disables "Проверить сейчас" and refuses to start a parallel operation.
    pub fn update_is_busy(&self) -> bool {
        self.update_check_rx.is_some()
            || self.update_action_rx.is_some()
            || matches!(
                self.update_stage,
                UpdateStage::Checking | UpdateStage::Downloading | UpdateStage::Installing
            )
    }

    /// Starts the automatic check from the weekly schedule. Disabled in unit
    /// tests (so they never touch the network) and via
    /// `CATPRINT_NO_UPDATE_CHECK=1` for smoke runs.
    fn maybe_auto_update_check(&mut self) {
        if self.update_is_busy() {
            return;
        }
        if cfg!(test) || std::env::var_os("CATPRINT_NO_UPDATE_CHECK").is_some() {
            return;
        }
        let settings = &self.config.config.update;
        let now = updater::now_unix_secs();
        if !updater::check_due(
            settings.auto_check,
            self.persisted.last_update_check,
            now,
            settings.check_interval_days,
        ) {
            return;
        }
        self.start_update_check(false);
    }

    /// Explicit "Проверить сейчас" from the settings dialog.
    pub fn manual_update_check(&mut self) {
        if self.update_is_busy() {
            return;
        }
        self.start_update_check(true);
    }

    /// Spawns the background GitHub release lookup. The check timestamp is
    /// recorded once the worker has started, so a failed or offline request
    /// still observes the "at most once per interval" rule; the manual button
    /// can retry at any time.
    fn start_update_check(&mut self, manual: bool) {
        if self.update_is_busy() {
            return;
        }
        self.update_check_manual = manual;
        self.update_check_error = None;
        self.update_stage = UpdateStage::Checking;
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.update_check_rx = Some(rx);
        let spawned = std::thread::Builder::new()
            .name("cprint-update-check".into())
            .spawn(move || {
                let result = updater::check_for_update();
                let _ = tx.send(result);
            })
            .is_ok();
        if !spawned {
            self.update_check_rx = None;
            self.update_check_manual = false;
            self.update_stage = if self.update_info.is_some() {
                UpdateStage::Available
            } else {
                UpdateStage::Idle
            };
            if manual {
                self.toast("Не удалось запустить проверку обновлений", true);
            } else {
                tracing::warn!("не удалось запустить поток проверки обновлений");
            }
            return;
        }
        self.persisted.last_update_check = Some(updater::now_unix_secs());
        self.save_state_file();
    }

    /// Drains background update results once per frame.
    pub fn handle_update_events(&mut self) {
        if let Some(rx) = self.update_check_rx.take() {
            match rx.try_recv() {
                Ok(result) => self.apply_update_check_result(result),
                Err(crossbeam_channel::TryRecvError::Empty) => self.update_check_rx = Some(rx),
                Err(crossbeam_channel::TryRecvError::Disconnected) => self
                    .apply_update_check_result(Err(
                        "фоновый поток проверки обновлений завершился аварийно".into(),
                    )),
            }
        }
        if let Some(rx) = self.update_action_rx.take() {
            match rx.try_recv() {
                Ok(event) => self.apply_update_action_event(event),
                Err(crossbeam_channel::TryRecvError::Empty) => self.update_action_rx = Some(rx),
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    let message = "фоновый поток обновления завершился аварийно".to_string();
                    self.update_stage = UpdateStage::Failed(message.clone());
                    self.update_cancel = None;
                    self.update_cancel_requested = false;
                    self.toast(format!("Операция обновления прервана: {message}"), true);
                }
            }
        }
        self.maybe_auto_update_check();
    }

    fn apply_update_check_result(&mut self, result: Result<Option<updater::UpdateInfo>, String>) {
        let manual = self.update_check_manual;
        self.update_check_manual = false;
        match result {
            Ok(Some(info)) => {
                let same = self
                    .update_info
                    .as_ref()
                    .is_some_and(|previous| previous.tag == info.tag);
                if !same {
                    if let Some(package) = self.update_downloaded.take() {
                        let _ = std::fs::remove_file(&package.path);
                    }
                    self.update_cancel = None;
                    self.update_cancel_requested = false;
                }
                let skipped = self.persisted.skipped_update.as_deref() == Some(info.tag.as_str());
                let tag = info.tag.clone();
                self.update_check_error = None;
                self.update_info = Some(info);
                self.update_stage = UpdateStage::Available;
                // A manual check always opens the popup, even for a version
                // the user skipped earlier; automatic checks stay quiet then.
                if manual || !skipped {
                    self.update_popup_pending = true;
                    self.reveal_update_popup_if_idle();
                } else {
                    tracing::info!(%tag, "обновление пропущено пользователем");
                }
            }
            Ok(None) => {
                self.update_check_error = None;
                if let Some(package) = self.update_downloaded.take() {
                    let _ = std::fs::remove_file(&package.path);
                }
                self.update_info = None;
                self.update_stage = UpdateStage::UpToDate;
                if manual {
                    self.toast("У вас последняя версия CatPrint Studio", false);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "не удалось проверить обновления");
                self.update_check_error = Some(err.clone());
                self.update_stage = if self.update_info.is_some() {
                    UpdateStage::Available
                } else {
                    UpdateStage::Idle
                };
                if manual {
                    self.toast(format!("Не удалось проверить обновления: {err}"), true);
                }
            }
        }
    }

    fn apply_update_action_event(&mut self, event: UpdateActionEvent) {
        match event {
            UpdateActionEvent::Downloaded(Ok(package)) => {
                let cancelled = self
                    .update_cancel
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed));
                self.update_cancel = None;
                self.update_cancel_requested = false;
                if cancelled {
                    // The user closed or cancelled while the last chunk was
                    // in flight: remove the package and never start pkexec.
                    let _ = std::fs::remove_file(&package.path);
                    self.update_downloaded = None;
                    self.update_stage = UpdateStage::Available;
                    return;
                }
                self.update_downloaded = Some(package);
                if self.printing_in_progress() {
                    self.update_stage = UpdateStage::Available;
                    self.toast(
                        "Пакет обновления скачан; дождитесь окончания печати и установите его",
                        false,
                    );
                    return;
                }
                self.spawn_update_install();
            }
            UpdateActionEvent::Downloaded(Err(updater::DownloadError::Cancelled)) => {
                self.update_cancel = None;
                self.update_cancel_requested = false;
                self.update_downloaded = None;
                self.update_stage = UpdateStage::Available;
                tracing::info!("загрузка обновления отменена");
            }
            UpdateActionEvent::Downloaded(Err(updater::DownloadError::Failed(err))) => {
                self.update_cancel = None;
                self.update_cancel_requested = false;
                self.update_downloaded = None;
                tracing::warn!(error = %err, "не удалось скачать обновление");
                self.update_stage = UpdateStage::Failed(err.clone());
                self.toast(format!("Не удалось скачать обновление: {err}"), true);
            }
            UpdateActionEvent::Installed(Ok(())) => {
                if let Some(package) = self.update_downloaded.take() {
                    let _ = std::fs::remove_file(&package.path);
                }
                self.update_cancel = None;
                self.update_cancel_requested = false;
                self.restart_after_update();
            }
            UpdateActionEvent::Installed(Err(err)) => {
                tracing::warn!(error = %err, "не удалось установить обновление");
                self.update_stage = UpdateStage::Failed(err);
                self.toast(
                    "Не удалось установить обновление (подробности в окне обновления)",
                    true,
                );
            }
        }
    }

    /// True while a print job is queued or being sent; restarting the app
    /// mid-job would silently cut the tape and leave the printer busy.
    pub fn printing_in_progress(&self) -> bool {
        self.print_progress.is_some()
            || self.pending_print
            || matches!(self.printer_state, cprint_printer::PrinterState::Printing)
    }

    /// Starts the popup's "Установить обновление": download + SHA-256 check,
    /// then installation. If an earlier attempt already downloaded the
    /// package, installation (e.g. after a cancelled polkit prompt) is
    /// retried without downloading it again.
    pub fn start_update_install(&mut self) {
        if self.update_info.is_none() || self.update_is_busy() {
            return;
        }
        if self.printing_in_progress() {
            self.toast("Сначала дождитесь окончания печати или отмените её", true);
            return;
        }
        if self
            .update_downloaded
            .as_ref()
            .is_some_and(|package| package.path.is_file())
        {
            self.spawn_update_install();
            return;
        }
        let Some(info) = self.update_info.clone() else {
            return;
        };
        self.update_downloaded = None;
        self.update_cancel_requested = false;
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = Some(Arc::clone(&cancel));
        self.update_stage = UpdateStage::Downloading;
        let dest = self.config.state_dir().join("updates");
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.update_action_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("cprint-update-download".into())
            .spawn(move || {
                let result = updater::download_update(&info, &dest, cancel);
                let _ = tx.send(UpdateActionEvent::Downloaded(result));
            });
    }

    fn spawn_update_install(&mut self) {
        let Some(package) = self
            .update_downloaded
            .clone()
            .filter(|package| package.path.is_file())
        else {
            self.update_stage =
                UpdateStage::Failed("скачанный пакет не найден — повторите загрузку".into());
            return;
        };
        self.update_cancel = None;
        self.update_cancel_requested = false;
        self.update_stage = UpdateStage::Installing;
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.update_action_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("cprint-update-install".into())
            .spawn(move || {
                let result = updater::install_deb(&package.path, &package.sha256);
                let _ = tx.send(UpdateActionEvent::Installed(result));
            });
    }

    pub fn cancel_update_download(&mut self) {
        if let Some(flag) = &self.update_cancel {
            flag.store(true, Ordering::Relaxed);
            self.update_cancel_requested = true;
        }
    }

    /// Closes the update dialog. While installing, the close request is
    /// ignored so the user cannot lose the process mid-package; while
    /// downloading it cancels the transfer.
    pub fn close_update_dialog(&mut self) {
        match self.update_stage {
            UpdateStage::Downloading => {
                self.cancel_update_download();
                self.dialog = Dialog::None;
                self.update_popup_pending = false;
            }
            UpdateStage::Installing => {}
            _ => {
                self.dialog = Dialog::None;
                self.update_popup_pending = false;
            }
        }
    }

    pub fn defer_update(&mut self) {
        self.dialog = Dialog::None;
        self.update_popup_pending = false;
    }

    pub fn skip_update_version(&mut self) {
        if let Some(info) = &self.update_info {
            self.persisted.skipped_update = Some(info.tag.clone());
            self.save_state_file();
        }
        self.dialog = Dialog::None;
        self.update_popup_pending = false;
    }

    pub fn open_update_dialog(&mut self) {
        if self.update_info.is_some() {
            self.update_popup_pending = false;
            self.dialog = Dialog::Update;
        }
    }

    /// Shows the pending update popup as soon as no other modal dialog is
    /// open, so an automatic check never interrupts an open settings or print
    /// dialog.
    pub fn reveal_update_popup_if_idle(&mut self) {
        if self.update_popup_pending && self.dialog == Dialog::None {
            self.update_popup_pending = false;
            self.dialog = Dialog::Update;
        }
    }

    /// Launches the newly installed binary and asks the current window to
    /// close. Unsaved work is autosaved first so the next launch offers it
    /// through the existing crash-recovery banner; a clean open project is
    /// passed on the command line.
    fn restart_after_update(&mut self) {
        let mut args = Vec::new();
        if self.dirty {
            self.autosave();
        } else if let Some(path) = self.file_path.as_ref().filter(|path| path.is_file()) {
            args.push(path.to_string_lossy().into_owned());
        }
        self.save_state_file();
        match updater::spawn_restarted(&args) {
            Ok(()) => {
                tracing::info!("обновление установлено, перезапуск приложения");
                self.update_info = None;
                self.update_stage = UpdateStage::Idle;
                self.update_popup_pending = false;
                self.dialog = Dialog::None;
                self.pending_action = None;
                self.exit_after_save = true;
            }
            Err(err) => {
                tracing::error!(error = %err, "не удалось перезапустить приложение");
                self.update_stage = UpdateStage::Failed(format!(
                    "Обновление установлено, но перезапуск не удался: {err}. Перезапустите приложение вручную."
                ));
                self.toast(
                    "Обновление установлено — перезапустите приложение вручную",
                    true,
                );
            }
        }
    }

    // ------------------------------------------------------------------
    // Persistence
    // ------------------------------------------------------------------
    pub fn autosave(&mut self) {
        if self.dirty {
            if let Err(err) = cprint_doc::save_project_atomic(&self.doc, &self.autosave_path) {
                tracing::warn!("autosave failed: {err}");
            } else {
                self.last_autosave = Instant::now();
                tracing::debug!("autosaved to {}", self.autosave_path.display());
            }
        }
    }

    pub fn save_state_file(&self) {
        if let Some(dir) = self.state_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.persisted) {
            let tmp = self.state_path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &self.state_path);
            }
        }
    }

    /// Adopts only the paper profile (canvas width) of a loaded document.
    pub fn adopt_paper_from_doc(&mut self) {
        let paper_id = self.doc.paper_profile_id.clone();
        if let Some(p) = self
            .config
            .all_papers()
            .into_iter()
            .find(|p| p.id == paper_id)
        {
            self.paper = p;
            self.config.config.active_paper_profile_id = Some(paper_id);
        }
    }

    /// Restores the profile/paper context stored in the document snapshot
    /// (used after undo/redo; never rescales geometry).
    pub fn adopt_doc_context(&mut self) {
        let paper_id = self.doc.paper_profile_id.clone();
        if let Some(p) = self
            .config
            .all_papers()
            .into_iter()
            .find(|p| p.id == paper_id)
        {
            self.paper = p;
            self.config.config.active_paper_profile_id = Some(paper_id);
        }
        if let Some(pid) = self.doc.printer_profile_id.clone() {
            if let Some(np) = self.config.all_profiles().into_iter().find(|p| p.id == pid) {
                self.profile = np;
                self.config.config.active_profile_id = Some(pid);
            }
        }
    }

    pub fn set_project(&mut self, doc: Document, path: Option<PathBuf>) {
        self.doc_epoch = self.doc_epoch.wrapping_add(1);
        self.clipboard.clear();
        self.clipboard_owned = false;
        self.code_usage = None;
        self.canvas_drag = None;
        // Drop the previous document's preview and invalidate any in-flight
        // render: its response must not be installed over the new document.
        self.render_generation = self.render_generation.wrapping_add(1);
        self.rendered_generation = self.render_generation;
        self.rendered = None;
        self.rendered_packed = None;
        self.rendered_geometry = None;
        self.rendered_height_dots = 0;
        self.queued_render = None;
        self.original_tex = None;
        self.print_tex = None;
        self.render_error = None;
        self.last_render_sig = None;
        self.doc = doc;
        self.adopt_paper_from_doc();
        self.history = EditorHistory::new(self.doc.clone());
        self.selection.clear();
        self.file_path = path.clone();
        self.dirty = false;
        self.saved_fingerprint = Some(fingerprint(&self.doc));
        self.render_dirty = true;
        self.fit_pending = true;
        if let Some(p) = path {
            let s = p.to_string_lossy().to_string();
            self.persisted.recent_files.retain(|r| r != &s);
            self.persisted.recent_files.insert(0, s);
            self.persisted.recent_files.truncate(8);
            self.save_state_file();
        }
    }
}

pub fn state_dir() -> PathBuf {
    dirs::state_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("catprint-studio")
}

pub fn state_file_path() -> PathBuf {
    state_dir().join("state.json")
}

pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = if dark {
        egui::Color32::from_rgb(24, 25, 28)
    } else {
        egui::Color32::from_rgb(238, 238, 240)
    };
    visuals.window_fill = if dark {
        egui::Color32::from_rgb(30, 31, 35)
    } else {
        egui::Color32::from_rgb(248, 248, 250)
    };
    visuals.extreme_bg_color = if dark {
        egui::Color32::from_rgb(16, 17, 19)
    } else {
        egui::Color32::from_rgb(255, 255, 255)
    };
    ctx.set_visuals(visuals);
}

fn configure_style(ctx: &egui::Context) {
    crate::icons::install(ctx);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(24, 25, 28);
    visuals.window_fill = egui::Color32::from_rgb(30, 31, 35);
    visuals.extreme_bg_color = egui::Color32::from_rgb(16, 17, 19);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
    ctx.options_mut(|o| {
        o.tessellation_options.feathering = true;
    });
    let _ = Arc::new(());
}

/// Cheap fingerprint of the document metadata (asset bytes are skipped by serde).
pub fn fingerprint(doc: &Document) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match serde_json::to_vec(doc) {
        Ok(bytes) => bytes.hash(&mut hasher),
        Err(_) => 0u64.hash(&mut hasher),
    }
    hasher.finish()
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    // `next_retry_delay` is exercised below through the cycle state machine.

    /// Builds a minimal App with a fake clipboard and the given connect
    /// config, with printer events driven by hand (no service thread).
    fn app_with_connect(ctx: &egui::Context, connect: cprint_config::ConnectConfig) -> App {
        crate::app::tests::use_temp_xdg();
        let mut app = App::new_with_ctx(ctx);
        app.config.config.connect = connect;
        app.persisted.last_mac = Some("AA:BB:CC:DD:EE:FF".into());
        app.last_mac = Some("AA:BB:CC:DD:EE:FF".into());
        app.auto_connect = None;
        app.prevent_sleep_at = None;
        app.wake_disconnect_at = None;
        app
    }

    fn connect_cfg() -> cprint_config::ConnectConfig {
        cprint_config::ConnectConfig {
            auto_connect: true,
            retry_min_secs: 0.0,
            retry_max_secs: 5.0,
            retry_total_secs: 60,
            keep_connected: false,
            prevent_sleep: false,
            sleep_poll_mins: 3,
        }
    }

    /// Simulates one failed attempt settling: service reports Error.
    fn settle_failure(app: &mut App) {
        app.apply_printer_event(PrinterEvent::State(cprint_printer::PrinterState::Error));
    }

    #[test]
    fn failed_attempts_back_off_and_error_state_is_retried() {
        let ctx = egui::Context::default();
        let mut app = app_with_connect(&ctx, connect_cfg());
        app.arm_auto_connect("test");
        // Attempt 1 fires immediately (next_at = arm time).
        app.auto_connect_tick();
        let ac = app.auto_connect.as_ref().unwrap();
        assert_eq!(ac.attempts, 1);
        assert!(ac.awaiting_outcome);
        assert_eq!(app.printer_state, cprint_printer::PrinterState::Connecting);
        // Failure arrives as Error (what a dead printer produces) and must
        // schedule the next attempt instead of wedging the cycle forever.
        settle_failure(&mut app);
        let ac = app.auto_connect.as_ref().unwrap();
        assert!(!ac.awaiting_outcome);
        assert!(!ac.gave_up);
        // Delay 0 -> stays 0 with default config: next attempt is due now.
        app.auto_connect_tick();
        assert_eq!(app.auto_connect.as_ref().unwrap().attempts, 2);
    }

    #[test]
    fn delays_double_from_retry_min_until_total_budget_spent() {
        let ctx = egui::Context::default();
        let mut cfg = connect_cfg();
        cfg.retry_min_secs = 1.0;
        cfg.retry_max_secs = 10.0;
        cfg.retry_total_secs = 3;
        let mut app = app_with_connect(&ctx, cfg);
        app.arm_auto_connect("test");
        app.auto_connect_tick(); // attempt 1 at t=0
        settle_failure(&mut app); // elapsed ~0 < 3s budget: continue, delay 1->2
        let ac = app.auto_connect.as_ref().unwrap();
        assert_eq!(ac.delay, 2.0);
        // Not due yet: tick must not fire early.
        app.auto_connect_tick();
        assert_eq!(app.auto_connect.as_ref().unwrap().attempts, 1);
        // Fast-forward past the scheduled retry.
        if let Some(ac) = app.auto_connect.as_mut() {
            ac.next_at = Instant::now() - Duration::from_secs(1);
            // Backdate the start so the next failure crosses the budget.
            ac.started = Instant::now() - Duration::from_secs(10);
        }
        app.auto_connect_tick(); // attempt 2
        settle_failure(&mut app); // budget spent -> exhausted
        let ac = app.auto_connect.as_ref().unwrap();
        assert!(ac.gave_up, "cycle must exhaust after the total budget");
        app.auto_connect_tick();
        assert_eq!(
            app.auto_connect.as_ref().unwrap().attempts,
            2,
            "no further attempts after giving up"
        );
    }

    #[test]
    fn print_dialog_rearm_restarts_an_exhausted_cycle() {
        let ctx = egui::Context::default();
        let mut app = app_with_connect(&ctx, connect_cfg());
        app.arm_auto_connect("test");
        app.auto_connect_tick();
        if let Some(ac) = app.auto_connect.as_mut() {
            ac.started = Instant::now() - Duration::from_secs(3600);
        }
        settle_failure(&mut app);
        assert!(app.auto_connect.as_ref().unwrap().gave_up);
        // Opening the print dialog re-arms from scratch (app.rs path).
        app.open_print_dialog();
        let ac = app.auto_connect.as_ref().unwrap();
        assert!(!ac.gave_up);
        assert_eq!(ac.attempts, 0);
        app.auto_connect_tick();
        assert_eq!(app.auto_connect.as_ref().unwrap().attempts, 1);
    }

    #[test]
    fn anti_sleep_wake_rearms_exhausted_cycle_but_not_mid_backoff() {
        let ctx = egui::Context::default();
        let mut cfg = connect_cfg();
        cfg.prevent_sleep = true;
        cfg.sleep_poll_mins = 3;
        // Non-zero retry delay so "mid-backoff" is observable: with
        // retry_min_secs = 0 the next attempt is due immediately and a
        // post-failure tick legitimately fires attempt 2.
        cfg.retry_min_secs = 30.0;
        cfg.retry_total_secs = 3600;
        let mut app = app_with_connect(&ctx, cfg);
        // Cycle mid-backoff (not gave up, not awaiting): wake must wait.
        app.arm_auto_connect("test");
        app.auto_connect_tick();
        settle_failure(&mut app);
        app.prevent_sleep_at = Some(Instant::now() - Duration::from_secs(3600));
        let before = app.auto_connect.as_ref().unwrap().attempts;
        app.auto_connect_tick();
        assert_eq!(
            app.auto_connect.as_ref().unwrap().attempts,
            before,
            "anti-sleep must not steal a running backoff cycle"
        );
        // Exhaust the cycle: wake becomes eligible and re-arms + connects.
        if let Some(ac) = app.auto_connect.as_mut() {
            ac.gave_up = true;
        }
        app.auto_connect_tick();
        let ac = app.auto_connect.as_ref().unwrap();
        assert_eq!(ac.attempts, 1, "wake attempt counted in the fresh cycle");
        assert!(ac.awaiting_outcome);
        assert!(app.wake_disconnect_at.is_some());
    }

    #[test]
    fn successful_connection_clears_the_cycle() {
        let ctx = egui::Context::default();
        let mut app = app_with_connect(&ctx, connect_cfg());
        app.arm_auto_connect("test");
        app.auto_connect_tick();
        app.apply_printer_event(PrinterEvent::State(cprint_printer::PrinterState::Ready));
        app.auto_connect_tick();
        assert!(app.auto_connect.is_none(), "Ready clears the retry cycle");
    }

    #[test]
    fn delay_doubles_and_clamps_to_range() {
        assert_eq!(next_retry_delay(0.0, 1.0, 10.0), 1.0);
        assert_eq!(next_retry_delay(1.0, 1.0, 10.0), 2.0);
        assert_eq!(next_retry_delay(3.0, 1.0, 10.0), 6.0);
        assert_eq!(next_retry_delay(6.0, 1.0, 10.0), 10.0);
        assert_eq!(next_retry_delay(10.0, 1.0, 10.0), 10.0);
        // Degenerate ranges stay sane: zero stays zero, inverted bounds clamp.
        assert_eq!(next_retry_delay(0.0, 0.0, 5.0), 0.0);
        assert_eq!(next_retry_delay(2.0, 5.0, 1.0), 5.0);
    }
}

#[cfg(test)]
mod paper_tests {
    use super::{classify_paper_reply, PaperState};

    #[test]
    fn measured_codes_map_to_states() {
        // Hardware replies: `err:\x00.` closed, `err:\x02.` cover open.
        assert_eq!(classify_paper_reply(Some(0x00), true, true), PaperState::Ok);
        assert_eq!(
            classify_paper_reply(Some(0x02), true, true),
            PaperState::CoverOrNoPaper
        );
        assert_eq!(
            classify_paper_reply(Some(0x01), true, false),
            PaperState::CoverOrNoPaper
        );
        // A garbled frame proves nothing.
        assert_eq!(classify_paper_reply(None, true, true), PaperState::Unknown);
    }

    #[test]
    fn ambiguous_profiles_treat_silence_as_possible_paper_out() {
        assert_eq!(
            classify_paper_reply(None, false, true),
            PaperState::PossiblyOut
        );
        assert_eq!(
            classify_paper_reply(None, false, false),
            PaperState::Unknown
        );
    }

    #[test]
    fn unknown_codes_do_not_claim_a_paper_fault() {
        assert_eq!(
            classify_paper_reply(Some(0x04), true, false),
            PaperState::Unknown
        );
        assert_eq!(
            classify_paper_reply(Some(0xFF), true, false),
            PaperState::Unknown
        );
    }
}
