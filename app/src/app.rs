//! eframe application: frame loop, shortcuts, file/clipboard actions,
//! background render scheduling and printer event plumbing.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cprint_doc::{
    CoalesceKey, CodeObject, Document, ModuleGrid, ObjectKind, QuantSettings, SceneObject,
    ShapeObject, TextObject, Transform,
};
use cprint_render::{
    pack_raster, stagger_gray, stagger_paper_bits, stagger_preview_allowed, unpack_paper_bits,
    RenderParams, StaggerPreview,
};
use eframe::egui;
use egui::{Key, Modifiers};

use crate::canvas;
use crate::dialogs;
use crate::panels;
use crate::render_worker::RenderRequest;
use crate::state::{
    App, Dialog, DrawTool, PendingAction, ViewMode, RENDER_DEBOUNCE, RENDER_LIVE_INTERVAL,
};
use crate::util;

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    /// egui computes Tab focus navigation *before* `update`, so a shortcut
    /// consumed there still moves focus. Intercept plain Tab here instead.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if ctx.wants_keyboard_input() {
            return; // keep Tab navigation inside text fields
        }
        let before = raw_input.events.len();
        let mut toggled = false;
        raw_input.events.retain(|event| {
            if let egui::Event::Key {
                key: egui::Key::Tab,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                if !modifiers.shift && !modifiers.ctrl && !modifiers.alt {
                    toggled = true;
                    return false;
                }
            }
            true
        });
        if toggled {
            self.pending_tab_toggle = true;
        }
        let _ = before;
    }
}

impl App {
    /// One frame of UI logic, separated from eframe so headless tests can call it.
    pub fn tick(&mut self, ctx: &egui::Context) {
        if !self.tick_logged {
            self.tick_logged = true;
            tracing::info!("first UI frame");
        }
        self.auto_connect_tick();
        self.handle_printer_events(ctx);
        self.handle_update_events();
        self.poll_render(ctx);
        if self.stagger_preview_mode() != self.applied_stagger_preview {
            self.refresh_preview_textures(ctx);
        }
        self.handle_paste_event(ctx);
        self.handle_shortcuts(ctx);
        self.handle_dnd(ctx);
        self.check_upcoming_state(ctx);

        panels::top_bar(self, ctx);
        panels::view_toolbar(self, ctx);
        panels::tool_column(self, ctx);
        panels::left_panel(self, ctx);
        panels::right_panel(self, ctx);
        panels::bottom_bar(self, ctx);
        dialogs::recovery_banner(self, ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::same(0)))
            .show(ctx, |ui| {
                canvas::show(self, ui);
            });

        dialogs::show(self, ctx);
        self.reveal_update_popup_if_idle();
        panels::toasts(self, ctx);

        self.schedule_render(ctx);
        self.autosave_tick();
        self.handle_close(ctx);
        if !self.frame_done_logged {
            self.frame_done_logged = true;
            tracing::info!("first UI frame finished");
        }
    }
}

impl App {
    // ==================================================================
    // Shortcuts
    // ==================================================================
    /// Some clipboard owners publish text alongside a file URI; egui-winit
    /// then turns Ctrl+V into `Event::Paste` and no key event reaches
    /// `handle_shortcuts`. Treat that event like a shortcut on the canvas,
    /// but leave it alone inside text fields so normal text paste works.
    fn handle_paste_event(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pasted = ctx.input_mut(|input| {
            let pasted = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_)));
            if pasted {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Paste(_)));
                input.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::CTRL, Key::V));
            }
            pasted
        });
        if pasted {
            self.paste();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // The update popup is modal for keyboard shortcuts: an accidental
        // Ctrl+P/N/O must not replace it and lose the update prompt.
        if self.dialog == Dialog::Update {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.close_update_dialog();
            }
            return;
        }
        let text_focus = ctx.memory(|m| m.focused().is_some());
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let shift = Modifiers::SHIFT;

        // Always available.
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::S))) {
            self.save();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl_shift, Key::S))) {
            self.save_as();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::O))) {
            self.request_open();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::N))) {
            self.request_new();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::P))) {
            self.open_print_dialog();
        }
        if text_focus {
            return;
        }

        // Tool selection and instant object creation (no modifiers).
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::V)) {
            self.tool = DrawTool::Select;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::H)) {
            self.tool = DrawTool::Hand;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::B)) {
            self.tool = DrawTool::Pencil;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::N)) {
            self.tool = DrawTool::PixelPencil;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::E)) {
            self.tool = DrawTool::Eraser;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Z)) {
            self.tool = DrawTool::Zoom;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::T)) {
            self.add_text();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::U)) {
            self.add_shape();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Q)) {
            self.add_code();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::I)) {
            self.add_image_dialog();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl_shift, Key::N))) {
            self.add_paint_layer();
        }

        // Edit.
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::Z))) {
            self.undo();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl_shift, Key::Z)))
            || ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::Y)))
        {
            self.redo();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::C))) {
            self.copy_selected();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::V))) {
            self.paste();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::D))) {
            self.duplicate_selected();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::A))) {
            self.select_all();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete))
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace))
        {
            self.delete_selected();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.dialog != Dialog::None {
                self.pending_action = None;
                self.dialog = Dialog::None;
            } else {
                self.clear_selection();
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
            if let Some(id) = self.primary_selection() {
                self.renaming = Some(id);
                self.rename_buf = self
                    .doc
                    .object(id)
                    .map(|o| o.name.clone())
                    .unwrap_or_default();
                self.show_left = true;
            }
        }
        if self.pending_tab_toggle {
            self.pending_tab_toggle = false;
            self.mode = match self.mode {
                ViewMode::Original => ViewMode::Print,
                ViewMode::Print => ViewMode::Original,
            };
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P)) {
            self.mode = match self.mode {
                ViewMode::Original => ViewMode::Print,
                ViewMode::Print => ViewMode::Original,
            };
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::L))) {
            self.show_left = !self.show_left;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::Num0))) {
            self.zoom_fit();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(ctrl, Key::Num1))) {
            self.zoom_set(1.0);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Plus))
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Equals))
        {
            self.zoom_step(1.25);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Minus)) {
            self.zoom_step(0.8);
        }

        // Arrow movement (1 dot / 8 dots with Shift).
        let mut delta = egui::Vec2::ZERO;
        let fine = 1.0;
        let coarse = self.dots_per_mm().round().max(1.0);
        for (key, dx, dy) in [
            (Key::ArrowLeft, -1.0, 0.0),
            (Key::ArrowRight, 1.0, 0.0),
            (Key::ArrowUp, 0.0, -1.0),
            (Key::ArrowDown, 0.0, 1.0),
        ] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                delta += egui::vec2(dx, dy) * fine;
            }
            if ctx.input_mut(|i| i.consume_key(shift, key)) {
                delta += egui::vec2(dx, dy) * coarse;
            }
        }
        if delta != egui::Vec2::ZERO && !self.selection.is_empty() {
            let ids = self.selection.clone();
            self.doc.translate(&ids, delta.x, delta.y);
            self.record_edit(Some(CoalesceKey::document("arrow-move")));
        }
    }

    // ==================================================================
    // Render scheduling
    // ==================================================================
    fn poll_render(&mut self, ctx: &egui::Context) {
        while let Some(resp) = self.renderer.try_recv() {
            self.render_busy = false;
            if resp.generation < self.rendered_generation {
                continue;
            }
            match resp.result {
                Ok(out) => {
                    if self.rendered.is_none() {
                        tracing::info!(
                            rows = out.rows,
                            ink = out.ink_fraction,
                            warnings = out.warnings.len(),
                            "первый кадр предпросмотра отрендерен"
                        );
                    }
                    self.rendered_packed = Some(out.packed.clone());
                    self.rendered_height_dots = out.rows;
                    self.rendered = Some(out);
                    self.rendered_geometry = Some(resp.geometry);
                    self.rendered_generation = resp.generation;
                    self.render_error = None;
                    self.refresh_preview_textures(ctx);
                }
                Err(err) => {
                    tracing::warn!("render failed: {err}");
                    self.render_error = Some(err.clone());
                    self.toast(format!("Ошибка рендера: {err}"), true);
                }
            }
        }
    }

    /// Rebuilds both preview textures from the cached render. The packed
    /// raster used for printing and export is never changed: the stagger only
    /// exists on these two GPU textures.
    fn refresh_preview_textures(&mut self, ctx: &egui::Context) {
        let (orig_tex, orig_step, print_tex, print_step, mode, revision) = {
            let Some(out) = self.rendered.as_ref() else {
                return;
            };
            let max_side = ctx.input(|i| i.max_texture_side) as u32;
            let Some((head, offset, width)) = self.rendered_geometry else {
                return;
            };
            let height = out.packed.height_rows as u32;
            let mode = self.stagger_preview_mode();
            let transform = mode != StaggerPreview::Off
                && out.original.height == height
                && out.original.width == width
                && head <= out.packed.width_dots()
                && offset.saturating_add(width) <= head
                && head <= max_side
                && width <= max_side
                && stagger_preview_allowed(height, max_side);
            if mode != StaggerPreview::Off && !transform {
                tracing::debug!(
                    height,
                    max_side,
                    "stagger preview skipped: subrows would be downscaled or overflow"
                );
            }
            let revision =
                self.preview_texture_revision + u32::from(mode != self.applied_stagger_preview);
            let generation = self.rendered_generation;

            let original = if transform {
                stagger_gray(&out.original, mode)
            } else {
                out.original.clone()
            };
            let (orig_tex, orig_step) = util::upload_gray(
                ctx,
                format!("original-{generation}-{revision}"),
                &original,
                max_side as usize,
            );
            let packed_preview = if transform {
                let bits = unpack_paper_bits(&out.packed, head, offset, width);
                let shifted = stagger_paper_bits(&bits, width, height, mode);
                pack_raster(&shifted, width, height * 2, head, offset, width)
            } else {
                out.packed.clone()
            };
            let (print_tex, print_step) = util::upload_packed(
                ctx,
                format!("print-{generation}-{revision}"),
                &packed_preview,
                max_side as usize,
            );
            (orig_tex, orig_step, print_tex, print_step, mode, revision)
        };
        self.applied_stagger_preview = mode;
        self.preview_texture_revision = revision;
        self.original_tex = Some(orig_tex);
        self.print_tex = Some(print_tex);
        self.original_tex_step = orig_step;
        self.print_tex_step = print_step;
    }

    fn dispatch_render(&mut self, doc: Document, params: RenderParams) {
        self.render_generation += 1;
        self.renderer.request(RenderRequest {
            generation: self.render_generation,
            doc_epoch: self.doc_epoch,
            doc,
            params,
        });
        self.render_busy = true;
        self.render_dirty = false;
        self.last_dispatch = Instant::now();
        tracing::debug!(generation = self.render_generation, "render requested");
    }

    fn schedule_render(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let params = self.render_params();
        let sig = (
            params.head_width_dots,
            params.paper_offset_dots,
            params.paper_width_dots,
            params.height_dots,
            params.dpi.to_bits(),
        );
        if self.last_render_sig != Some(sig) {
            self.render_dirty = true;
            // Only a *change* of parameters restarts the debounce window; the
            // initial signature (None) must not delay the first preview.
            if self.last_render_sig.is_some() {
                self.last_change = now;
            }
            self.last_render_sig = Some(sig);
        }
        // A fresh `last_change` means the user is still editing. That is the
        // shared signal for sliders, paper-size drags and paint strokes: keep
        // a trailing debounce when idle, but refresh at a live cadence while
        // input continues instead of waiting for the gesture to end.
        let editing_now = self.last_change != self.last_seen_change;
        self.last_seen_change = self.last_change;

        if self.render_busy {
            if self.render_dirty {
                // At most one pending snapshot, always the newest state.
                self.queued_render = Some((self.doc.clone(), params));
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        if let Some((queued_doc, queued_params)) = self.queued_render.take() {
            // An edit may have landed in the same frame the worker answered.
            // Never submit a queued snapshot that is older than `render_dirty`.
            if self.render_dirty {
                let params = self.render_params();
                self.dispatch_render(self.doc.clone(), params);
            } else {
                self.dispatch_render(queued_doc, queued_params);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        if self.render_dirty {
            let elapsed = now.duration_since(self.last_change);
            let since_dispatch = now.duration_since(self.last_dispatch);
            if elapsed >= RENDER_DEBOUNCE || (editing_now && since_dispatch >= RENDER_LIVE_INTERVAL)
            {
                let doc = self.doc.clone();
                self.dispatch_render(doc, params);
            } else {
                let quiet = RENDER_DEBOUNCE.saturating_sub(elapsed);
                let live = if editing_now {
                    RENDER_LIVE_INTERVAL.saturating_sub(since_dispatch)
                } else {
                    Duration::MAX
                };
                ctx.request_repaint_after(quiet.min(live));
            }
        }
        if self.render_busy {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    // ==================================================================
    // Last used directory for file dialogs
    // ==================================================================
    fn last_dir(&self) -> Option<PathBuf> {
        self.persisted
            .last_dir
            .as_ref()
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from)
            .filter(|d| d.is_dir())
    }

    fn remember_dir(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                self.persisted.last_dir = Some(parent.to_string_lossy().to_string());
                self.save_state_file();
            }
        }
    }

    // ==================================================================
    // Autosave / close
    // ==================================================================
    fn autosave_tick(&mut self) {
        let interval = Duration::from_secs(self.config.config.editor.autosave_secs.max(5));
        if self.dirty && self.last_autosave.elapsed() >= interval {
            self.autosave();
            self.last_autosave = Instant::now();
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            // Do not let the window disappear while apt-get/pkexec is in
            // flight; the install thread would be killed mid-package.
            if self.update_stage == crate::state::UpdateStage::Installing {
                self.exit_after_save = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                return;
            }
            if self.exit_after_save {
                self.save_state_file();
                return;
            }
            if self.dirty {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending_action = Some(PendingAction::Quit);
                self.dialog = Dialog::ConfirmQuit;
            } else {
                self.save_state_file();
            }
        }
    }

    // ==================================================================
    // Document actions
    // ==================================================================
    pub fn request_new(&mut self) {
        if self.dirty {
            self.pending_action = Some(PendingAction::New);
            self.dialog = Dialog::ConfirmDiscard;
        } else {
            self.new_project();
        }
    }

    pub fn request_open(&mut self) {
        self.request_open_path(None);
    }

    pub fn request_open_path(&mut self, path: Option<PathBuf>) {
        if self.dirty {
            self.pending_action = Some(PendingAction::Open);
            self.pending_path = path;
            self.dialog = Dialog::ConfirmDiscard;
        } else {
            match path {
                Some(p) => self.open_path(&p),
                None => self.open_dialog_now(),
            }
        }
    }

    pub fn request_quit(&mut self) {
        if self.update_stage == crate::state::UpdateStage::Installing {
            self.toast("Дождитесь завершения установки обновления", false);
            return;
        }
        if self.dirty {
            self.pending_action = Some(PendingAction::Quit);
            self.dialog = Dialog::ConfirmQuit;
        } else {
            self.exit_after_save = true;
        }
    }

    pub fn complete_pending(&mut self) {
        let Some(action) = self.pending_action.take() else {
            self.dialog = Dialog::None;
            return;
        };
        self.dialog = Dialog::None;
        match action {
            PendingAction::New => self.new_project(),
            PendingAction::Open => match self.pending_path.take() {
                Some(p) => self.open_path(&p),
                None => self.open_dialog_now(),
            },
            PendingAction::Quit => self.exit_after_save = true,
        }
    }

    pub fn complete_pending_without_save(&mut self) {
        let Some(action) = self.pending_action.take() else {
            self.dialog = Dialog::None;
            return;
        };
        self.dialog = Dialog::None;
        match action {
            PendingAction::New => self.new_project(),
            PendingAction::Open => match self.pending_path.take() {
                Some(p) => self.open_path(&p),
                None => self.open_dialog_now(),
            },
            PendingAction::Quit => self.exit_after_save = true,
        }
    }

    pub fn new_project(&mut self) {
        let mut doc = Document::new();
        doc.paper_profile_id = self.paper.id.clone();
        doc.set_printer_snapshot(
            Some(self.profile.id.clone()),
            self.dpi(),
            self.head_width_dots(),
        );
        self.set_project(doc, None);
        // Never delete the crash-recovery file here: the user may not have seen
        // the recovery banner yet. It is removed after a successful save.
        self.startup_recovery = None;
        self.toast("Новый проект", false);
    }

    pub fn save(&mut self) -> bool {
        if let Some(path) = self.file_path.clone() {
            self.save_to(&path)
        } else {
            self.save_as()
        }
    }

    pub fn save_as(&mut self) -> bool {
        let mut dialog = rfd::FileDialog::new()
            .add_filter("CatPrint project", &["cprint"])
            .set_file_name("project.cprint");
        if let Some(dir) = self
            .file_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .or_else(|| self.last_dir())
        {
            dialog = dialog.set_directory(dir);
        }
        match dialog.save_file() {
            Some(mut path) => {
                if path.extension().is_none() {
                    path.set_extension("cprint");
                }
                self.save_to(&path)
            }
            None => false,
        }
    }

    fn save_to(&mut self, path: &Path) -> bool {
        self.doc.set_printer_snapshot(
            Some(self.profile.id.clone()),
            self.dpi(),
            self.head_width_dots(),
        );
        match cprint_doc::save_project_atomic(&self.doc, path) {
            Ok(()) => {
                self.file_path = Some(path.to_path_buf());
                self.dirty = false;
                self.saved_fingerprint = Some(crate::state::fingerprint(&self.doc));
                let s = path.to_string_lossy().to_string();
                self.persisted.recent_files.retain(|r| r != &s);
                self.persisted.recent_files.insert(0, s);
                self.persisted.recent_files.truncate(8);
                self.save_state_file();
                let _ = std::fs::remove_file(&self.autosave_path);
                self.startup_recovery = None;
                self.toast(format!("Сохранено: {}", path.display()), false);
                true
            }
            Err(err) => {
                self.toast(format!("Не удалось сохранить: {err}"), true);
                false
            }
        }
    }

    pub fn open_dialog_now(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("CatPrint project", &["cprint"]);
        if let Some(dir) = self.last_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        self.open_path(&path);
    }

    pub fn open_path(&mut self, path: &Path) {
        self.remember_dir(path);
        match cprint_doc::load_project(path) {
            Ok(doc) => {
                if let Some(saved_width) = doc.printer_width_dots {
                    if saved_width != self.head_width_dots() {
                        self.toast(
                            format!(
                                "Проект сохранён для ширины {saved_width} точек, активный профиль — {}",
                                self.head_width_dots()
                            ),
                            false,
                        );
                    }
                }
                if let Some(saved_dpi) = doc.printer_dpi {
                    if (saved_dpi - self.dpi()).abs() > 0.5 {
                        self.toast(
                            format!(
                                "Проект сохранён для DPI {:.0}, активный профиль {:.0} — возможен масштаб",
                                saved_dpi,
                                self.dpi()
                            ),
                            false,
                        );
                    }
                }
                self.set_project(doc, Some(path.to_path_buf()));
                self.startup_recovery = None;
                self.toast("Проект открыт", false);
            }
            Err(err) => self.toast(format!("Не удалось открыть проект: {err}"), true),
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self
            .doc
            .objects
            .iter()
            .filter(|o| o.visible)
            .map(|o| o.id)
            .collect();
    }

    pub fn delete_selected(&mut self) {
        let ids = self.selection.clone();
        self.delete_objects(&ids);
    }

    pub fn delete_objects(&mut self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        let mut removed_assets = Vec::new();
        for id in ids {
            if let Some((_, obj)) = self.doc.remove_object(*id) {
                match &obj.kind {
                    ObjectKind::Image { asset_id, .. } | ObjectKind::PixToPix { asset_id, .. } => {
                        removed_assets.push(*asset_id)
                    }
                    _ => {}
                }
            }
        }
        for asset in removed_assets {
            self.doc.gc_asset(asset);
        }
        self.selection.retain(|id| !ids.contains(id));
        self.record_edit(None);
    }

    pub fn copy_selected(&mut self) {
        self.clipboard = self
            .selection
            .iter()
            .filter_map(|id| self.doc.object(*id).cloned())
            .collect();
        // Claim the OS clipboard with an empty text marker. The objects are not
        // serialisable, but ownership is what lets `paste()` tell "the user
        // just copied these objects" from a stale internal copy.
        self.clipboard_owned = !self.clipboard.is_empty() && self.clipboard_access.set_text("");
        if !self.clipboard.is_empty() {
            self.toast(
                format!("Скопировано объектов: {}", self.clipboard.len()),
                false,
            );
        }
    }

    pub fn paste(&mut self) {
        let os_available = self.clipboard_access.is_available();
        // External image clipboard has priority (when no text field is focused).
        if let Some(image) = self.clipboard_access.get_image() {
            let w = image.width as u32;
            let h = image.height as u32;
            let mut rgba = Vec::with_capacity(image.bytes.len());
            for chunk in image.bytes.chunks_exact(4) {
                rgba.push(chunk[0]);
                rgba.push(chunk[1]);
                rgba.push(chunk[2]);
                rgba.push(chunk[3]);
            }
            let img = image::RgbaImage::from_raw(w, h, rgba);
            if let Some(img) = img {
                let mut png = Vec::new();
                if image::DynamicImage::ImageRgba8(img)
                    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                    .is_ok()
                {
                    self.add_image_bytes(png, "clipboard.png".into());
                    return;
                }
            }
        }
        // File managers (Dolphin, Nautilus) publish text/uri-list; arboard
        // decodes it into local paths on both Wayland and X11.
        let files = self.clipboard_access.get_files();
        if self.paste_from_files(&files) {
            return;
        }
        if self.clipboard.is_empty() {
            self.toast("Буфер обмена пуст", false);
            return;
        }
        // The internal object clipboard is not OS clipboard data: only paste it
        // while our empty marker still owns the clipboard. After an external
        // copy or a clear, those objects are stale and must not reappear.
        let os_text = if os_available {
            self.clipboard_access.get_text()
        } else {
            None
        };
        if !Self::internal_clipboard_is_current(
            os_available,
            self.clipboard_owned,
            os_text.as_deref(),
        ) {
            self.toast("Буфер обмена изменился — скопируйте объекты заново", true);
            return;
        }
        let clip = self.clipboard.clone();
        let mut skipped = 0usize;
        for mut obj in clip {
            let asset_ok = match &obj.kind {
                cprint_doc::ObjectKind::Image { asset_id, .. }
                | cprint_doc::ObjectKind::PixToPix { asset_id, .. } => {
                    self.doc.asset(*asset_id).is_some()
                }
                _ => true,
            };
            if !asset_ok {
                skipped += 1;
                continue;
            }
            obj.transform.x += 10.0;
            obj.transform.y += 10.0;
            let id = self.doc.add_object(obj);
            if !self.selection.contains(&id) {
                self.selection.push(id);
            }
        }
        if skipped > 0 {
            self.toast(format!("Пропущено объектов без ассетов: {skipped}"), true);
        }
        self.record_edit(None);
    }

    /// Whether the internal object clipboard still matches the OS clipboard.
    ///
    /// Without a usable OS clipboard, or when the ownership marker could not
    /// be written, the old best-effort behaviour is kept: the objects remain
    /// pasteable. Otherwise the empty marker written by `copy_selected` must
    /// still be the current clipboard text.
    fn internal_clipboard_is_current(os_available: bool, owned: bool, text: Option<&str>) -> bool {
        !os_available || !owned || matches!(text, Some(""))
    }

    /// Inserts the first file from an OS clipboard file list. Returns true
    /// when the list was non-empty: an external paste is consumed even if
    /// that file cannot be read, so it never silently duplicates internal
    /// objects left over from an earlier `copy_selected`.
    fn paste_from_files(&mut self, files: &[PathBuf]) -> bool {
        let Some(path) = files.first() else {
            return false;
        };
        let inserted = self.add_image_file(path);
        if files.len() > 1 && inserted {
            self.toast("Вставлен первый файл из буфера обмена", false);
        }
        true
    }

    /// Returns whether an object was actually added, so a multi-file toast
    /// never claims success after a read or decode failure.
    fn add_image_file(&mut self, path: &Path) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            self.toast(
                format!("Не удалось прочитать файл: {}", path.display()),
                true,
            );
            return false;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        let before = self.doc.objects.len();
        self.add_image_bytes(bytes, name);
        self.doc.objects.len() > before
    }

    pub fn duplicate_selected(&mut self) {
        let ids = self.selection.clone();
        let mut new_ids = Vec::new();
        for id in ids {
            if let Some(new_id) = self.doc.duplicate_object(id) {
                new_ids.push(new_id);
            }
        }
        if !new_ids.is_empty() {
            self.selection = new_ids;
            self.record_edit(None);
        }
    }

    pub fn undo(&mut self) {
        let old_h = self.doc.canvas_height_dots;
        if self.history.undo(&mut self.doc) {
            self.selection.retain(|id| self.doc.object(*id).is_some());
            self.adopt_doc_context();
            self.reconcile_viewport_height(old_h);
            self.dirty = self.saved_fingerprint != Some(crate::state::fingerprint(&self.doc));
            self.render_dirty = true;
            self.last_change = Instant::now();
        }
    }

    pub fn redo(&mut self) {
        let old_h = self.doc.canvas_height_dots;
        if self.history.redo(&mut self.doc) {
            self.selection.retain(|id| self.doc.object(*id).is_some());
            self.adopt_doc_context();
            self.reconcile_viewport_height(old_h);
            self.dirty = self.saved_fingerprint != Some(crate::state::fingerprint(&self.doc));
            self.render_dirty = true;
            self.last_change = Instant::now();
        }
    }

    pub fn zoom_fit(&mut self) {
        self.fit_pending = true;
    }

    pub fn zoom_set(&mut self, zoom: f32) {
        let new = zoom.clamp(crate::state::ZOOM_MIN, crate::state::ZOOM_MAX);
        self.pan *= new / self.zoom;
        self.zoom = new;
    }

    pub fn zoom_step(&mut self, factor: f32) {
        let new = (self.zoom * factor).clamp(crate::state::ZOOM_MIN, crate::state::ZOOM_MAX);
        self.pan *= new / self.zoom;
        self.zoom = new;
    }

    // ==================================================================
    // Objects
    // ==================================================================
    pub fn add_image_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            "Изображения",
            &["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"],
        );
        if let Some(dir) = self.last_dir() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.remember_dir(&path);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "image".into());
                    self.add_image_bytes(bytes, name);
                }
                Err(err) => self.toast(format!("Не удалось прочитать файл: {err}"), true),
            }
        }
    }

    /// Visible part of the paper in printer dots; the whole paper until the
    /// canvas has reported a frame.
    fn placement_area(&self) -> egui::Rect {
        let paper = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(
                self.paper_width_dots() as f32,
                self.doc.canvas_height_dots as f32,
            ),
        );
        if self.visible_dots == egui::Rect::NOTHING {
            return paper;
        }
        let area = self.visible_dots.intersect(paper);
        if area.width() > 0.0 && area.height() > 0.0 {
            area
        } else {
            paper
        }
    }

    pub fn add_image_bytes(&mut self, bytes: Vec<u8>, file_name: String) {
        let Some((w, h)) = util::image_dimensions(&bytes) else {
            self.toast("Не удалось распознать изображение", true);
            return;
        };
        let asset_id = self.doc.add_asset(&file_name, &file_name, w, h, bytes);
        let paper_w = self.paper_width_dots() as f32;
        let paper_h = self.doc.canvas_height_dots as f32;
        let area = self.placement_area();
        let display_name = file_name
            .rsplit('.')
            .nth(1)
            .map(|_| file_name.clone())
            .unwrap_or_else(|| file_name.clone());

        let scale = (1.0f32)
            .min(0.8 * area.width() / w.max(1) as f32)
            .min(0.8 * area.height() / h.max(1) as f32);
        let tw = (w as f32 * scale).max(1.0);
        let th = (h as f32 * scale).max(1.0);
        let kind = ObjectKind::Image {
            asset_id,
            crop: None,
            effects: Default::default(),
            quant: quant_from_preset(&self.config.config.editor.default_dither),
            nearest: self.config.config.editor.default_dither == "pixel",
            paint: Vec::new(),
            pixel_exact: None,
        };
        let (x, y) = clamp_rect_to_paper(
            area.center().x - tw * 0.5,
            area.center().y - th * 0.5,
            tw,
            th,
            paper_w,
            paper_h,
        );
        let transform = Transform::new(x, y, tw, th);
        let obj = SceneObject::new(0, display_name, transform, kind);
        let id = self.doc.add_object(obj);
        self.select_only(id);
        self.record_edit(None);
        if (w as f32) < paper_w * 0.25 {
            self.toast(
                "Изображение небольшое — для пиксель-арта включите режим «Пиксель в точку»",
                false,
            );
        }
    }

    pub fn replace_image_dialog(&mut self, object_id: u64) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            "Изображения",
            &["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"],
        );
        if let Some(dir) = self.last_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        self.remember_dir(&path);
        let Ok(bytes) = std::fs::read(&path) else {
            self.toast("Не удалось прочитать файл", true);
            return;
        };
        let Some((w, h)) = util::image_dimensions(&bytes) else {
            self.toast("Не удалось распознать изображение", true);
            return;
        };
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".into());
        let new_asset = self.doc.add_asset(&file_name, &file_name, w, h, bytes);
        let mut old_asset = None;
        if let Some(obj) = self.doc.object_mut(object_id) {
            match &mut obj.kind {
                ObjectKind::Image {
                    asset_id,
                    pixel_exact,
                    ..
                } => {
                    old_asset = Some(*asset_id);
                    *asset_id = new_asset;
                    if let Some(k) = pixel_exact {
                        obj.transform.w = (w * *k) as f32;
                        obj.transform.h = (h * *k) as f32;
                    }
                }
                ObjectKind::PixToPix {
                    asset_id, scale, ..
                } => {
                    old_asset = Some(*asset_id);
                    *asset_id = new_asset;
                    obj.transform.w = (w * *scale) as f32;
                    obj.transform.h = (h * *scale) as f32;
                }
                _ => {}
            }
        }
        if let Some(old) = old_asset {
            self.doc.gc_asset(old);
        }
        self.record_edit(None);
    }

    /// Adds a blank 1:1 paint layer covering the current page.
    ///
    /// The pencil and eraser already paint on `PixToPix` objects, so this
    /// gives the user a surface to draw on without importing an image first.
    pub fn add_paint_layer(&mut self) {
        let w = self.paper_width_dots().max(1);
        let h = self.doc.canvas_height_dots.max(1);
        let img = image::GrayImage::from_pixel(w, h, image::Luma([255]));
        let mut png = Vec::new();
        if image::DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .is_err()
        {
            self.toast("Не удалось создать слой для рисования", true);
            return;
        }
        let name = "Слой для рисования";
        let asset_id = self.doc.add_asset(name, name, w, h, png);
        let id = self.doc.add_object(SceneObject::new(
            0,
            name,
            Transform::new(0.0, 0.0, w as f32, h as f32),
            ObjectKind::PixToPix {
                asset_id,
                scale: 1,
                paint: Vec::new(),
                transparent: true,
            },
        ));
        self.select_only(id);
        if self.tool == crate::state::DrawTool::Select {
            self.tool = crate::state::DrawTool::Pencil;
        }
        self.record_edit(None);
        self.toast("Слой добавлен — рисуйте карандашом", false);
    }

    pub fn add_text(&mut self) {
        let paper_w = self.paper_width_dots() as f32;
        let paper_h = self.doc.canvas_height_dots as f32;
        let area = self.placement_area();
        let height = (area.height() * 0.07).clamp(12.0, 48.0);
        let width = (0.8 * area.width()).min(0.8 * paper_w).max(1.0);
        let mut text = TextObject {
            content: "Текст".into(),
            ..Default::default()
        };
        text.height_dots = height;
        let (x, y) = clamp_rect_to_paper(
            area.center().x - width * 0.5,
            area.center().y - height * 0.5,
            width,
            height,
            paper_w,
            paper_h,
        );
        let transform = Transform::new(x, y, width, height);
        let id = self.doc.add_object(SceneObject::new(
            0,
            "Текст",
            transform,
            ObjectKind::Text(text),
        ));
        self.select_only(id);
        self.sync_text_bounds(id);
        // Rasterisation may resize the bounds; keep the measured text centred.
        if let Some(obj) = self.doc.object_mut(id) {
            let (nx, ny) = clamp_rect_to_paper(
                area.center().x - obj.transform.w * 0.5,
                area.center().y - obj.transform.h * 0.5,
                obj.transform.w,
                obj.transform.h,
                paper_w,
                paper_h,
            );
            obj.transform.x = nx;
            obj.transform.y = ny;
        }
        self.record_edit(None);
        self.focus_text_request = true;
    }

    pub fn add_shape(&mut self) {
        let paper_w = self.paper_width_dots() as f32;
        let paper_h = self.doc.canvas_height_dots as f32;
        let area = self.placement_area();
        let w = (0.4 * area.width()).clamp(20.0, (0.7 * paper_w).max(20.0));
        let h = (0.4 * area.height()).clamp(20.0, 160.0);
        let shape = ShapeObject {
            shape: cprint_doc::ShapeKind::Rect,
            stroke_dots: 2.0,
            filled: false,
        };
        let (x, y) = clamp_rect_to_paper(
            area.center().x - w * 0.5,
            area.center().y - h * 0.5,
            w,
            h,
            paper_w,
            paper_h,
        );
        let transform = Transform::new(x, y, w, h);
        let id = self.doc.add_object(SceneObject::new(
            0,
            "Фигура",
            transform,
            ObjectKind::Shape(shape),
        ));
        self.select_only(id);
        self.record_edit(None);
    }

    /// Creates a square DataMatrix object with a valid default payload.
    pub fn add_code(&mut self) {
        let mut code = CodeObject {
            input: "HELLO".into(),
            ..Default::default()
        };
        code.bytes = code.resolve().unwrap_or_default();
        let grid = util::code_grid(&code, &code.bytes).unwrap_or(ModuleGrid::square(10));
        let area = self.placement_area();
        let paper_w = self.paper_width_dots() as f32;
        let paper_h = self.doc.canvas_height_dots as f32;
        let fit = 0.6 * area.width().min(area.height());
        let mut module_dots = 1u32;
        code.module_dots = 1;
        for candidate in 1..=8u32 {
            code.module_dots = candidate;
            let fits = code
                .extent_dots(grid.cols, grid.rows)
                .is_some_and(|(width, height)| (width as f32) <= fit && (height as f32) <= fit);
            if fits {
                module_dots = candidate;
            } else {
                break;
            }
        }
        code.module_dots = module_dots;
        let (width, height) = code.extent_dots(grid.cols, grid.rows).unwrap_or((36, 36));
        let (x, y) = clamp_rect_to_paper(
            area.center().x - width as f32 * 0.5,
            area.center().y - height as f32 * 0.5,
            width as f32,
            height as f32,
            paper_w,
            paper_h,
        );
        let id = self.doc.add_object(SceneObject::new(
            0,
            "Код",
            Transform::new(x, y, width as f32, height as f32),
            ObjectKind::Code(code),
        ));
        self.select_only(id);
        self.record_edit(None);
        self.focus_text_request = true;
    }

    // ==================================================================
    // Export
    // ==================================================================
    pub fn open_print_dialog(&mut self) {
        if matches!(
            self.printer_state,
            cprint_printer::PrinterState::Disconnected | cprint_printer::PrinterState::Error
        ) && self.preferred_mac().is_some()
        {
            // Opening the print dialog restarts the retry cycle from scratch.
            self.arm_auto_connect("окно печати");
        }
        if self.rendered_packed.is_none() {
            self.render_dirty = true;
            self.last_change = Instant::now() - RENDER_DEBOUNCE;
        }
        self.dialog = Dialog::Print;
    }

    pub fn export_png(&mut self) {
        let Some(raster) = self.rendered_packed.clone() else {
            self.toast("Предпросмотр ещё не готов", true);
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name("print.png");
        if let Some(dir) = self.last_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        self.remember_dir(&path);
        let img = logical_gray_from_packed(&self.calibrated_raster(&raster));
        match img.save(&path) {
            Ok(()) => self.toast(format!("Экспорт PNG: {}", path.display()), false),
            Err(err) => self.toast(format!("Ошибка экспорта: {err}"), true),
        }
    }

    pub fn export_bin(&mut self) {
        let Some(raster) = self.rendered_packed.clone() else {
            self.toast("Предпросмотр ещё не готов", true);
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .add_filter("ESC/POS binary", &["bin"])
            .set_file_name("print.bin");
        if let Some(dir) = self.last_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        self.remember_dir(&path);
        let raster = self.calibrated_raster(&raster);
        let opts = self.job_options(self.config.config.print.disconnect_after_job);
        match cprint_printer::build_job(&raster, &opts) {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => self.toast(format!("Экспорт .bin: {}", path.display()), false),
                Err(err) => self.toast(format!("Ошибка экспорта: {err}"), true),
            },
            Err(err) => self.toast(format!("Валидатор растра: {err}"), true),
        }
    }

    // ==================================================================
    // Drag-n-drop
    // ==================================================================
    fn handle_dnd(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "image".into());
                        self.add_image_bytes(bytes, name);
                    }
                    Err(err) => self.toast(format!("DnD: {err}"), true),
                }
            } else if let Some(bytes) = file.bytes {
                self.add_image_bytes(bytes.to_vec(), file.name);
            }
        }
    }

    // ==================================================================
    // Misc
    // ==================================================================
    fn check_upcoming_state(&mut self, ctx: &egui::Context) {
        if self.exit_after_save {
            self.save_state_file();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Apply persisted window size once, clamped to the current screen so a
        // stale size from another monitor cannot push panels off-screen.
        if !self.window_size_applied {
            let screen = ctx.input(|i| i.screen_rect().size());
            let desired = self
                .persisted
                .window_size
                .map(|s| egui::vec2(s[0], s[1]))
                .unwrap_or(screen);
            let clamped = egui::vec2(
                desired.x.min(screen.x * 0.95).max(980.0),
                desired.y.min(screen.y * 0.95).max(620.0),
            );
            if (clamped.x - screen.x).abs() > 1.0 || (clamped.y - screen.y).abs() > 1.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(clamped));
            }
            self.window_size_applied = true;
        }
        let file_name = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Без имени".to_string());
        let title = format!(
            "{}{} — CatPrint Studio",
            file_name,
            if self.dirty { " *" } else { "" }
        );
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        // Record the actual window size for the next run.
        let size = ctx
            .input(|i| i.viewport().inner_rect.map(|r| r.size()))
            .unwrap_or_else(|| ctx.input(|i| i.screen_rect().size()));
        if size.x > 100.0 && size.y > 100.0 {
            self.persisted.window_size = Some([size.x, size.y]);
        }
    }
}

/// Moves a rectangle the minimum distance that keeps it inside the paper.
/// A rectangle wider/taller than the paper is pinned to the paper origin.
fn clamp_rect_to_paper(x: f32, y: f32, w: f32, h: f32, paper_w: f32, paper_h: f32) -> (f32, f32) {
    let x = if w >= paper_w {
        0.0
    } else {
        x.clamp(0.0, paper_w - w)
    };
    let y = if h >= paper_h {
        0.0
    } else {
        y.clamp(0.0, paper_h - h)
    };
    (x, y)
}

fn quant_from_preset(name: &str) -> QuantSettings {
    match name {
        "floyd" | "floyd_steinberg" => QuantSettings::FloydSteinberg { strength: 1.0 },
        "atkinson" => QuantSettings::Atkinson { strength: 1.0 },
        "bayer4" => QuantSettings::Bayer {
            size: cprint_doc::BayerSize::N4,
            strength: 1.0,
        },
        "bayer8" => QuantSettings::Bayer {
            size: cprint_doc::BayerSize::N8,
            strength: 1.0,
        },
        _ => QuantSettings::Threshold { threshold: 128 },
    }
}

/// Converts the packed printer raster back into a logical (unrotated) image.
pub fn logical_gray_from_packed(raster: &cprint_doc::PackedRaster) -> image::GrayImage {
    let w = raster.width_dots();
    let h = raster.height_rows as u32;
    let mut img = image::GrayImage::from_pixel(w, h, image::Luma([255]));
    for y in 0..h {
        let py = (h - 1 - y) as usize;
        let row = raster.row(py);
        for x in 0..w {
            let px = w - 1 - x;
            let bit = (row[(px / 8) as usize] >> (7 - (px % 8))) & 1;
            if bit == 1 {
                img.put_pixel(x, y, image::Luma([0]));
            }
        }
    }
    img
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::OnceLock;

    pub(crate) fn use_temp_xdg() {
        static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
        let dir = DIR.get_or_init(|| tempfile::tempdir().unwrap());
        std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
        std::env::set_var("XDG_STATE_HOME", dir.path().join("state"));
    }

    fn run_frame(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 820.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.tick(ctx));
    }

    fn run_input_frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 820.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.tick(ctx));
    }

    #[test]
    fn continuous_edit_dispatches_a_live_render_before_the_debounce_expires() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.render_busy = false;
        app.render_dirty = true;
        app.last_change = Instant::now();
        app.last_seen_change = app.last_change - Duration::from_millis(1);
        app.last_dispatch = Instant::now() - RENDER_LIVE_INTERVAL * 2;
        let before = app.render_generation;
        run_frame(&ctx, &mut app);
        assert!(
            app.render_generation > before,
            "live input must not wait 100 ms"
        );
        assert!(app.render_busy);
    }

    #[test]
    fn newest_edit_is_queued_while_the_worker_is_busy() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.render_busy = true;
        app.render_dirty = true;
        run_frame(&ctx, &mut app);
        assert!(app.queued_render.is_some());

        // The worker answered; the queued state must go out immediately.
        app.render_busy = false;
        let before = app.render_generation;
        run_frame(&ctx, &mut app);
        assert!(app.queued_render.is_none());
        assert!(app.render_generation > before);
    }

    #[test]
    fn queued_render_uses_the_newest_state_when_an_edit_lands_with_the_response() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.render_busy = true;
        app.render_dirty = true;
        run_frame(&ctx, &mut app);
        let queued_h = app.queued_render.as_ref().unwrap().0.canvas_height_dots;

        // The worker answered and a new edit landed before schedule_render.
        app.render_busy = false;
        let target_h = queued_h + 137;
        app.set_canvas_height(target_h);
        let generation = app.render_generation;
        run_frame(&ctx, &mut app);
        assert!(app.queued_render.is_none());
        assert!(app.render_generation > generation);

        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(20));
            run_frame(&ctx, &mut app);
            if app.rendered_generation >= app.render_generation {
                break;
            }
        }
        assert_eq!(
            app.rendered_height_dots, target_h,
            "preview must contain the last edit, not the queued snapshot"
        );
    }

    #[test]
    fn pencil_drag_repaints_before_the_button_is_released() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let img = image::GrayImage::from_pixel(24, 24, image::Luma([128]));
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        app.add_image_bytes(png, "paint.png".into());
        app.tool = crate::state::DrawTool::Pencil;
        for _ in 0..12 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
            if !app.render_busy && app.rendered.is_some() {
                break;
            }
        }
        assert!(app.rendered.is_some());
        app.pan.y += 120.0; // bring the object comfortably into the viewport
                            // Let the canvas settle on the new pan (fit/clamp may rewrite it,
                            // and panel widths can still change between headless frames) before
                            // reading the view rect the click coordinates are based on.
        run_frame(&ctx, &mut app);
        run_frame(&ctx, &mut app);
        // Selected object centre in screen space, mirroring canvas::show:
        // origin = view.center + pan - size/2. Taken from the object's own
        // transform (not a hard-coded dot) so the test does not depend on
        // which paper profile the shared test config happens to select.
        let object_centre = |app: &App| {
            let (cx, cy) = app
                .primary_selection()
                .and_then(|id| app.doc.object(id))
                .map(|o| o.transform.center())
                .unwrap_or((0.0, 0.0));
            app.canvas_view.center()
                + app.pan
                + egui::vec2(
                    cx - app.paper_width_dots() as f32 * 0.5,
                    cy - app.doc.canvas_height_dots as f32 * 0.5,
                ) * app.zoom
        };
        let at = object_centre(&app);
        // Move and press in a single frame so the click is tested against
        // the same layout the coordinates were computed from.
        run_input_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(at + egui::vec2(6.0, 4.0))],
        );
        assert!(
            matches!(
                app.canvas_drag,
                Some(crate::canvas::CanvasDrag::Paint { .. })
            ),
            "pencil drag must start on the object"
        );
        let generation = app.render_generation;
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(at + egui::vec2(2.0, 1.0))],
        );
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(35));
            run_frame(&ctx, &mut app);
            if app.render_generation > generation {
                break;
            }
        }
        assert!(
            app.render_generation > generation,
            "stroke must repaint while LMB is still down"
        );
        assert!(matches!(
            app.canvas_drag,
            Some(crate::canvas::CanvasDrag::Paint { .. })
        ));
    }

    #[test]
    fn lost_release_finishes_the_gesture_without_deleting_the_guide() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;

        let press = egui::pos2(446.0, 80.0); // top ruler strip
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(press)]);
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(456.0, 300.0))],
        );
        assert!(matches!(
            app.canvas_drag,
            Some(crate::canvas::CanvasDrag::Guide { .. })
        ));

        // The pointer leaves the window and the release is lost.
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerGone]);
        assert!(
            app.canvas_drag.is_none(),
            "a lost release must not leave the canvas blocked"
        );
        assert_eq!(
            app.doc.guides.len(),
            1,
            "leaving the window keeps the guide"
        );
    }

    #[test]
    fn new_project_clears_a_stale_canvas_drag() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.canvas_drag = Some(crate::canvas::CanvasDrag::Marquee {
            start: egui::pos2(10.0, 10.0),
            current: egui::pos2(20.0, 20.0),
        });
        app.set_project(Document::new(), None);
        assert!(app.canvas_drag.is_none());
    }

    #[test]
    fn guide_pull_move_and_drop_into_ruler() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;

        let press = egui::pos2(446.0, 80.0); // top ruler strip
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(press)]);
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(456.0, 300.0))],
        );
        assert_eq!(app.doc.guides.len(), 1);
        assert_eq!(app.doc.guides[0].axis, cprint_doc::GuideAxis::Horizontal);
        assert!(matches!(
            app.canvas_drag,
            Some(crate::canvas::CanvasDrag::Guide { .. })
        ));
        let coord = app.doc.guides[0].coord;

        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(456.0, 300.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.canvas_drag.is_none());
        assert_eq!(app.doc.guides.len(), 1);

        // Grab the line in the view and drop it back into the ruler: removed.
        let on_line = egui::pos2(456.0, 300.0);
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(on_line)]);
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: on_line,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(456.0, 80.0))],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(456.0, 80.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            app.doc.guides.is_empty(),
            "guide dropped into ruler must be removed"
        );
        assert!(coord.is_finite());
    }

    #[test]
    fn horizontal_guide_pull_is_recorded_for_undo() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;

        // +46 px: the tool column sits left of the canvas now.
        let press = egui::pos2(286.0, 300.0); // left ruler gutter
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(press)]);
        let undo0 = app.history.undo_len();
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        let release = egui::pos2(546.0, 300.0); // straight horizontal drag into paper
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(release)]);
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: release,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(app.doc.guides.len(), 1, "guide created and kept");
        assert_eq!(app.doc.guides[0].axis, cprint_doc::GuideAxis::Vertical);
        assert!(app.dirty, "creating a guide must mark the document dirty");
        assert_eq!(
            app.history.undo_len(),
            undo0 + 1,
            "creating a guide must be undoable"
        );
    }

    #[test]
    fn wheel_over_canvas_pans_without_zooming() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;

        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(600.0, 400.0))],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -4.0),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!((app.pan.y + 4.0).abs() < 1e-3, "pan.y = {}", app.pan.y);
        assert!(app.pan.x.abs() < 1e-3);
        assert_eq!(app.zoom, 1.0);

        app.pan = egui::Vec2::ZERO;
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(600.0, 400.0))],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-4.0, 0.0),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!((app.pan.x + 4.0).abs() < 1e-3, "pan.x = {}", app.pan.x);
    }

    #[test]
    fn wheel_over_side_panel_does_not_pan_canvas() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(100.0, 400.0))],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -4.0),
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(app.pan, egui::Vec2::ZERO);
    }

    #[test]
    fn headless_ui_frames_do_not_panic() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        for _ in 0..4 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(60));
        }
        assert!(!app.doc.objects.iter().any(|o| o.id == 0));

        // Exercise the editor and property panels with real objects.
        app.add_text();
        app.add_shape();
        app.select_all();
        for _ in 0..3 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(60));
        }
        assert_eq!(app.doc.objects.len(), 2);
        assert!(app.selection.len() == 2);
    }

    #[test]
    fn packed_roundtrip_matches_logical_layout() {
        use cprint_render::pack_raster;
        // 8×2 paper-local image: first row all ink, second row none.
        let bits = vec![0xFFu8, 0x00];
        let packed = pack_raster(&bits, 8, 2, 16, 4, 8);
        let logical = logical_gray_from_packed(&packed);
        assert_eq!(logical.width(), 16);
        assert_eq!(logical.height(), 2);
        // Content sits at the paper offset; the 180° rotation is undone.
        assert_eq!(logical.get_pixel(4, 0).0[0], 0);
        assert_eq!(logical.get_pixel(11, 0).0[0], 0);
        assert_eq!(logical.get_pixel(3, 0).0[0], 255);
        assert_eq!(logical.get_pixel(12, 0).0[0], 255);
        assert_eq!(logical.get_pixel(4, 1).0[0], 255);
    }

    #[test]
    fn profile_and_paper_switches_are_undoable() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let old_profile = app.profile.id.clone();
        let old_dpi = app.dpi();
        let old_paper = app.paper.id.clone();

        app.add_shape();
        let id = app.primary_selection().unwrap();
        let before = app.doc.object(id).unwrap().transform;

        let mut p = app.profile.clone();
        p.id = "test-300dpi".into();
        p.name = "300 dpi".into();
        p.head.dpi = 300.0;
        p.builtin = false;
        app.config.user_profiles.push(p);
        app.switch_profile("test-300dpi");
        assert!((app.dpi() - 300.0).abs() < 0.01);
        let scaled = app.doc.object(id).unwrap().transform;
        assert!((scaled.w - before.w * (300.0 / old_dpi)).abs() < 1.0);

        app.undo();
        assert_eq!(app.profile.id, old_profile);
        assert!((app.dpi() - old_dpi).abs() < 0.01);
        let restored = app.doc.object(id).unwrap().transform;
        assert!(
            (restored.w - before.w).abs() < 0.01,
            "geometry restored for old DPI"
        );

        app.switch_paper("paper-30");
        assert_eq!(app.paper.id, "paper-30");
        app.undo();
        assert_eq!(app.paper.id, old_paper);
    }

    #[test]
    fn canvas_height_change_anchors_the_paper_top() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;
        let old_h = app.doc.canvas_height_dots;
        app.set_canvas_height(old_h + 200);
        assert_eq!(app.doc.canvas_height_dots, old_h + 200);
        assert_eq!(app.pan.y, 100.0);

        let pan = app.pan;
        app.fit_pending = true;
        app.set_canvas_height(old_h + 400);
        assert_eq!(app.pan, pan, "refit paths keep their own viewport reset");
    }

    #[test]
    fn undo_redo_keeps_the_paper_top_anchored() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;
        let old_h = app.doc.canvas_height_dots;
        app.set_canvas_height(old_h + 200);
        app.record_edit(None);
        assert_eq!(app.pan.y, 100.0);

        app.undo();
        assert_eq!(app.doc.canvas_height_dots, old_h);
        assert_eq!(app.pan.y, 0.0, "undo restores the anchored top edge");
        app.redo();
        assert_eq!(app.doc.canvas_height_dots, old_h + 200);
        assert_eq!(app.pan.y, 100.0);
    }

    #[test]
    fn set_project_invalidates_stale_preview_and_inflight_renders() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.rendered_height_dots = 1234;
        app.rendered_generation = 7;
        app.render_generation = 7;
        app.queued_render = Some((app.doc.clone(), app.render_params()));
        app.set_project(Document::new(), None);
        assert_eq!(app.rendered_height_dots, 0);
        assert!(app.rendered.is_none());
        assert!(app.rendered_packed.is_none());
        assert!(app.original_tex.is_none());
        assert!(app.print_tex.is_none());
        assert!(app.queued_render.is_none());
        assert_eq!(app.rendered_generation, app.render_generation);
        assert!(app.render_generation > 7, "old responses must be rejected");
    }

    #[test]
    fn tab_toggles_without_focus_navigation() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        for expected in [ViewMode::Print, ViewMode::Original] {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 820.0),
                )),
                ..Default::default()
            };
            input.events.push(egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            <App as eframe::App>::raw_input_hook(&mut app, &ctx, &mut input);
            let _ = ctx.run(input, |ctx| app.tick(ctx));
            assert_eq!(app.mode, expected);
            assert!(!app.pending_tab_toggle);
        }
    }

    #[test]
    fn print_is_offered_while_disconnected_if_mac_is_known() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_shape();
        app.add_text();
        for _ in 0..20 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(50));
            if app.rendered_packed.is_some() && !app.render_dirty && !app.render_busy {
                break;
            }
        }
        app.printer_state = cprint_printer::PrinterState::Disconnected;
        app.last_mac = None;
        app.discovered.clear();
        assert!(
            app.preferred_mac().is_some(),
            "profile MAC rule is a fallback: profile={} rules={:?}",
            app.profile.id,
            app.profile.match_rules
        );
        assert!(app.can_request_print());
        assert!(!app.can_print_now());
    }

    #[test]
    fn paint_layer_is_a_full_page_pix_to_pix_surface() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let w = app.paper_width_dots();
        let h = app.doc.canvas_height_dots;
        app.add_paint_layer();
        assert_eq!(app.doc.objects.len(), 1);
        let obj = &app.doc.objects[0];
        assert!((obj.transform.w - w as f32).abs() < 0.5);
        assert!((obj.transform.h - h as f32).abs() < 0.5);
        match &obj.kind {
            cprint_doc::ObjectKind::PixToPix {
                asset_id,
                transparent,
                ..
            } => {
                let asset = app.doc.asset(*asset_id).expect("layer asset");
                assert_eq!((asset.width, asset.height), (w, h));
                assert!(*transparent, "the blank layer must not hide objects below");
            }
            other => panic!("expected PixToPix, got {other:?}"),
        }
        assert_eq!(app.primary_selection(), Some(obj.id));
        assert_eq!(
            app.tool,
            crate::state::DrawTool::Pencil,
            "the layer is immediately drawable"
        );
    }

    #[test]
    fn a_single_click_paints_one_point() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_paint_layer();
        // The headless viewport is 1280×820; with no pan/zoom the paper centre
        // is at the view centre, well inside the full-page layer.
        run_input_frame(&ctx, &mut app, Vec::new());
        app.fit_pending = false;
        app.zoom = 1.0;
        app.pan = egui::Vec2::ZERO;
        let at = egui::pos2(527.5, 443.0);
        run_input_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_input_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        let id = app.primary_selection().expect("layer stays selected");
        let cprint_doc::ObjectKind::PixToPix { paint, .. } = &app.doc.object(id).unwrap().kind
        else {
            panic!("expected the paint layer");
        };
        assert_eq!(paint.len(), 1, "a click must create one stroke");
        assert_eq!(paint[0].points.len(), 1, "a click is a one-point stroke");
    }

    #[test]
    fn project_change_clears_clipboard() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.clipboard_access = Box::new(FakeClipboard::available());
        app.add_shape();
        app.copy_selected();
        assert!(!app.clipboard.is_empty());
        assert!(app.clipboard_owned);
        app.set_project(Document::new(), None);
        assert!(app.clipboard.is_empty());
        assert!(!app.clipboard_owned);
    }

    #[test]
    fn image_renders_end_to_end() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let img = image::GrayImage::from_pixel(3, 3, image::Luma([0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        app.add_image_bytes(png, "dark.png".into());
        assert_eq!(app.doc.assets.len(), 1);
        for _ in 0..8 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
        }
        let rendered = app.rendered.as_ref().expect("render result");
        assert!(!rendered.packed.is_empty());
        assert!(app.rendered_packed.is_some());
        assert!(app.render_error.is_none());
    }

    fn sample_png() -> Vec<u8> {
        let img = image::GrayImage::from_pixel(3, 3, image::Luma([0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    #[derive(Default)]
    struct FakeClipboard {
        image: Option<crate::clipboard::ClipboardImage>,
        files: Vec<std::path::PathBuf>,
        text: Option<String>,
        available: bool,
    }

    impl FakeClipboard {
        fn available() -> Self {
            Self {
                available: true,
                ..Self::default()
            }
        }
    }

    impl crate::clipboard::ClipboardAccess for FakeClipboard {
        fn is_available(&self) -> bool {
            self.available
        }
        fn get_image(&mut self) -> Option<crate::clipboard::ClipboardImage> {
            self.image.take()
        }
        fn get_files(&mut self) -> Vec<std::path::PathBuf> {
            std::mem::take(&mut self.files)
        }
        fn get_text(&mut self) -> Option<String> {
            self.text.clone()
        }
        fn set_text(&mut self, text: &str) -> bool {
            if self.available {
                self.text = Some(text.to_owned());
                true
            } else {
                false
            }
        }
    }

    fn app_with_internal_clipboard(ctx: &egui::Context) -> App {
        use_temp_xdg();
        let mut app = App::new_with_ctx(ctx);
        app.clipboard_access = Box::new(FakeClipboard::available());
        app.add_shape();
        app.copy_selected();
        assert!(!app.clipboard.is_empty());
        app
    }

    fn fake_with_text(text: Option<&str>) -> FakeClipboard {
        FakeClipboard {
            text: text.map(str::to_owned),
            available: true,
            ..FakeClipboard::default()
        }
    }

    #[test]
    fn paste_undo_paste_renders_the_second_image_not_the_first() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let clipboard_image = |gray: u8, w: u32, h: u32| -> crate::clipboard::ClipboardImage {
            let mut bytes = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..(w * h) {
                bytes.extend_from_slice(&[gray, gray, gray, 255]);
            }
            crate::clipboard::ClipboardImage {
                width: w as usize,
                height: h as usize,
                bytes,
            }
        };

        // Paste a dark image, render it, then undo the paste.
        app.clipboard_access = Box::new(FakeClipboard {
            image: Some(clipboard_image(0, 2, 2)),
            available: true,
            ..FakeClipboard::default()
        });
        app.paste();
        let first_asset = app.doc.objects.last().unwrap().id;
        let first_asset_id = match &app.doc.objects.last().unwrap().kind {
            cprint_doc::ObjectKind::Image { asset_id, .. } => *asset_id,
            other => panic!("expected an image object, got {other:?}"),
        };
        for _ in 0..8 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(
            !app.rendered.as_ref().expect("render").packed.is_empty(),
            "the dark first image must produce ink"
        );
        app.undo();
        assert!(app.doc.objects.is_empty(), "undo removes the pasted object");

        // Paste a different (white, larger) image. Its geometry comes from
        // the fresh bytes; its pixels must too — regression: undo used to
        // roll next_asset_id back and the renderer's id-keyed cache served
        // the dark image's pixels at the new size.
        app.clipboard_access = Box::new(FakeClipboard {
            image: Some(clipboard_image(255, 4, 4)),
            available: true,
            ..FakeClipboard::default()
        });
        app.paste();
        let obj = app.doc.objects.last().expect("second paste adds an object");
        assert_ne!(obj.id, first_asset);
        match &obj.kind {
            cprint_doc::ObjectKind::Image { asset_id, .. } => {
                assert_ne!(
                    *asset_id, first_asset_id,
                    "new asset must not reuse the undone id"
                );
            }
            other => panic!("expected an image object, got {other:?}"),
        }
        for _ in 0..8 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
        }
        let rendered = app.rendered.as_ref().expect("render result");
        assert!(
            rendered.packed.is_empty(),
            "white second image must stay blank, got stale dark pixels"
        );
    }

    #[test]
    fn paste_pastes_internal_objects_while_the_marker_is_current() {
        let ctx = egui::Context::default();
        let mut app = app_with_internal_clipboard(&ctx);
        let before = app.doc.objects.len();
        app.paste();
        assert_eq!(app.doc.objects.len(), before + 1);
    }

    #[test]
    fn paste_does_not_resurrect_internal_objects_after_external_copy() {
        let ctx = egui::Context::default();
        let mut app = app_with_internal_clipboard(&ctx);
        let before = app.doc.objects.len();
        app.clipboard_access = Box::new(fake_with_text(Some("external text")));
        app.paste();
        assert_eq!(
            app.doc.objects.len(),
            before,
            "stale objects must not return"
        );
    }

    #[test]
    fn paste_does_not_resurrect_internal_objects_after_clipboard_clear() {
        let ctx = egui::Context::default();
        let mut app = app_with_internal_clipboard(&ctx);
        let before = app.doc.objects.len();
        app.clipboard_access = Box::new(fake_with_text(None));
        app.paste();
        assert_eq!(
            app.doc.objects.len(),
            before,
            "cleared clipboard is not a copy"
        );
    }

    #[test]
    fn paste_without_an_os_clipboard_keeps_the_best_effort_fallback() {
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.clipboard_access = Box::new(FakeClipboard::default());
        app.add_shape();
        app.copy_selected();
        assert!(!app.clipboard_owned);
        let before = app.doc.objects.len();
        app.paste();
        assert_eq!(app.doc.objects.len(), before + 1);
    }

    #[test]
    fn paste_from_files_inserts_image_without_consuming_internal_clipboard() {
        let ctx = egui::Context::default();
        let mut app = app_with_internal_clipboard(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.png");
        std::fs::write(&path, sample_png()).unwrap();
        let objects = app.doc.objects.len();
        let assets = app.doc.assets.len();
        let clipboard = app.clipboard.len();

        assert!(app.paste_from_files(&[path]));
        assert_eq!(app.doc.objects.len(), objects + 1);
        assert_eq!(app.doc.assets.len(), assets + 1);
        assert_eq!(app.clipboard.len(), clipboard);
    }

    #[test]
    fn paste_from_files_consumes_unreadable_and_non_image_files() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();

        let mut app = app_with_internal_clipboard(&ctx);
        let objects = app.doc.objects.len();
        let clipboard = app.clipboard.len();
        assert!(app.paste_from_files(&[dir.path().join("missing.png")]));
        assert_eq!(app.doc.objects.len(), objects);
        assert_eq!(app.clipboard.len(), clipboard);
        assert!(app
            .toasts
            .iter()
            .any(|t| t.text.contains("Не удалось прочитать файл") && t.error));

        let text = dir.path().join("note.txt");
        std::fs::write(&text, b"not an image").unwrap();
        assert!(app.paste_from_files(&[text]));
        assert_eq!(app.doc.objects.len(), objects);
        assert_eq!(app.clipboard.len(), clipboard);
        assert!(app
            .toasts
            .iter()
            .any(|t| t.text.contains("Не удалось распознать изображение")));
    }

    #[test]
    fn paste_from_files_with_multiple_paths_inserts_only_the_first() {
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.png");
        let second = dir.path().join("second.png");
        std::fs::write(&first, sample_png()).unwrap();
        std::fs::write(&second, sample_png()).unwrap();

        assert!(!app.paste_from_files(&[]));
        assert!(app.paste_from_files(&[first, second]));
        assert_eq!(app.doc.objects.len(), 1);
        assert_eq!(app.doc.assets.len(), 1);
        assert!(app
            .toasts
            .iter()
            .any(|t| t.text.contains("Вставлен первый файл")));

        let text_a = dir.path().join("a.txt");
        let text_b = dir.path().join("b.txt");
        std::fs::write(&text_a, b"not an image").unwrap();
        std::fs::write(&text_b, b"not an image").unwrap();
        app.toasts.clear();
        assert!(app.paste_from_files(&[text_a, text_b]));
        assert_eq!(app.doc.objects.len(), 1);
        assert!(!app
            .toasts
            .iter()
            .any(|t| t.text.contains("Вставлен первый файл")));
    }

    #[test]
    fn paste_event_is_consumed_only_outside_text_fields() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);

        ctx.input_mut(|input| input.events.push(egui::Event::Paste("ignored".into())));
        app.handle_paste_event(&ctx);
        assert!(!ctx.input(|input| input
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::Paste(_)))));

        ctx.memory_mut(|m| m.request_focus(egui::Id::new("field")));
        ctx.input_mut(|input| input.events.push(egui::Event::Paste("text".into())));
        app.handle_paste_event(&ctx);
        assert!(ctx.input(|input| input
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::Paste(_)))));
    }

    #[test]
    fn all_dialogs_render_without_panic() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_text();
        app.add_shape();
        run_frame(&ctx, &mut app);

        for tab in [
            crate::state::SettingsTab::General,
            crate::state::SettingsTab::Connection,
            crate::state::SettingsTab::Printer,
            crate::state::SettingsTab::Paper,
            crate::state::SettingsTab::Printing,
            crate::state::SettingsTab::Editor,
            crate::state::SettingsTab::Updates,
        ] {
            app.settings_tab = tab;
            app.dialog = Dialog::Settings;
            run_frame(&ctx, &mut app);
        }
        app.dialog = Dialog::Print;
        run_frame(&ctx, &mut app);
        app.open_calibration();
        for stage in crate::calibration::CalibrationStage::ALL {
            app.calibration.stage = stage;
            run_frame(&ctx, &mut app);
        }
        app.dialog = Dialog::About;
        run_frame(&ctx, &mut app);
        app.dialog = Dialog::None;
    }

    fn sample_update_info() -> crate::updater::UpdateInfo {
        use crate::updater::{ReleaseAsset, ReleaseVersion, UpdateInfo};
        UpdateInfo {
            version: ReleaseVersion::parse("v0.6.0+12").unwrap(),
            tag: "v0.6.0+12".into(),
            html_url: "https://github.com/pavelkvkv/catprint-studio/releases/tag/v0.6.0+12"
                .into(),
            notes: "Исправления и улучшения".into(),
            deb: ReleaseAsset {
                name: "catprint-studio_0.6.0-12_amd64.deb".into(),
                url: "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb".into(),
                size: Some(5 * 1024 * 1024),
            },
            sha256: ReleaseAsset {
                name: "catprint-studio_0.6.0-12_amd64.deb.sha256".into(),
                url: "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb.sha256".into(),
                size: Some(65),
            },
        }
    }

    fn deliver_update_check(
        app: &mut App,
        result: Result<Option<crate::updater::UpdateInfo>, String>,
    ) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.send(result).unwrap();
        app.update_check_rx = Some(rx);
        app.handle_update_events();
    }

    #[test]
    fn auto_update_check_pops_up_when_idle_and_waits_for_open_dialogs() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let info = sample_update_info();

        // An automatic check result opens the popup immediately if nothing
        // else is modal.
        app.dialog = Dialog::None;
        deliver_update_check(&mut app, Ok(Some(info.clone())));
        assert_eq!(app.update_stage, crate::state::UpdateStage::Available);
        assert_eq!(
            app.update_info.as_ref().map(|i| i.tag.as_str()),
            Some("v0.6.0+12")
        );
        assert_eq!(app.dialog, Dialog::Update);

        // With Settings open the popup is queued until Settings closes.
        app.dialog = Dialog::Settings;
        app.update_popup_pending = false;
        app.update_stage = crate::state::UpdateStage::Idle;
        app.update_info = None;
        deliver_update_check(&mut app, Ok(Some(info)));
        assert_eq!(app.dialog, Dialog::Settings);
        assert!(app.update_popup_pending);
        app.dialog = Dialog::None;
        app.reveal_update_popup_if_idle();
        assert_eq!(app.dialog, Dialog::Update);
    }

    #[test]
    fn skipping_a_version_is_persisted_and_respected_only_by_auto_checks() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let info = sample_update_info();

        deliver_update_check(&mut app, Ok(Some(info.clone())));
        assert_eq!(app.dialog, Dialog::Update);
        app.skip_update_version();
        assert_eq!(app.dialog, Dialog::None);
        assert_eq!(app.persisted.skipped_update.as_deref(), Some("v0.6.0+12"));
        let saved = std::fs::read_to_string(&app.state_path).unwrap();
        let reloaded: crate::state::PersistedState = serde_json::from_str(&saved).unwrap();
        assert_eq!(reloaded.skipped_update.as_deref(), Some("v0.6.0+12"));

        // An automatic check of the skipped release stays quiet.
        app.dialog = Dialog::None;
        app.update_info = None;
        app.update_stage = crate::state::UpdateStage::Idle;
        deliver_update_check(&mut app, Ok(Some(info.clone())));
        assert_eq!(app.dialog, Dialog::None);
        assert!(!app.update_popup_pending);
        assert_eq!(app.update_stage, crate::state::UpdateStage::Available);

        // An explicit manual check still shows the popup.
        app.dialog = Dialog::None;
        app.update_info = None;
        app.update_stage = crate::state::UpdateStage::Idle;
        app.update_check_manual = true;
        deliver_update_check(&mut app, Ok(Some(info)));
        assert_eq!(app.dialog, Dialog::Update);
    }

    #[test]
    fn update_check_errors_are_silent_for_auto_and_reported_for_manual() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);

        deliver_update_check(&mut app, Err("нет связи".into()));
        assert_eq!(app.update_check_error.as_deref(), Some("нет связи"));
        assert!(app.toasts.is_empty());

        app.update_check_manual = true;
        deliver_update_check(&mut app, Err("нет связи".into()));
        assert!(app
            .toasts
            .iter()
            .any(|toast| toast.error && toast.text.contains("Не удалось проверить")));
    }

    #[test]
    fn cancelling_while_the_download_finishes_removes_the_package_without_installing() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let deb = dir.path().join("catprint-studio_0.6.0-12_amd64.deb");
        std::fs::write(&deb, b"package").unwrap();

        app.update_info = Some(sample_update_info());
        app.update_stage = crate::state::UpdateStage::Downloading;
        app.update_cancel = Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        )));
        app.cancel_update_download();
        assert!(app.update_cancel_requested);

        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.send(crate::state::UpdateActionEvent::Downloaded(Ok(
            crate::updater::DownloadedPackage {
                path: deb.clone(),
                sha256: "0".repeat(64),
            },
        )))
        .unwrap();
        app.update_action_rx = Some(rx);
        app.handle_update_events();

        assert_eq!(app.update_stage, crate::state::UpdateStage::Available);
        assert!(app.update_downloaded.is_none());
        assert!(app.update_action_rx.is_none(), "install must not start");
        assert!(!deb.exists(), "the downloaded package must be removed");
        assert!(!app.update_cancel_requested);
    }

    #[test]
    fn update_install_is_refused_while_printing() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.update_info = Some(sample_update_info());
        app.print_progress = Some((0, 100));
        assert!(app.printing_in_progress());

        app.start_update_install();
        assert_eq!(app.update_stage, crate::state::UpdateStage::Idle);
        assert!(app.update_action_rx.is_none());
        assert!(app
            .toasts
            .iter()
            .any(|toast| toast.error && toast.text.contains("печати")));

        app.print_progress = None;
        assert!(!app.printing_in_progress());
    }

    #[test]
    fn update_dialog_and_settings_tab_render_in_every_stage() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.update_info = Some(sample_update_info());

        for stage in [
            crate::state::UpdateStage::Available,
            crate::state::UpdateStage::Downloading,
            crate::state::UpdateStage::Installing,
            crate::state::UpdateStage::Failed("pkexec отменён".into()),
        ] {
            app.update_stage = stage;
            app.dialog = Dialog::Update;
            run_frame(&ctx, &mut app);
            assert_eq!(app.dialog, Dialog::Update, "dialog stays open");
        }

        app.dialog = Dialog::Settings;
        app.settings_tab = crate::state::SettingsTab::Updates;
        for stage in [
            crate::state::UpdateStage::Idle,
            crate::state::UpdateStage::Checking,
            crate::state::UpdateStage::UpToDate,
            crate::state::UpdateStage::Available,
            crate::state::UpdateStage::Downloading,
            crate::state::UpdateStage::Installing,
            crate::state::UpdateStage::Failed("ошибка".into()),
        ] {
            app.update_stage = stage;
            run_frame(&ctx, &mut app);
        }
        app.update_popup_pending = false;
        app.dialog = Dialog::None;
    }

    #[test]
    fn old_state_file_without_update_fields_loads_defaults() {
        let state: crate::state::PersistedState = serde_json::from_str(
            r#"{"last_mac":"AA:BB:CC:DD:EE:FF","recent_files":["/tmp/a.cprint"],"window_size":[1000.0,700.0]}"#,
        )
        .unwrap();
        assert_eq!(state.last_mac.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(state.last_update_check, None);
        assert_eq!(state.skipped_update, None);
    }

    #[test]
    fn auto_check_schedule_is_disabled_by_the_settings_toggle() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.persisted.last_update_check = Some(crate::updater::now_unix_secs() - 8 * 86_400);

        // The real scheduler is compiled out under cfg(test); verify the
        // pure decision it uses with the app's persisted timestamp.
        assert!(crate::updater::check_due(
            app.config.config.update.auto_check,
            app.persisted.last_update_check,
            crate::updater::now_unix_secs(),
            app.config.config.update.check_interval_days,
        ));
        app.config.config.update.auto_check = false;
        assert!(!crate::updater::check_due(
            app.config.config.update.auto_check,
            app.persisted.last_update_check,
            crate::updater::now_unix_secs(),
            app.config.config.update.check_interval_days,
        ));
    }

    #[test]
    fn calibration_margins_override_the_paper_preset_and_persist() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.switch_paper("paper-30");
        assert_eq!(app.paper_width_dots(), 192);

        app.calibration = crate::calibration::CalibrationWizard {
            paper_width_mm: 30.0,
            left_mm: 3.0,
            right_mm: 3.0,
            safety_mm: 1.0,
            ..crate::calibration::CalibrationWizard::default()
        };
        let undo_before = app.history.undo_len();
        let dirty_before = app.dirty;
        app.apply_paper_calibration();
        assert_eq!(
            app.history.undo_len(),
            undo_before,
            "device calibration is not a document edit"
        );
        assert_eq!(
            app.dirty, dirty_before,
            "calibration does not dirty the project"
        );

        // Tape 30 mm minus 3/3 mm margins and a 1 mm safety inset leaves
        // 22 mm = 176 dots; the left edge moves to 13 mm from the head edge.
        assert_eq!(app.paper_width_dots(), 176);
        assert_eq!(app.paper_offset_dots(), 104);
        assert_eq!(app.render_params().paper_width_dots, 176);
        assert_eq!(app.render_params().paper_offset_dots, 104);
        let saved = app
            .config
            .user_profiles
            .iter()
            .find(|profile| profile.id == app.profile.id)
            .expect("calibration creates a user override");
        let paper = saved.calibration.paper("paper-30").expect("paper entry");
        assert!((paper.width_mm - 22.0).abs() < 0.001);
        // 192 preset dots at 203 dpi are 24.02 mm, not exactly 24 mm.
        assert!((paper.offset_mm - 13.0).abs() < 0.05);
        assert!((paper.left_mm - 3.0).abs() < 0.001);
        assert!((paper.right_mm - 3.0).abs() < 0.001);
        assert!((paper.safety_mm - 1.0).abs() < 0.001);
    }

    #[test]
    fn applying_margins_reanchors_inputs_and_requires_new_samples() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.switch_paper("paper-30");
        app.calibration = crate::calibration::CalibrationWizard {
            paper_width_mm: 30.0,
            left_mm: 3.0,
            right_mm: 3.0,
            safety_mm: 1.0,
            printed: [true, true, true],
            ..crate::calibration::CalibrationWizard::default()
        };
        app.apply_paper_calibration();
        // The frame and the stagger card belong to the old geometry.
        assert!(!app.calibration.printed[0]);
        assert!(!app.calibration.printed[2]);
        // The vertical feed ruler does not depend on the strip width.
        assert!(app.calibration.printed[1]);
        // The entered margins are stored verbatim and reappear after re-anchor.
        assert!((app.calibration.left_mm - 3.0).abs() < 0.001);
        assert!((app.calibration.right_mm - 3.0).abs() < 0.001);
        assert!((app.calibration.safety_mm - 1.0).abs() < 0.001);
        assert!(app.margins_mismatch_mm() <= 2.01);
        assert_eq!(app.paper_width_dots(), 176);
    }

    #[test]
    fn resetting_margins_reanchors_inputs_and_locks_apply() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.switch_paper("paper-30");
        let mut profile = app.profile.clone();
        profile
            .calibration
            .set_paper("paper-30", cprint_config::PaperCalibration::new(10.0, 28.0));
        app.profile = profile;
        assert_eq!(app.paper_width_dots(), 224);

        app.open_calibration();
        app.calibration.printed = [true, true, true];
        app.reset_paper_calibration();

        assert!(!app.calibration.printed[0]);
        assert!(!app.calibration.printed[2]);
        assert_eq!(app.paper_width_dots(), 192);
        // left/right are rebuilt for the preset frame (12 mm each side).
        assert!((app.calibration.left_mm - 3.0).abs() < 0.05);
        assert!(app.computed_paper_calibration().is_some());
    }

    #[test]
    fn calibration_wizard_reopens_with_the_measured_tape_width() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let mut profile = app.profile.clone();
        profile.calibration.set_paper(
            "paper-57",
            cprint_config::PaperCalibration::new(0.0, 48.0).with_paper_width(56.1),
        );
        app.profile = profile;
        app.open_calibration();
        assert!((app.calibration.paper_width_mm - 56.1).abs() < 0.001);
    }

    #[test]
    fn every_calibration_pattern_is_a_valid_printable_raster() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        for stage in crate::calibration::CalibrationStage::ALL {
            app.calibration.stage = stage;
            let raster = app.calibration_pattern().expect("pattern");
            assert_eq!(raster.width_dots(), app.head_width_dots());
            assert!(!raster.is_empty(), "{stage:?} must contain ink");
            cprint_printer::validate_raster(&raster, app.head_width_dots())
                .unwrap_or_else(|err| panic!("{stage:?}: {err}"));
            let corrected = app.calibrated_raster(&raster);
            cprint_printer::validate_raster(&corrected, app.head_width_dots())
                .unwrap_or_else(|err| panic!("{stage:?} corrected: {err}"));
        }
    }

    #[test]
    fn feed_calibration_stretches_the_raster_before_sending() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let logical = cprint_doc::PackedRaster::new(1, 4, vec![4, 3, 2, 1]).unwrap();
        app.profile.calibration.feed_scale = 1.25;
        let stretched = app.calibrated_raster(&logical);
        assert_eq!(stretched.height_rows, 5);
        assert_eq!(stretched.width_bytes, logical.width_bytes);
        assert_eq!(stretched.data, vec![4, 3, 2, 1, 1]);

        app.profile.calibration.feed_scale = 1.0;
        assert_eq!(app.calibrated_raster(&logical), logical);
    }

    #[test]
    fn stagger_calibration_is_saved_to_the_profile() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.calibration.stagger = cprint_config::StaggerPhase::OddHigher;
        app.apply_stagger();
        assert_eq!(
            app.profile.calibration.stagger,
            cprint_config::StaggerPhase::OddHigher
        );
        let saved = app
            .config
            .user_profiles
            .iter()
            .find(|profile| profile.id == app.profile.id)
            .expect("user override");
        assert_eq!(
            saved.calibration.stagger,
            cprint_config::StaggerPhase::OddHigher
        );
    }

    #[test]
    fn stagger_phase_changes_preview_without_rerendering_or_editing_print_bytes() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_shape();
        for _ in 0..8 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
        }
        let packed = app.rendered_packed.clone().expect("rendered raster");
        let render_generation = app.render_generation;
        let rendered_generation = app.rendered_generation;
        let revision = app.preview_texture_revision;
        assert_eq!(app.applied_stagger_preview, StaggerPreview::Off);

        app.profile.calibration.stagger = cprint_config::StaggerPhase::OddHigher;
        run_frame(&ctx, &mut app);

        assert_eq!(app.applied_stagger_preview, StaggerPreview::OddHigher);
        assert!(app.preview_texture_revision > revision);
        assert!(app.original_tex.is_some() && app.print_tex.is_some());
        assert_eq!(app.render_generation, render_generation);
        assert_eq!(app.rendered_generation, rendered_generation);
        assert_eq!(app.rendered_packed, Some(packed.clone()));

        let revision = app.preview_texture_revision;
        app.config.config.editor.show_stagger_preview = false;
        run_frame(&ctx, &mut app);
        assert_eq!(app.applied_stagger_preview, StaggerPreview::Off);
        assert!(app.preview_texture_revision > revision);
        assert_eq!(app.rendered_packed, Some(packed));
    }

    #[test]
    fn stale_render_signature_does_not_corrupt_stagger_preview() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_shape();
        for _ in 0..8 {
            run_frame(&ctx, &mut app);
            std::thread::sleep(Duration::from_millis(40));
        }
        let geometry = app
            .rendered_geometry
            .expect("geometry of the cached render");
        assert!(geometry.0 > 0 && geometry.2 > 0);

        app.profile.calibration.stagger = cprint_config::StaggerPhase::OddHigher;
        // A newer settings signature must not be paired with the older raster.
        app.last_render_sig = Some((768, 192, geometry.2, 960, 1.0f32.to_bits()));
        app.refresh_preview_textures(&ctx);

        assert_eq!(app.rendered_geometry, Some(geometry));
        assert!(app.original_tex.is_some() && app.print_tex.is_some());
    }

    #[test]
    fn stagger_preview_mode_respects_toggle_and_uncalibrated_phases() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        assert_eq!(app.stagger_preview_mode(), StaggerPreview::Off);

        app.profile.calibration.stagger = cprint_config::StaggerPhase::EvenHigher;
        assert_eq!(app.stagger_preview_mode(), StaggerPreview::EvenHigher);
        app.config.config.editor.show_stagger_preview = false;
        assert_eq!(app.stagger_preview_mode(), StaggerPreview::Off);
        app.config.config.editor.show_stagger_preview = true;

        for phase in [
            cprint_config::StaggerPhase::Unknown,
            cprint_config::StaggerPhase::None,
        ] {
            app.profile.calibration.stagger = phase;
            assert_eq!(app.stagger_preview_mode(), StaggerPreview::Off);
        }
    }

    #[test]
    fn repro_queued_snapshot_drops_change_in_response_frame() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.fit_pending = false;
        // Frame N-1: worker busy; newest snapshot queued = document BEFORE the edit.
        let old_h = app.doc.canvas_height_dots;
        let old_params = app.render_params();
        app.queued_render = Some((app.doc.clone(), old_params));
        app.render_busy = true;
        app.render_dirty = true;
        // Frame N: worker response arrives (poll_render clears busy), then an edit
        // is applied in the same frame via canvas::show / panels.
        app.render_busy = false;
        let new_h = app.set_canvas_height(old_h + 200);
        app.record_edit(None);
        let generation_before = app.render_generation;
        run_frame(&ctx, &mut app);
        assert!(
            app.render_generation > generation_before,
            "queued render dispatched"
        );
        assert!(
            !app.render_dirty,
            "dirty flag was cleared by the stale dispatch"
        );
        assert!(app.queued_render.is_none(), "no newer snapshot was queued");
        // Wait for the stale worker response and poll it.
        for _ in 0..100 {
            if !app.render_busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            run_frame(&ctx, &mut app);
        }
        run_frame(&ctx, &mut app);
        assert!(!app.render_busy, "worker finished");
        assert_eq!(app.rendered_generation, app.render_generation);
        assert!(!app.render_dirty, "no further render was scheduled");
        assert_eq!(
            app.rendered_height_dots, new_h,
            "raster must reflect the same-frame edit"
        );
    }

    #[test]
    fn add_code_creates_a_selected_square_object_with_valid_bytes() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let before = app.doc.objects.len();
        app.add_code();
        assert_eq!(app.doc.objects.len(), before + 1);
        let id = app.primary_selection().expect("new code is selected");
        let obj = app.doc.object(id).expect("code object exists");
        assert!((obj.transform.w - obj.transform.h).abs() < 0.01);
        let ObjectKind::Code(code) = &obj.kind else {
            panic!("expected a code object");
        };
        assert!(!code.bytes.is_empty());
        assert!(code.resolve().is_ok());
        assert!((1..=8).contains(&code.module_dots));
    }

    #[test]
    fn unlocked_code_modules_stretch_bounds_by_axis() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_code();
        let id = app.primary_selection().unwrap();
        let (cols, rows) = if let ObjectKind::Code(code) = &mut app.doc.object_mut(id).unwrap().kind
        {
            code.lock_aspect = false;
            code.module_dots = 5;
            code.module_dots_y = Some(2);
            code.quiet_zone_modules = 1;
            let grid = crate::util::code_grid(code, &code.bytes).unwrap();
            (grid.cols, grid.rows)
        } else {
            panic!("expected a code object");
        };
        app.sync_code_bounds(id);
        let obj = app.doc.object(id).unwrap();
        assert!((obj.transform.w - ((cols + 2) * 5) as f32).abs() < 0.01);
        assert!((obj.transform.h - ((rows + 2) * 2) as f32).abs() < 0.01);
        assert!((obj.transform.w - obj.transform.h).abs() > 0.01);
    }

    #[test]
    fn switching_symbology_resyncs_the_square_bounds() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_code();
        let id = app.primary_selection().unwrap();
        let modules = if let ObjectKind::Code(code) = &mut app.doc.object_mut(id).unwrap().kind {
            code.module_dots = 3;
            code.module_dots_y = None;
            code.symbology = cprint_doc::CodeSymbology::MicroQr;
            code.micro_qr_version = cprint_doc::MicroQrVersion::M3;
            code.qr_ec_level = cprint_doc::QrEcLevel::L;
            let grid = crate::util::code_grid(code, &code.bytes).unwrap();
            grid.cols
        } else {
            panic!("expected a code object");
        };
        app.sync_code_bounds(id);
        let obj = app.doc.object(id).unwrap();
        assert!((obj.transform.w - obj.transform.h).abs() < 0.01);
        // (modules + 2 quiet modules) × 3 dots.
        assert!((obj.transform.w - (modules + 2) as f32 * 3.0).abs() < 0.01);
    }

    #[test]
    fn switching_to_rectangular_data_matrix_resyncs_non_square_bounds() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_code();
        let id = app.primary_selection().unwrap();
        if let ObjectKind::Code(code) = &mut app.doc.object_mut(id).unwrap().kind {
            code.module_dots = 3;
            code.module_dots_y = None;
            code.data_matrix_symbol = cprint_doc::DataMatrixSymbol::Rect8x18;
        }
        app.sync_code_bounds(id);
        let obj = app.doc.object(id).unwrap();
        // 18×8 modules + two quiet modules × three dots = 60×30 dots.
        assert!((obj.transform.w - 60.0).abs() < 0.01);
        assert!((obj.transform.h - 30.0).abs() < 0.01);
    }

    #[test]
    fn pdf417_symbologies_resync_non_square_bounds() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        for (symbology, expected) in [
            (cprint_doc::CodeSymbology::Pdf417, (366.0, 33.0)),
            (cprint_doc::CodeSymbology::MicroPdf417, (120.0, 90.0)),
        ] {
            app.add_code();
            let id = app.primary_selection().unwrap();
            if let ObjectKind::Code(code) = &mut app.doc.object_mut(id).unwrap().kind {
                code.module_dots = 3;
                code.module_dots_y = None;
                code.symbology = symbology;
            }
            app.sync_code_bounds(id);
            let obj = app.doc.object(id).unwrap();
            assert!((obj.transform.w - expected.0).abs() < 0.01, "{symbology:?}");
            assert!((obj.transform.h - expected.1).abs() < 0.01, "{symbology:?}");
        }
    }

    #[test]
    fn a_code_may_be_taller_than_the_sheet_and_drive_canvas_growth() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        app.add_code();
        let id = app.primary_selection().unwrap();
        app.doc.canvas_height_dots = 256;
        if let ObjectKind::Code(code) = &mut app.doc.object_mut(id).unwrap().kind {
            code.module_dots = 40;
        }
        app.sync_code_bounds(id);
        let obj = app.doc.object(id).unwrap();
        assert!((obj.transform.w - 560.0).abs() < 0.01);
        assert!((obj.transform.h - 560.0).abs() < 0.01);

        crate::panels::grow_canvas_to_objects(&mut app);
        assert!(
            app.doc.canvas_height_dots >= 600,
            "the canvas must be able to grow to hold the code"
        );
    }

    #[test]
    fn paper_fit_buttons_warn_on_empty_sheet() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);
        let height = app.doc.canvas_height_dots;

        crate::panels::fit_objects_into_area(&mut app);
        crate::panels::grow_canvas_to_objects(&mut app);
        crate::panels::shrink_canvas_to_objects(&mut app);

        assert_eq!(app.doc.canvas_height_dots, height);
        assert!(app.toasts.iter().all(|t| t.error));
        assert!(app.toasts.iter().all(|t| t.text.contains("Лист пуст")));
    }

    #[test]
    fn canvas_grows_and_shrinks_to_the_object_span() {
        use_temp_xdg();
        let ctx = egui::Context::default();
        let mut app = App::new_with_ctx(&ctx);

        app.set_canvas_height(80);
        app.add_code();
        let id = app.primary_selection().unwrap();
        app.doc.object_mut(id).unwrap().transform.y = 90.0;
        crate::panels::grow_canvas_to_objects(&mut app);
        assert!(app.doc.canvas_height_dots > 80);
        assert!(app.doc.object(id).unwrap().transform.y >= 0.0);

        app.set_canvas_height(960);
        app.doc.object_mut(id).unwrap().transform.y = 500.0;
        crate::panels::shrink_canvas_to_objects(&mut app);
        assert!(app.doc.canvas_height_dots < 960);
        let margin = crate::util::mm_to_dots(2.0, app.dpi());
        assert!((app.doc.object(id).unwrap().transform.y - margin).abs() < 1.5);
    }

    #[test]
    fn clamp_rect_to_paper_pins_inside_and_handles_oversize() {
        assert_eq!(
            clamp_rect_to_paper(10.0, 20.0, 30.0, 40.0, 100.0, 100.0),
            (10.0, 20.0)
        );
        assert_eq!(
            clamp_rect_to_paper(-5.0, -10.0, 30.0, 40.0, 100.0, 100.0),
            (0.0, 0.0)
        );
        assert_eq!(
            clamp_rect_to_paper(90.0, 90.0, 30.0, 40.0, 100.0, 100.0),
            (70.0, 60.0)
        );
        assert_eq!(
            clamp_rect_to_paper(50.0, 50.0, 100.0, 120.0, 100.0, 100.0),
            (0.0, 0.0)
        );
        assert_eq!(
            clamp_rect_to_paper(50.0, 50.0, 150.0, 100.0, 100.0, 100.0),
            (0.0, 0.0)
        );
    }
}
