//! Application state, profile/paper selection and persistence glue.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cprint_config::{
    default_device_profile, default_paper_profile, match_device, soc_percent, BatteryLevel,
    ConfigStore, DeviceIdentity, DeviceProfile, MatchSource, PaperProfile, ProfileMatch,
};
use cprint_doc::{CoalesceKey, Document, EditorHistory, ObjectId, ObjectKind, PackedRaster};
use cprint_printer::{
    DiscoveredDevice, PrinterEvent, PrinterService, PrinterState, RfcommTransport, StatusInfo,
};
use cprint_render::{FontBook, RenderOutput, RenderParams};
use egui::TextureHandle;

use crate::fonts::FontPreview;
use crate::render_worker::RenderWorker;

pub const ZOOM_MIN: f32 = 0.05;
pub const ZOOM_MAX: f32 = 16.0;
pub const RENDER_DEBOUNCE: Duration = Duration::from_millis(100);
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Units {
    Mm,
    Dots,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    Printers,
    Paper,
    Printing,
    Editor,
    Output,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialog {
    None,
    Print,
    Settings,
    ConfirmDiscard,
    ConfirmQuit,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PendingAction {
    New,
    Open,
    Quit,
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
}

pub struct App {
    pub doc: Document,
    pub history: EditorHistory,
    pub selection: Vec<ObjectId>,

    pub mode: ViewMode,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub fit_pending: bool,
    pub units: Units,

    pub config: ConfigStore,
    pub profile: DeviceProfile,
    pub profile_auto: Option<MatchSource>,
    pub paper: PaperProfile,

    pub renderer: RenderWorker,
    pub render_generation: u64,
    pub rendered: Option<RenderOutput>,
    pub rendered_generation: u64,
    pub rendered_packed: Option<PackedRaster>,
    pub render_dirty: bool,
    pub render_busy: bool,
    pub last_change: Instant,
    pub last_render_sig: Option<(u32, u32, u32, u32, u32)>,
    pub original_tex: Option<TextureHandle>,
    pub print_tex: Option<TextureHandle>,
    pub original_tex_step: u32,
    pub print_tex_step: u32,
    pub render_error: Option<String>,

    pub printer: Option<PrinterService>,
    pub printer_state: PrinterState,
    pub status: Option<StatusInfo>,
    pub status_at: Option<Instant>,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub temperature: Option<f32>,
    pub last_mac: Option<String>,
    pub discovered: Vec<DiscoveredDevice>,
    pub scanning: bool,
    pub discovery_rx: Option<crossbeam_channel::Receiver<Vec<DiscoveredDevice>>>,
    pub connect_pending: Option<String>,
    pub last_status_query: Option<Instant>,

    pub dialog: Dialog,
    pub settings_tab: SettingsTab,
    pub toasts: Vec<Toast>,
    pub pending_action: Option<PendingAction>,
    pub font_search: String,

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
    pub canvas_drag: Option<crate::canvas::CanvasDrag>,
    pub marquee: Option<(egui::Pos2, egui::Pos2)>,
    pub renaming: Option<ObjectId>,
    pub rename_buf: String,
    pub focus_text_request: bool,

    pub show_left: bool,
    pub show_right: bool,
    pub show_grid: bool,
    pub snap_enabled: bool,
    pub show_help: bool,
    pub min_text_warn_until: Option<Instant>,

    pub print_progress: Option<(u32, u32)>,
    pub print_cancellable: bool,
    pub last_job_summary: Option<String>,

    pub exit_after_save: bool,
    pub window_size_applied: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_style(&cc.egui_ctx);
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

        let doc = Document::new();
        let history = EditorHistory::new(doc.clone());

        let fonts = FontPreview::new();
        let font_families = fonts.families().to_vec();

        let printer = PrinterService::spawn(|mac, channel| {
            Box::new(RfcommTransport::new(mac, channel, Duration::from_secs(10)))
        });

        let mut app = Self {
            doc,
            history,
            selection: Vec::new(),
            mode: ViewMode::Original,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            fit_pending: true,
            units: Units::Mm,
            config,
            profile,
            profile_auto: None,
            paper,
            renderer: RenderWorker::spawn(),
            render_generation: 0,
            rendered: None,
            rendered_generation: 0,
            rendered_packed: None,
            render_dirty: true,
            render_busy: false,
            last_change: Instant::now() - RENDER_DEBOUNCE,
            last_render_sig: None,
            original_tex: None,
            print_tex: None,
            original_tex_step: 1,
            print_tex_step: 1,
            render_error: None,
            printer: Some(printer),
            printer_state: PrinterState::Disconnected,
            status: None,
            status_at: None,
            serial: None,
            product: None,
            temperature: None,
            last_mac: persisted.last_mac.clone(),
            discovered: Vec::new(),
            scanning: false,
            discovery_rx: None,
            connect_pending: None,
            last_status_query: None,
            dialog: Dialog::None,
            settings_tab: SettingsTab::Printers,
            toasts: Vec::new(),
            pending_action: None,
            font_search: String::new(),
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
            canvas_drag: None,
            marquee: None,
            renaming: None,
            rename_buf: String::new(),
            focus_text_request: false,
            show_left: true,
            show_right: true,
            show_grid: false,
            snap_enabled: true,
            show_help: false,
            min_text_warn_until: None,
            print_progress: None,
            print_cancellable: false,
            last_job_summary: None,
            exit_after_save: false,
            window_size_applied: false,
        };
        // Font list from the print pipeline (same families, sorted).
        let book = FontBook::new();
        app.print_font_families = book.families();
        app.mark_dirty();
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

    // ------------------------------------------------------------------
    // Geometry / active profile
    // ------------------------------------------------------------------
    pub fn dpi(&self) -> f32 {
        self.profile.head.dpi
    }

    pub fn dots_per_mm(&self) -> f32 {
        crate::util::dots_per_mm(self.dpi())
    }

    pub fn head_width_dots(&self) -> u32 {
        self.profile.head.width_dots.max(8) & !7
    }

    pub fn paper_width_dots(&self) -> u32 {
        self.paper
            .print_area_dots
            .min(self.head_width_dots())
            .max(8)
    }

    pub fn paper_offset_dots(&self) -> u32 {
        let w = self.paper_width_dots();
        let head = self.head_width_dots();
        match self.paper.offset_dots {
            Some(off) => (off.max(0) as u32).min(head.saturating_sub(w)),
            None => (head.saturating_sub(w)) / 2,
        }
    }

    pub fn paper_width_mm(&self) -> f32 {
        crate::util::dots_to_mm(self.paper_width_dots() as f32, self.dpi())
    }

    pub fn canvas_height_mm(&self) -> f32 {
        crate::util::dots_to_mm(self.doc.canvas_height_dots as f32, self.dpi())
    }

    pub fn render_params(&self) -> RenderParams {
        RenderParams {
            head_width_dots: self.head_width_dots(),
            paper_offset_dots: self.paper_offset_dots(),
            paper_width_dots: self.paper_width_dots(),
            height_dots: self.doc.canvas_height_dots,
            dpi: self.dpi(),
            min_text_height_dots: self.config.config.editor.min_text_height_dots,
        }
    }

    // ------------------------------------------------------------------
    // Mutations / history
    // ------------------------------------------------------------------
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
    }

    pub fn toggle_selection(&mut self, id: ObjectId) {
        if let Some(pos) = self.selection.iter().position(|x| *x == id) {
            self.selection.remove(pos);
        } else {
            self.selection.push(id);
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
        self.profile = new_profile;
        self.config.config.active_profile_id = Some(self.profile.id.clone());
        if (self.dpi() - old_dpi).abs() > 0.01 {
            let scale = self.dpi() / old_dpi;
            for obj in &mut self.doc.objects {
                obj.transform.x *= scale;
                obj.transform.y *= scale;
                obj.transform.w *= scale;
                obj.transform.h *= scale;
                if let cprint_doc::ObjectKind::Text(t) = &mut obj.kind {
                    t.height_dots *= scale;
                    if let Some(w) = &mut t.block_width_dots {
                        *w *= scale;
                    }
                }
            }
            self.doc.canvas_height_dots =
                (self.doc.canvas_height_dots as f32 * scale).round().clamp(
                    cprint_doc::MIN_CANVAS_HEIGHT_DOTS as f32,
                    cprint_doc::MAX_CANVAS_HEIGHT_DOTS as f32,
                ) as u32;
            self.toast(
                format!(
                    "DPI профиля изменился ({} → {}), объекты пересчитаны в мм",
                    old_dpi.round(),
                    self.dpi().round()
                ),
                false,
            );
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
            if profile_id != self.profile.id {
                self.switch_profile(&profile_id);
            }
        }
        self.connect_pending = Some(mac.to_string());
        self.printer_state = PrinterState::Connecting;
        if let Some(svc) = &self.printer {
            svc.send(cprint_printer::PrinterCommand::Connect {
                mac: mac.to_string(),
                channel: self.profile.transport.rfcomm_channel,
            });
        }
        self.toast(format!("Подключаюсь к {mac}…"), false);
    }

    pub fn connect_last(&mut self) {
        let mac = self.last_mac.clone().or_else(|| {
            self.discovered
                .iter()
                .find(|d| self.device_matches(d))
                .map(|d| d.mac.clone())
        });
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
                self.last_status_query = Some(Instant::now());
            }
        }
    }

    pub fn request_print(&mut self) -> bool {
        if !matches!(self.printer_state, PrinterState::Ready) {
            self.toast("Принтер не подключён", true);
            return false;
        }
        let Some(raster) = self.rendered_packed.clone() else {
            self.toast("Нет готового растра для печати", true);
            return false;
        };
        if self.rendered_generation != self.render_generation {
            self.toast("Предпросмотр ещё пересчитывается, подождите", false);
            return false;
        }
        if let Some(svc) = &self.printer {
            let opts = cprint_printer::JobOptions {
                density: self.config.config.print.density,
                feed_lines: self.config.config.print.feed_lines,
                chunk_bytes: self.profile.transport.chunk_bytes,
                chunk_pause: Duration::from_millis(self.profile.transport.chunk_pause_ms),
                width_dots: self.head_width_dots(),
            };
            svc.send(cprint_printer::PrinterCommand::Print { raster, opts });
            self.print_progress = Some((0, self.doc.canvas_height_dots));
            self.print_cancellable = true;
            true
        } else {
            false
        }
    }

    pub fn cancel_print(&mut self) {
        if let Some(svc) = &self.printer {
            svc.cancel();
        }
        self.print_cancellable = false;
    }

    /// Drains printer events; called once per frame.
    pub fn handle_printer_events(&mut self, ctx: &egui::Context) {
        loop {
            let event = match self.printer.as_ref().and_then(|s| s.try_recv()) {
                Some(e) => e,
                None => break,
            };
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
                    if let Some(mac) = self.connect_pending.clone() {
                        self.last_mac = Some(mac.clone());
                        self.persisted.last_mac = Some(mac);
                        self.save_state_file();
                    }
                    self.connect_pending = None;
                    if let Some(svc) = &self.printer {
                        svc.send(cprint_printer::PrinterCommand::QuerySerial);
                        svc.send(cprint_printer::PrinterCommand::QueryProduct);
                        svc.send(cprint_printer::PrinterCommand::QueryTemperature);
                    }
                    self.query_status();
                }
                if state == PrinterState::Disconnected {
                    self.print_progress = None;
                    self.print_cancellable = false;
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
                        if profile_id != self.profile.id {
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
                    if profile_id != self.profile.id {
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
                self.print_progress = None;
                self.print_cancellable = false;
                match outcome {
                    cprint_printer::JobOutcome::Completed => {
                        self.last_job_summary = Some(format!(
                            "Напечатано: {:.1} см",
                            crate::util::tape_length_mm(self.doc.canvas_height_dots, self.dpi())
                                / 10.0
                        ));
                        self.toast(self.last_job_summary.clone().unwrap_or_default(), false);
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

    pub fn set_project(&mut self, doc: Document, path: Option<PathBuf>) {
        self.doc = doc;
        self.history = EditorHistory::new(self.doc.clone());
        self.selection.clear();
        self.file_path = path.clone();
        self.dirty = false;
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

fn configure_style(ctx: &egui::Context) {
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
