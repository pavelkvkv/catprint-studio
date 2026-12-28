//! Modal dialogs: print, settings, unsaved changes, crash recovery, about.

use cprint_config::{BatteryLevel, StaggerPhase};
use cprint_render::RenderWarning;
use egui::{Color32, RichText};

use crate::calibration::CalibrationStage;
use crate::icons;
use crate::state::{App, Dialog, SettingsTab, UpdateStage};
use crate::updater;
use crate::util;

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.show_help {
        help_window(app, ctx);
    }
    match app.dialog {
        Dialog::Print => print_dialog(app, ctx),
        Dialog::Settings => settings_dialog(app, ctx),
        Dialog::Calibration => calibration_dialog(app, ctx),
        Dialog::ConfirmDiscard => confirm_dialog(app, ctx, false),
        Dialog::ConfirmQuit => confirm_dialog(app, ctx, true),
        Dialog::About => about_dialog(app, ctx),
        Dialog::Update => update_dialog(app, ctx),
        Dialog::None => {}
    }
}

/// "Мышь и клавиши" help window; content taken verbatim from the removed
/// tools tab of the left panel.
fn help_window(app: &mut App, ctx: &egui::Context) {
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.show_help = false;
        return;
    }
    egui::Window::new("Мышь и клавиши")
        .open(&mut app.show_help)
        .resizable(true)
        .default_width(460.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(520.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("Мышь").strong());
                    ui.label("• ручки — изменение размера; Shift — сохранить пропорции");
                    ui.label("• верхняя ручка — поворот; Shift — шаг 15°");
                    ui.label("• Ctrl при перемещении — только по одной оси");
                    ui.label("• Alt — временно отключить привязки");
                    ui.label("• СКМ / Space+ЛКМ — панорама; колесо — панорама по X/Y (Shift — по X)");
                    ui.label("• Ctrl+колесо — зум вокруг курсора");
                    ui.separator();
                    ui.label(RichText::new("Клавиши").strong());
                    ui.label("• V/H/B/N/E/Z — инструменты: Выбор, Рука, Карандаш, Пиксель, Ластик, Масштаб");
                    ui.label("• T/U/Q/I — добавить текст, фигуру, код, картинку; Ctrl+Shift+N — слой для рисования");
                    ui.label("• P / Tab — Оригинал ↔ Печать; Ctrl+0 — Вписать; Ctrl+1 — 100%");
                    ui.label("• «+»/«−» — зум; стрелки — перемещение (Shift — шаг 1 мм)");
                    ui.label("• Delete/Backspace — удалить; F2 — переименовать; Ctrl+L — панель объектов");
                });
        });
}

// ======================================================================
// Print dialog
// ======================================================================
/// Coloured-dot printer status, same rendering as the top-bar indicator.
fn printer_status_row(app: &App, ui: &mut egui::Ui) {
    let (state_text, state_color) = match app.printer_state {
        cprint_printer::PrinterState::Disconnected => ("не подключён", icons::MUTED),
        cprint_printer::PrinterState::Connecting => ("подключение…", icons::WARN),
        cprint_printer::PrinterState::Ready => ("готов", icons::OK),
        cprint_printer::PrinterState::Printing => ("печать…", Color32::from_rgb(110, 170, 255)),
        cprint_printer::PrinterState::Error => ("ошибка", icons::ERR),
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        icons::ph::DOT,
        0.0,
        egui::TextFormat {
            color: state_color,
            ..Default::default()
        },
    );
    job.append(" ", 0.0, Default::default());
    job.append(state_text, 0.0, Default::default());
    ui.horizontal(|ui| {
        ui.label(job);
        if let Some(soc) = app.battery_soc() {
            ui.label(format!("батарея ~{soc:.0}%"));
        }
        if let Some(t) = app.temperature {
            ui.label(format!("головка {t:.0} °C"));
        }
    });
}

fn print_dialog(app: &mut App, ctx: &egui::Context) {
    let mut close = false;
    let mut open = true;
    let default_pos = ctx.screen_rect().center() - egui::vec2(190.0, 260.0);
    egui::Window::new("Печать")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_width(380.0)
        .default_pos(default_pos)
        .show(ctx, |ui| {
            let preview = util::print_preview(
                app.rendered_geometry,
                app.rendered_height_dots,
                app.head_width_dots(),
                app.paper_width_dots(),
                app.paper_offset_dots(),
                app.doc.canvas_height_dots,
            );
            if let (Some(tex), Some((display, uv, scroll))) = (&app.print_tex, preview) {
                let image =
                    egui::Image::new(egui::load::SizedTexture::new(tex.id(), display)).uv(uv);
                if scroll {
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(image);
                        });
                } else {
                    ui.add(image);
                }
            } else if app.rendered.is_some() {
                ui.label("Предпросмотр обновляется…");
            } else {
                ui.label("Предпросмотр ещё не готов…");
            }
            ui.add_space(4.0);
            ui.label(format!(
                "{} × {} px · печать {:.1} мм шириной · лента ≈ {:.1} см",
                app.head_width_dots(),
                app.doc.canvas_height_dots,
                app.paper_width_mm(),
                util::tape_length_mm(
                    app.doc.canvas_height_dots + app.config.config.print.feed_lines,
                    app.dpi()
                ) / 10.0
            ));

            ui.separator();
            ui.label(RichText::new("Принтер").strong());
            printer_status_row(app, ui);
            ui.separator();
            let mut warnings: Vec<String> = Vec::new();
            if let Some(rendered) = &app.rendered {
                for w in &rendered.warnings {
                    if !matches!(w, RenderWarning::ObjectClipped { .. }) {
                        warnings.push(format_warning(w));
                    }
                }
            }
            if matches!(app.battery_level(), BatteryLevel::Critical) {
                warnings.push("Критически низкий заряд батареи — печать может прерваться".into());
            }
            if app.temperature.map(|t| t > 60.0).unwrap_or(false) {
                warnings.push("Головка горячая (>60 °C), подождите".into());
            }
            let outside = app.doc.objects_outside(
                app.paper_width_dots() as f32,
                app.doc.canvas_height_dots as f32,
            );
            if !outside.is_empty() {
                let names: Vec<String> = outside
                    .iter()
                    .filter_map(|id| app.doc.object(*id))
                    .map(|o| app.doc.display_name(o))
                    .collect();
                warnings.push(format!("Будет обрезано: {}", names.join(", ")));
            }
            if warnings.is_empty() {
                ui.colored_label(icons::OK, "Предупреждений нет");
            } else {
                for w in &warnings {
                    ui.horizontal(|ui| {
                        ui.colored_label(icons::WARN, RichText::new(icons::ph::WARNING).size(16.0));
                        ui.colored_label(icons::WARN, w);
                    });
                }
            }
            // A long empty tail wastes tape; offer the same one-click fit as
            // the Paper tab instead of making the user guess the length. Use
            // every visible object (locked ones are printed too), not only
            // the movable ones the fit command can shift.
            let printed_bottom = app
                .doc
                .objects
                .iter()
                .filter(|obj| obj.visible)
                .map(|obj| obj.transform.rotated_bounds().3)
                .fold(f32::NEG_INFINITY, f32::max);
            if printed_bottom.is_finite() {
                let bottom = printed_bottom.ceil().max(0.0) as u32;
                let tail = app.doc.canvas_height_dots.saturating_sub(bottom);
                let tail_mm = util::dots_to_mm(tail as f32, app.dpi());
                if tail_mm >= 20.0 {
                    ui.colored_label(
                        Color32::from_rgb(255, 196, 70),
                        format!("Пустой хвост ленты ≈ {:.1} см", tail_mm / 10.0),
                    );
                    if ui.button("Подогнать длину под содержимое").clicked()
                    {
                        crate::panels::shrink_canvas_to_objects(app);
                    }
                }
            }

            ui.separator();
            if let Some((sent, total)) = app.print_progress {
                let frac = if total > 0 {
                    sent as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                let design_rows = if app.print_design_rows > 0 {
                    app.print_design_rows
                } else {
                    app.doc.canvas_height_dots
                };
                let sent_design = util::progress_design_rows(design_rows, sent, total);
                ui.label(format!(
                    "{sent} / {total} строк · {:.1} см",
                    util::tape_length_mm(sent_design, app.dpi()) / 10.0
                ));
                if app.print_cancellable && ui.button("Отменить печать").clicked() {
                    app.cancel_print();
                }
                if ui.button("Закрыть").clicked() {
                    close = true;
                }
            } else {
                let connecting =
                    matches!(app.printer_state, cprint_printer::PrinterState::Connecting);
                // While connecting the job is queued: request_print() arms
                // pending_print and re-sends as soon as the printer is Ready.
                let can_print = matches!(
                    app.printer_state,
                    cprint_printer::PrinterState::Ready | cprint_printer::PrinterState::Connecting
                ) && app.rendered_packed.is_some();
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(
                            can_print,
                            egui::Button::new(RichText::new("Печатать").strong()),
                        )
                        .clicked()
                    {
                        app.request_print();
                    }
                    if connecting {
                        ui.spinner();
                        ui.label(
                            RichText::new(
                                "Ждём подключения — задание будет отправлено автоматически",
                            )
                            .small()
                            .weak(),
                        );
                    } else if !matches!(app.printer_state, cprint_printer::PrinterState::Ready) {
                        ui.label(
                            RichText::new("принтер не подключён — нажмите «Подключить»")
                                .small()
                                .weak(),
                        );
                        if app.preferred_mac().is_some() && ui.small_button("Подключить").clicked()
                        {
                            app.connect_last();
                        }
                    }
                });
                if app.pending_print {
                    ui.label(
                        RichText::new("Задание в очереди: отправится после подключения принтера")
                            .small()
                            .weak(),
                    );
                }
            }
            if let Some(summary) = &app.last_job_summary {
                ui.separator();
                ui.colored_label(Color32::from_rgb(110, 210, 120), summary);
                if ui.button("Печатать ещё раз").clicked() {
                    app.request_print();
                }
            }
        });
    if close || !open {
        app.dialog = Dialog::None;
    }
}

// ======================================================================
// Calibration wizard
// ======================================================================
fn calibration_dialog(app: &mut App, ctx: &egui::Context) {
    // A profile/paper auto-switch while the dialog is open invalidates the
    // measurements; restart from the new effective geometry.
    if app.calibration.profile_id != app.profile.id || app.calibration.paper_id != app.paper.id {
        app.calibration = crate::calibration::CalibrationWizard::from_app(app);
        app.calibration_tex = None;
    }
    let mut open = true;
    egui::Window::new("Калибровка принтера")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .default_pos(ctx.screen_rect().center() - egui::vec2(280.0, 260.0))
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&app.profile.name).strong());
                ui.label(
                    RichText::new(format!("бумага: {}", app.paper.name))
                        .small()
                        .weak(),
                );
            });
            let mut stage_changed = false;
            ui.horizontal_wrapped(|ui| {
                for stage in CalibrationStage::ALL {
                    if ui
                        .selectable_value(&mut app.calibration.stage, stage, stage.label())
                        .changed()
                    {
                        stage_changed = true;
                    }
                }
            });
            if stage_changed {
                app.calibration_tex = None;
            }
            ui.separator();
            match app.calibration.stage {
                CalibrationStage::Margins => calibration_margins(app, ui),
                CalibrationStage::Feed => calibration_feed(app, ui),
                CalibrationStage::Stagger => calibration_stagger(app, ui),
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Закрыть").clicked() {
                    app.dialog = Dialog::None;
                }
            });
        });
    if !open {
        app.dialog = Dialog::None;
    }
}

fn calibration_print_controls(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let busy = app.print_progress.is_some();
        if ui
            .add_enabled(!busy, egui::Button::new("Напечатать образец"))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            app.start_calibration_print(&ctx);
        }
        if busy {
            if let Some((sent, total)) = app.print_progress {
                let fraction = if total > 0 {
                    sent as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(180.0)
                        .show_percentage(),
                );
                if app.print_cancellable && ui.small_button("Отменить").clicked() {
                    app.cancel_print();
                }
            }
        } else if !matches!(app.printer_state, cprint_printer::PrinterState::Ready) {
            ui.label(
                RichText::new("принтер не подключён")
                    .small()
                    .color(Color32::from_rgb(255, 196, 70)),
            );
            if app.preferred_mac().is_some() && ui.small_button("Подключить").clicked() {
                app.connect_last();
            }
        }
    });
    if let Some(texture) = &app.calibration_tex {
        let size = texture.size_vec2();
        let scale = (420.0 / size.x.max(1.0))
            .min(200.0 / size.y.max(1.0))
            .min(2.0);
        let display = egui::vec2((size.x * scale).max(40.0), (size.y * scale).max(20.0));
        ui.add(egui::Image::new(egui::load::SizedTexture::new(
            texture.id(),
            display,
        )));
    }
}

fn calibration_margins(app: &mut App, ui: &mut egui::Ui) {
    ui.label(
        "Образец — рамка по краям текущей печатаемой области с миллиметровой шкалой. \
         Измерьте линейкой ширину ленты и белые поля от краёв ленты до внешней рамки. \
         Если лента входит в головку каждый раз по-разному, увеличьте безопасный \
         отступ на величину разброса.",
    );
    calibration_print_controls(app, ui);
    ui.separator();
    egui::Grid::new("calibration_margins_grid")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            ui.label("Ширина ленты, мм:");
            ui.add(
                util::number_drag(&mut app.calibration.paper_width_mm)
                    .speed(0.1)
                    .range(5.0..=120.0)
                    .max_decimals(2),
            );
            ui.end_row();
            ui.label("Поле слева, мм:");
            ui.add(
                util::number_drag(&mut app.calibration.left_mm)
                    .speed(0.1)
                    .range(0.0..=60.0)
                    .max_decimals(2),
            );
            ui.end_row();
            ui.label("Поле справа, мм:");
            ui.add(
                util::number_drag(&mut app.calibration.right_mm)
                    .speed(0.1)
                    .range(0.0..=60.0)
                    .max_decimals(2),
            );
            ui.end_row();
            ui.label("Безопасный отступ, мм:");
            ui.add(
                util::number_drag(&mut app.calibration.safety_mm)
                    .speed(0.1)
                    .range(0.0..=10.0)
                    .max_decimals(2),
            )
            .on_hover_text("Пустая полоса, оставляемая с каждого края новой области печати");
            ui.end_row();
        });

    let mismatch = app.margins_mismatch_mm();
    if mismatch > 2.0 {
        ui.colored_label(
            Color32::from_rgb(255, 196, 70),
            format!(
                "! Замеры расходятся с шириной ленты на {mismatch:.1} мм — проверьте, \
                 что поля измерены до внешнего края рамки"
            ),
        );
    }

    match app.computed_paper_calibration() {
        Some(calibration) => {
            let dpm = app.dots_per_mm();
            ui.label(format!(
                "Новая область: {:.1} мм ({} точек), смещение {:.1} мм ({} точек)",
                calibration.width_mm,
                (calibration.width_mm * dpm).round() as u32,
                calibration.offset_mm,
                (calibration.offset_mm * dpm).round() as u32,
            ));
            let printed = app.calibration.printed_current_stage();
            if !printed {
                ui.label(
                    RichText::new("Сначала напечатайте образец — иначе ширина не проверена.")
                        .small()
                        .weak(),
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(printed, egui::Button::new("Применить поля"))
                    .clicked()
                {
                    app.apply_paper_calibration();
                }
                let calibrated = app.profile.calibration.paper(&app.paper.id).is_some();
                if calibrated && ui.button("Сбросить калибровку полей").clicked()
                {
                    app.reset_paper_calibration();
                }
            });
        }
        None => {
            ui.colored_label(
                Color32::from_rgb(255, 196, 70),
                "Проверьте замеры: поля не помещаются в ширину ленты",
            );
        }
    }
}

fn calibration_feed(app: &mut App, ui: &mut egui::Ui) {
    ui.label(format!(
        "Образец — вертикальная линейка {:.0} мм. Измерьте расстояние между серединами \
         двух жирных полос и введите его. Образец всегда печатается без поправки подачи.",
        cprint_config::FEED_TEST_LENGTH_MM
    ));
    calibration_print_controls(app, ui);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Измерено между полосами, мм:");
        ui.add(
            util::number_drag(&mut app.calibration.measured_feed_mm)
                .speed(0.1)
                .range(50.0..=150.0)
                .max_decimals(2),
        );
    });
    match cprint_config::feed_scale_from_measurement(
        cprint_config::FEED_TEST_LENGTH_MM,
        app.calibration.measured_feed_mm,
    ) {
        Some(scale) => {
            ui.label(format!(
                "Поправка подачи: {:+.2} % строк (коэффициент {:.4})",
                (scale - 1.0) * 100.0,
                scale
            ));
            let printed = app.calibration.printed_current_stage();
            if !printed {
                ui.label(
                    RichText::new("Сначала напечатайте линейку и измерьте её.")
                        .small()
                        .weak(),
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(printed, egui::Button::new("Применить поправку"))
                    .clicked()
                {
                    app.apply_feed_calibration();
                }
                let saved = app.profile.calibration.feed_scale();
                if (saved - 1.0).abs() > 1e-4 && ui.button("Сбросить поправку").clicked()
                {
                    app.reset_feed_calibration();
                }
            });
        }
        None => {
            ui.colored_label(
                Color32::from_rgb(255, 196, 70),
                "Длина вне допустимого диапазона — проверьте измерение",
            );
        }
    }
    let saved = app.profile.calibration.feed_scale();
    ui.label(
        RichText::new(format!(
            "Сохранено: {:+.2} % (строк ×{:.4})",
            (saved - 1.0) * 100.0,
            saved
        ))
        .small()
        .weak(),
    );
}

fn calibration_stagger(app: &mut App, ui: &mut egui::Ui) {
    ui.label(
        "Головка печатает чётные и нечётные столбцы с вертикальным смещением в половину \
         точки: вертикальная линия остаётся ровной, горизонтальная становится волнистой. \
         Каждая линия образца состоит только из одной чётности столбцов, поэтому она \
         остаётся прямой. В верхней паре сверху идут нечётные столбцы (1,3,5…), в \
         нижней — чётные (2,4,6…).",
    );
    calibration_print_controls(app, ui);
    ui.separator();
    ui.label(
        "Рассмотрите отпечаток под лупой или на макрофотографии и сравните зазоры между \
         линиями в парах. Выберите ту группу столбцов, которая на отпечатке расположена \
         выше; если зазоры одинаковые — смещения нет.",
    );
    ui.radio_value(
        &mut app.calibration.stagger,
        StaggerPhase::None,
        "Зазоры одинаковые — смещения нет",
    );
    ui.radio_value(
        &mut app.calibration.stagger,
        StaggerPhase::OddHigher,
        "Нечётные столбцы (1,3,5…) выше",
    );
    ui.radio_value(
        &mut app.calibration.stagger,
        StaggerPhase::EvenHigher,
        "Чётные столбцы (2,4,6…) выше",
    );
    let printed = app.calibration.printed_current_stage();
    if !printed {
        ui.label(RichText::new("Сначала напечатайте образец.").small().weak());
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(printed, egui::Button::new("Сохранить смещение"))
            .clicked()
        {
            app.apply_stagger();
        }
        if app.profile.calibration.stagger != StaggerPhase::Unknown
            && ui.button("Сбросить").clicked()
        {
            app.reset_stagger();
        }
    });
    ui.label(
        RichText::new(format!(
            "Сохранено: {}",
            match app.profile.calibration.stagger {
                StaggerPhase::Unknown => "не определено",
                StaggerPhase::None => "смещения нет",
                StaggerPhase::OddHigher => "нечётные столбцы выше",
                StaggerPhase::EvenHigher => "чётные столбцы выше",
            }
        ))
        .small()
        .weak(),
    );
    ui.label(
        RichText::new(
            "Фаза сохраняется в профиле и учитывается в предпросмотре. На экспорт \
             PNG/.bin и печать она не влияет: туда уходят номинальные точки.",
        )
        .small()
        .weak(),
    );
}

fn format_warning(w: &RenderWarning) -> String {
    match w {
        RenderWarning::ObjectClipped { name, .. } => {
            format!("Объект «{name}» выходит за область бумаги и будет обрезан")
        }
        RenderWarning::FontMissing { family, fallback } => {
            format!("Шрифт «{family}» не найден — используется «{fallback}»")
        }
        RenderWarning::StrongUpscale { factor, .. } => {
            format!("Сильный апскейл изображения (×{factor:.1}) — возможна потеря деталей")
        }
        RenderWarning::DenseInk { fraction } => format!(
            "Очень тёмная область ({:.0}% заполнения) — риск перегрева головки",
            fraction * 100.0
        ),
        RenderWarning::CodeInvalid { name, .. } => {
            format!("Код «{name}» не печатается: данные или размер не подходят")
        }
        RenderWarning::EmptyCanvas => "Холст пуст — печатать нечего".into(),
        RenderWarning::OutputModeUnsupported { mode } => {
            format!("Режим вывода «{mode}» не поддерживается прошивкой — будет BW")
        }
    }
}

// ======================================================================
// Settings
// ======================================================================
const SETTINGS_SECTIONS: [(SettingsTab, &str); 7] = [
    (SettingsTab::General, "Общие"),
    (SettingsTab::Connection, "Подключение"),
    (SettingsTab::Printer, "Принтер"),
    (SettingsTab::Paper, "Бумага"),
    (SettingsTab::Printing, "Печать"),
    (SettingsTab::Editor, "Редактор"),
    (SettingsTab::Updates, "Обновления"),
];

fn settings_dialog(app: &mut App, ctx: &egui::Context) {
    let mut open = true;
    let mut close = false;
    let size = egui::vec2(760.0, 560.0);
    let pos = (ctx.screen_rect().center() - size / 2.0).max(egui::Pos2::ZERO);
    egui::Window::new("Настройки")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_rect(egui::Rect::from_min_size(pos, size))
        .fixed_size(size)
        .show(ctx, |ui| {
            // `fixed_size` alone does not raise the minimum size of the inner
            // content area, so the window would shrink to the content height.
            // Both columns get explicit rects: a horizontal layout alone gives
            // the scroll area no bound, and long rows spill over each other.
            ui.set_min_size(egui::vec2(740.0, 480.0));
            let full = ui.available_size();
            let content_h = (full.y - 36.0).max(120.0);
            let list_w = 150.0;
            let content_w = (full.x - list_w - 24.0).max(200.0);
            ui.horizontal_top(|ui| {
                // Left column: vertical section list.
                ui.allocate_ui_with_layout(
                    egui::vec2(list_w, content_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        for (tab, label) in SETTINGS_SECTIONS {
                            let selected = app.settings_tab == tab;
                            let button = egui::Button::selectable(selected, label)
                                .min_size(egui::vec2(list_w, 28.0));
                            if ui.add(button).clicked() {
                                app.settings_tab = tab;
                            }
                        }
                    },
                );
                ui.separator();
                // Right column: scrollable content of the chosen section.
                ui.allocate_ui_with_layout(
                    egui::vec2(content_w, content_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("settings_content")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(content_w - 16.0);
                                match app.settings_tab {
                                    SettingsTab::General => general_tab(app, ui),
                                    SettingsTab::Connection => connection_tab(app, ui),
                                    SettingsTab::Printer => printers_tab(app, ui),
                                    SettingsTab::Paper => paper_tab(app, ui),
                                    SettingsTab::Printing => printing_tab(app, ui),
                                    SettingsTab::Editor => editor_tab(app, ui),
                                    SettingsTab::Updates => update_tab(app, ui),
                                }
                            });
                    },
                );
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Применить").clicked() {
                    match app.config.save() {
                        Ok(()) => app.toast("Настройки сохранены", false),
                        Err(e) => app.toast(format!("Не удалось сохранить: {e}"), true),
                    }
                }
                if ui.button("Закрыть").clicked() {
                    let _ = app.config.save();
                    close = true;
                }
            });
        });
    if !open {
        // Closing settings with the window's X must not drop changed values.
        let _ = app.config.save();
    }
    if close || !open {
        app.dialog = Dialog::None;
    }
}

/// "Общие": theme, default units, autosave and the read-only last folder.
fn general_tab(app: &mut App, ui: &mut egui::Ui) {
    ui.label(RichText::new("Общие").strong());
    egui::Grid::new("general_grid")
        .num_columns(2)
        .spacing([10.0, 5.0])
        .show(ui, |ui| {
            ui.label("Тема:");
            egui::ComboBox::from_id_salt("general_theme")
                .selected_text(&app.config.config.editor.theme)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut app.config.config.editor.theme,
                        "dark".into(),
                        "Тёмная",
                    );
                    ui.selectable_value(
                        &mut app.config.config.editor.theme,
                        "light".into(),
                        "Светлая",
                    );
                });
            ui.end_row();
            ui.label("Единицы по умолчанию:");
            egui::ComboBox::from_id_salt("general_units")
                .selected_text(&app.config.config.editor.units)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut app.config.config.editor.units, "mm".into(), "мм");
                    ui.selectable_value(
                        &mut app.config.config.editor.units,
                        "dots".into(),
                        "точки",
                    );
                });
            ui.end_row();
            ui.label("Автосохранение, с:");
            ui.add(util::number_drag(&mut app.config.config.editor.autosave_secs).range(5..=600));
            ui.end_row();
        });
    if ui.button("Применить тему").clicked() {
        let dark = app.config.config.editor.theme != "light";
        crate::state::apply_theme(ui.ctx(), dark);
    }
    ui.separator();
    ui.label(RichText::new("Последняя папка").strong());
    match &app.persisted.last_dir {
        Some(dir) => {
            ui.label(dir);
        }
        None => {
            ui.label(RichText::new("не задана").small().weak());
            return;
        }
    }
    if ui.button("Сбросить").clicked() {
        app.persisted.last_dir = None;
        app.save_state_file();
    }
}

fn connection_tab(app: &mut App, ui: &mut egui::Ui) {
    let connect = &mut app.config.config.connect;
    ui.label(RichText::new("Автоподключение").strong());
    ui.checkbox(&mut connect.auto_connect, "Подключаться при запуске");
    ui.checkbox(&mut connect.keep_connected, "Держать подключение постоянно");
    ui.checkbox(&mut connect.prevent_sleep, "Не давать принтеру засыпать");
    ui.label(
        RichText::new(
            "При включённом «Держать подключение постоянно» принтер не \
             освобождается по простою.",
        )
        .small()
        .weak(),
    );
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Интервал повторов: от");
        ui.add(
            util::number_drag(&mut connect.retry_min_secs)
                .speed(0.5)
                .range(0.0..=120.0)
                .suffix(" с"),
        );
        ui.label("до");
        ui.add(
            util::number_drag(&mut connect.retry_max_secs)
                .speed(0.5)
                .range(0.0..=300.0)
                .suffix(" с"),
        );
    });
    ui.add(
        util::number_drag(&mut connect.retry_total_secs)
            .range(0..=3600)
            .prefix("Общий лимит, с: "),
    );
    ui.label(
        RichText::new(
            "Интервал растёт от минимального до максимального (×2 после \
             каждой неудачной попытки). Общий лимит считается от запуска \
             автоподключения; по его истечении — один тост о неудаче.",
        )
        .small()
        .weak(),
    );
    ui.separator();
    ui.add_enabled_ui(connect.prevent_sleep, |ui| {
        ui.add(
            util::number_drag(&mut connect.sleep_poll_mins)
                .range(0..=1440)
                .prefix("Редкий реконнект раз в, мин: "),
        );
    });
    ui.label(
        RichText::new(
            "Анти-сон: после отключения по простою приложение раз в указанный \
             интервал кратко подключается и опрашивает принтер, чтобы сбросить \
             его таймер сна.",
        )
        .small()
        .weak(),
    );
}

fn printers_tab(app: &mut App, ui: &mut egui::Ui) {
    let profiles = app.config.all_profiles();
    let mut switch_to = None;
    ui.horizontal(|ui| {
        ui.label("Активный профиль:");
        egui::ComboBox::from_id_salt("settings_profile")
            .selected_text(&app.profile.name)
            .show_ui(ui, |ui| {
                for p in &profiles {
                    if ui
                        .selectable_label(p.id == app.profile.id, &p.name)
                        .clicked()
                    {
                        switch_to = Some(p.id.clone());
                    }
                }
            });
    });
    if let Some(id) = switch_to {
        app.switch_profile(&id);
        app.profile_auto = None;
    }
    ui.separator();

    let mut profile = app.profile.clone();
    ui.horizontal(|ui| {
        ui.label("Имя:");
        ui.text_edit_singleline(&mut profile.name);
    });

    ui.label(RichText::new("Обнаружение").strong());
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!app.scanning, egui::Button::new("Обнаружить принтеры"))
            .clicked()
        {
            app.start_scan();
        }
        if app.scanning {
            ui.spinner();
            ui.label("сканирование…");
        }
    });
    let discovered = app.discovered.clone();
    let all_profiles = app.config.all_profiles();
    for dev in &discovered {
        ui.horizontal(|ui| {
            let identity = cprint_config::DeviceIdentity {
                mac: Some(dev.mac.clone()),
                name: Some(dev.name.clone()),
                public_id: None,
                sv: None,
            };
            let matched_profile = cprint_config::match_device(&all_profiles, &identity)
                .and_then(|m| all_profiles.iter().find(|p| p.id == m.profile_id).cloned());
            let mark = if matched_profile.is_some() {
                "•"
            } else {
                "·"
            };
            let profile_hint = matched_profile
                .as_ref()
                .map(|p| format!(" -> {}", p.name))
                .unwrap_or_default();
            ui.label(format!("{mark} {}  {}{profile_hint}", dev.name, dev.mac));
            if ui.small_button("Подключить").clicked() {
                app.connect_to(&dev.mac, Some(dev.name.clone()));
            }
            if ui.small_button("Привязать профиль").clicked() {
                let mut p = app.profile.clone();
                p.builtin = false;
                p.match_rules.retain(
                    |r| !matches!(r, cprint_config::MatchRule::Mac { mac } if mac == &dev.mac),
                );
                p.match_rules.insert(
                    0,
                    cprint_config::MatchRule::Mac {
                        mac: dev.mac.clone(),
                    },
                );
                app.config.user_profiles.retain(|x| x.id != p.id);
                app.config.user_profiles.push(p);
                let _ = app.config.save();
                app.toast(
                    format!("{} привязан к профилю «{}»", dev.mac, app.profile.name),
                    false,
                );
            }
        });
    }

    ui.separator();
    ui.label(RichText::new("Правила автопривязки").strong());
    let mut rules = profile.match_rules.clone();
    let mut remove_rule = None;
    for (i, rule) in rules.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let (label, value) = match rule {
                cprint_config::MatchRule::Mac { mac } => ("MAC", mac),
                cprint_config::MatchRule::BtNamePattern { pattern } => ("Имя", pattern),
                cprint_config::MatchRule::PublicId { id } => ("Public id", id),
                cprint_config::MatchRule::SvPrefix { prefix } => ("SV", prefix),
            };
            ui.label(format!("{label}:"));
            ui.add(egui::TextEdit::singleline(value).desired_width(180.0));
            if ui.small_button("×").clicked() {
                remove_rule = Some(i);
            }
        });
    }
    if let Some(i) = remove_rule {
        rules.remove(i);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("+ MAC").clicked() {
            rules.push(cprint_config::MatchRule::Mac { mac: String::new() });
        }
        if ui.small_button("+ Имя").clicked() {
            rules.push(cprint_config::MatchRule::BtNamePattern {
                pattern: String::new(),
            });
        }
        if ui.small_button("+ Public id").clicked() {
            rules.push(cprint_config::MatchRule::PublicId { id: String::new() });
        }
        if ui.small_button("+ SV").clicked() {
            rules.push(cprint_config::MatchRule::SvPrefix {
                prefix: String::new(),
            });
        }
    });
    profile.match_rules = rules;

    egui::CollapsingHeader::new("Расширенные")
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new("dev_profile_grid")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("RFCOMM канал:");
                    ui.add(util::number_drag(&mut profile.transport.rfcomm_channel).range(1..=30));
                    ui.end_row();
                    ui.label("DPI:");
                    ui.add(
                        util::number_drag(&mut profile.head.dpi)
                            .speed(1.0)
                            .range(50.0..=600.0),
                    );
                    ui.end_row();
                    ui.label("Ширина головки, точек:");
                    ui.add(util::number_drag(&mut profile.head.width_dots).range(8..=2048));
                    ui.end_row();
                    ui.label("Чанк, байт:");
                    ui.add(util::number_drag(&mut profile.transport.chunk_bytes).range(64..=4096));
                    ui.end_row();
                    ui.label("Пауза между чанками, мс:");
                    ui.add(
                        util::number_drag(&mut profile.transport.chunk_pause_ms).range(0..=2000),
                    );
                    ui.end_row();
                    ui.label("Ячеек батареи:");
                    ui.add(util::number_drag(&mut profile.battery.cells).range(1..=4));
                    ui.end_row();
                    ui.label("Множитель напряжения:");
                    ui.add(
                        util::number_drag(&mut profile.battery.volt_scale)
                            .speed(0.01)
                            .range(0.1..=4.0),
                    );
                    ui.end_row();
                    ui.label("Предупреждение, В:");
                    ui.add(util::number_drag(&mut profile.battery.warn_v).speed(0.01));
                    ui.end_row();
                    ui.label("Критический порог, В:");
                    ui.add(util::number_drag(&mut profile.battery.crit_v).speed(0.01));
                    ui.end_row();
                });
            let raw = app.status.as_ref().and_then(|s| s.volt_mv).unwrap_or(0);
            if raw > 0 {
                let cell = cprint_config::cell_voltage_mv(raw, &profile.battery) / 1000.0;
                let soc = cprint_config::soc_percent(&profile.battery, raw);
                ui.label(format!(
                    "Живое превью: raw {raw} мВ -> {cell:.2} В -> ~{soc:.0}%"
                ));
            }

            ui.separator();
            ui.label(RichText::new("Возможности прошивки (caps)").strong());
            ui.checkbox(&mut profile.caps.gray_1d78, "Grayscale (1D 78)");
            ui.checkbox(&mut profile.caps.density_effective, "Плотность эффективна");
            ui.checkbox(&mut profile.caps.retract, "Реткракт (backfeed)");
            ui.checkbox(&mut profile.caps.speed_cmd, "Команда скорости");
            ui.checkbox(
                &mut profile.caps.paper_error_ambiguous,
                "Ошибка бумаги неоднозначна",
            )
            .on_hover_text(
                "Принтер не сообщает «нет бумаги» явно: ошибка или молчание при опросе \
         считается признаком возможного отсутствия ленты.",
            );
            ui.checkbox(
                &mut profile.caps.overridden,
                "Переопределено вручную (для будущих прошивок)",
            );
            ui.label(
                RichText::new(format!(
                    "Проверено на железе: {}",
                    if profile.caps.verified {
                        "да"
                    } else {
                        "нет (шаблон)"
                    }
                ))
                .small()
                .weak(),
            );

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Сохранить профиль").clicked() {
                    profile.builtin = false;
                    app.config.user_profiles.retain(|p| p.id != profile.id);
                    app.config.user_profiles.push(profile.clone());
                    app.config.config.active_profile_id = Some(profile.id.clone());
                    app.switch_profile(&profile.id);
                    match app.config.save() {
                        Ok(()) => app.toast("Профиль сохранён", false),
                        Err(e) => app.toast(format!("Не удалось сохранить: {e}"), true),
                    }
                }
                if ui.button("Добавить профиль").clicked() {
                    let mut template = app
                        .config
                        .all_profiles()
                        .into_iter()
                        .find(|p| p.id == "generic-yhk")
                        .unwrap_or_else(|| profile.clone());
                    template.id = format!("profile-{}", util::now_unix() % 1_000_000);
                    template.name = "Новый профиль".to_string();
                    template.builtin = false;
                    template.caps.verified = false;
                    template.caps.overridden = false;
                    app.config.user_profiles.push(template.clone());
                    let _ = app.config.save();
                    app.switch_profile(&template.id);
                    app.toast("Профиль создан — настройте и сохраните", false);
                }
                if ui.button("Дублировать как новый").clicked() {
                    let mut copy = profile.clone();
                    copy.id = format!("{}-copy-{}", copy.id, util::now_unix() % 100000);
                    copy.name = format!("{} (копия)", copy.name);
                    copy.builtin = false;
                    app.config.user_profiles.push(copy.clone());
                    let _ = app.config.save();
                    app.switch_profile(&copy.id);
                    app.toast(format!("Создан профиль «{}»", copy.name), false);
                }
                let is_user = app
                    .config
                    .user_profiles
                    .iter()
                    .any(|p| p.id == app.profile.id);
                if ui
                    .add_enabled(
                        is_user,
                        egui::Button::new(if app.profile.builtin {
                            "Сбросить к встроенному"
                        } else {
                            "Удалить профиль"
                        }),
                    )
                    .clicked()
                {
                    app.config.user_profiles.retain(|p| p.id != app.profile.id);
                    let fallback = if app.profile.builtin {
                        app.profile.id.clone()
                    } else {
                        "yhk-e19a".to_string()
                    };
                    let _ = app.config.save();
                    app.switch_profile(&fallback);
                    app.toast("Профиль удалён/сброшен", false);
                }
            });
        });
}

fn paper_tab(app: &mut App, ui: &mut egui::Ui) {
    let papers = app.config.all_papers();
    let mut switch_to = None;
    ui.horizontal(|ui| {
        ui.label("Профиль бумаги:");
        egui::ComboBox::from_id_salt("settings_paper")
            .selected_text(&app.paper.name)
            .show_ui(ui, |ui| {
                for p in &papers {
                    if ui.selectable_label(p.id == app.paper.id, &p.name).clicked() {
                        switch_to = Some(p.id.clone());
                    }
                }
            });
    });
    if let Some(id) = switch_to {
        app.switch_paper(&id);
    }
    ui.separator();

    let mut paper = app.paper.clone();
    egui::Grid::new("paper_grid")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            ui.label("Имя:");
            ui.text_edit_singleline(&mut paper.name);
            ui.end_row();
            ui.label("Ширина бумаги, мм:");
            ui.add(util::number_drag(&mut paper.paper_width_mm).range(10.0..=120.0));
            ui.end_row();
            ui.label("Печатаемая область, точек:");
            ui.add(util::number_drag(&mut paper.print_area_dots).range(8..=app.head_width_dots()));
            ui.end_row();
            ui.label("Смещение, точек:");
            let mut centered = paper.offset_dots.is_none();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut centered, "центр").changed() {
                    paper.offset_dots = if centered { None } else { Some(0) };
                }
                if let Some(off) = &mut paper.offset_dots {
                    ui.add(util::number_drag(off).range(0..=app.head_width_dots() as i32));
                }
            });
            ui.end_row();
            ui.label("Макс. длина, мм:");
            let mut max_len = paper.max_length_mm.unwrap_or(0.0);
            ui.add(
                util::number_drag(&mut max_len)
                    .speed(1.0)
                    .range(0.0..=10_000.0),
            );
            paper.max_length_mm = if max_len > 0.0 { Some(max_len) } else { None };
            ui.end_row();
        });
    ui.label(
        RichText::new(format!(
            "Область {:.1} мм печати на бумаге {:.1} мм",
            cprint_config::print_area_mm(paper.print_area_dots, app.dpi()),
            paper.paper_width_mm
        ))
        .small()
        .weak(),
    );
    if let Some(calibration) = app.profile.calibration.paper(&app.paper.id) {
        ui.separator();
        ui.label(
            RichText::new(format!(
                "Калибровка профиля «{}» для этого пресета переопределяет область: \
                 {:.1} мм со смещением {:.1} мм.",
                app.profile.name, calibration.width_mm, calibration.offset_mm
            ))
            .small()
            .weak(),
        );
        if ui.button("Сбросить калибровку для этого пресета").clicked()
        {
            app.reset_paper_calibration();
        }
    }
    ui.horizontal(|ui| {
        if ui.button("Сохранить бумагу").clicked() {
            paper.builtin = false;
            paper.print_area_mm = cprint_config::print_area_mm(paper.print_area_dots, app.dpi());
            app.config.user_papers.retain(|p| p.id != paper.id);
            app.config.user_papers.push(paper.clone());
            app.config.config.active_paper_profile_id = Some(paper.id.clone());
            app.switch_paper(&paper.id);
            match app.config.save() {
                Ok(()) => app.toast("Пресет бумаги сохранён", false),
                Err(e) => app.toast(format!("Не удалось сохранить: {e}"), true),
            }
        }
        let paper_is_user = app.config.user_papers.iter().any(|p| p.id == app.paper.id);
        if ui
            .add_enabled(
                paper_is_user,
                egui::Button::new(if app.paper.builtin {
                    "Сбросить к встроенному"
                } else {
                    "Удалить пресет"
                }),
            )
            .clicked()
        {
            app.config.user_papers.retain(|p| p.id != app.paper.id);
            let fallback = if app.paper.builtin {
                app.paper.id.clone()
            } else {
                "paper-57".to_string()
            };
            let _ = app.config.save();
            app.switch_paper(&fallback);
            app.toast("Пресет бумаги удалён/сброшен", false);
        }
        if ui.button("Добавить свой пресет").clicked() {
            let mut custom = paper.clone();
            custom.id = format!("paper-custom-{}", util::now_unix() % 100000);
            custom.name = format!("Своя ({:.0} мм)", custom.paper_width_mm);
            custom.builtin = false;
            custom.device_profiles.clear();
            app.config.user_papers.push(custom.clone());
            let _ = app.config.save();
            app.switch_paper(&custom.id);
        }
    });
    ui.label(
        RichText::new(
            "Любые значения точек вне области головки будут замаскированы при упаковке растра.",
        )
        .small()
        .weak(),
    );
}

fn printing_tab(app: &mut App, ui: &mut egui::Ui) {
    ui.label(RichText::new("Плотность").strong());
    ui.add(
        egui::Slider::new(&mut app.config.config.print.density, 0..=40)
            .text("уровень")
            .custom_formatter(|value, _| {
                let level = value.round() as i32;
                let name = match level {
                    0..=9 => "очень светлая",
                    10..=19 => "светлая",
                    20..=24 => "ниже средней",
                    25..=30 => "средняя",
                    _ => "максимум",
                };
                format!("{level} ({name})")
            }),
    )
    .on_hover_text(
        "0 — минимум, 25 — обычная, 30 — максимально насыщенная заливка. \
         Значения выше 30 прошивка не насыщает заметно сильнее, но головка греется больше.",
    );
    if app.config.config.print.density > 30 {
        ui.colored_label(
            Color32::from_rgb(255, 196, 70),
            "Выше 30 не рекомендуется: заливка уже насыщена, а нагрев головки растёт",
        );
    }
    if !app.profile.caps.density_effective {
        ui.colored_label(
            Color32::from_rgb(255, 196, 70),
            "Профиль помечен как не применяющий плотность: команда отправляется для совместимости",
        );
    }
    ui.separator();
    ui.add(
        util::number_drag(&mut app.config.config.print.feed_lines)
            .range(0..=20)
            .prefix("Подача после печати: ")
            .suffix(" строк"),
    );
    ui.checkbox(
        &mut app.config.config.print.disconnect_after_job,
        "Отключаться после задания",
    );
    ui.add_enabled_ui(app.profile.caps.speed_cmd, |ui| {
        ui.add(
            util::number_drag(&mut app.config.config.print.speed)
                .range(0..=5)
                .prefix("Скорость (advanced): "),
        );
    });
    if !app.profile.caps.speed_cmd {
        ui.label(
            RichText::new("Команда скорости недоступна в caps этого профиля")
                .small()
                .weak(),
        );
    }
    ui.separator();
    ui.label(format!(
        "Чанки: {} байт, пауза {} мс (из профиля принтера)",
        app.profile.transport.chunk_bytes, app.profile.transport.chunk_pause_ms
    ));
    ui.separator();
    output_section(app, ui);
}

fn editor_tab(app: &mut App, ui: &mut egui::Ui) {
    egui::Grid::new("editor_grid")
        .num_columns(2)
        .spacing([10.0, 5.0])
        .show(ui, |ui| {
            ui.label("Тема:");
            egui::ComboBox::from_id_salt("theme")
                .selected_text(&app.config.config.editor.theme)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut app.config.config.editor.theme,
                        "dark".into(),
                        "Тёмная",
                    );
                    ui.selectable_value(
                        &mut app.config.config.editor.theme,
                        "light".into(),
                        "Светлая",
                    );
                });
            ui.end_row();
            ui.label("Единицы по умолчанию:");
            egui::ComboBox::from_id_salt("units")
                .selected_text(&app.config.config.editor.units)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut app.config.config.editor.units, "mm".into(), "мм");
                    ui.selectable_value(
                        &mut app.config.config.editor.units,
                        "dots".into(),
                        "точки",
                    );
                });
            ui.end_row();
            ui.label("Привязки:");
            ui.checkbox(&mut app.config.config.editor.snapping, "включены");
            ui.end_row();
            ui.label("Чересстрочная печать:");
            ui.checkbox(
                &mut app.config.config.editor.show_stagger_preview,
                "показывать в предпросмотре",
            )
            .on_hover_text(
                "Показывать полточечное смещение чётных и нечётных столбцов, \
                 если оно измерено в калибровке. На экспорт и печать не влияет.",
            );
            ui.end_row();
            ui.label("Дизеринг по умолчанию:");
            egui::ComboBox::from_id_salt("default_dither")
                .selected_text(&app.config.config.editor.default_dither)
                .show_ui(ui, |ui| {
                    for v in ["threshold", "floyd", "atkinson", "bayer4", "bayer8"] {
                        ui.selectable_value(
                            &mut app.config.config.editor.default_dither,
                            v.to_string(),
                            v,
                        );
                    }
                });
            ui.end_row();
            ui.label("Мин. высота текста, мм:");
            let mut mm = util::dots_to_mm(app.config.config.editor.min_text_height_dots, app.dpi());
            if ui
                .add(
                    util::number_drag(&mut mm)
                        .speed(0.05)
                        .suffix(" мм")
                        .range(0.3..=20.0),
                )
                .changed()
            {
                app.config.config.editor.min_text_height_dots = util::mm_to_dots(mm, app.dpi());
            }
            ui.end_row();
            ui.label("Автосохранение, с:");
            ui.add(util::number_drag(&mut app.config.config.editor.autosave_secs).range(5..=600));
            ui.end_row();
        });
    ui.separator();
    if ui.button("Применить тему").clicked() {
        let dark = app.config.config.editor.theme != "light";
        crate::state::apply_theme(ui.ctx(), dark);
    }
}

fn update_tab(app: &mut App, ui: &mut egui::Ui) {
    let current = updater::current_version();
    let stage = app.update_stage.clone();
    let info = app.update_info.clone();
    let busy = app.update_is_busy();
    let now = updater::now_unix_secs();

    ui.label(RichText::new("Обновления").strong());
    ui.label(format!("Установленная версия: {}", current.display_tag()));
    ui.add_space(4.0);
    let mut auto_check = app.config.config.update.auto_check;
    if ui
        .checkbox(&mut auto_check, "Проверять обновления автоматически")
        .changed()
    {
        app.config.config.update.auto_check = auto_check;
        // Save immediately: this toggle is the opt-out for background network
        // access and must survive closing the app without "Применить".
        if let Err(err) = app.config.save() {
            app.toast(format!("Не удалось сохранить: {err}"), true);
        }
    }
    ui.label(
        RichText::new(format!(
            "Проверяется последний релиз на GitHub не чаще одного раза в {} дн. \
             (при запуске и во время работы). Новый пакет скачивается, сверяется \
             по SHA-256 и устанавливается через pkexec с запросом прав администратора.",
            app.config.config.update.check_interval_days.max(1)
        ))
        .small()
        .weak(),
    );
    ui.separator();
    ui.label(format!(
        "Последняя проверка: {}",
        updater::format_last_check(app.persisted.last_update_check, now)
    ));
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new("Проверить сейчас"))
            .clicked()
        {
            app.manual_update_check();
        }
        match &stage {
            UpdateStage::Checking => {
                ui.spinner();
                ui.label("Проверка…");
            }
            UpdateStage::Downloading => {
                ui.spinner();
                ui.label("Скачивание пакета…");
            }
            UpdateStage::Installing => {
                ui.spinner();
                ui.label("Установка…");
            }
            UpdateStage::UpToDate => {
                ui.colored_label(icons::OK, "Установлена последняя версия");
            }
            UpdateStage::Available => {
                if let Some(info) = &info {
                    ui.colored_label(
                        icons::ACCENT,
                        format!("Доступна версия {}", info.version.display_tag()),
                    );
                }
            }
            UpdateStage::Failed(err) => {
                ui.colored_label(icons::ERR, format!("Ошибка обновления: {err}"));
            }
            UpdateStage::Idle => {}
        }
    });
    if let Some(err) = &app.update_check_error {
        ui.colored_label(
            icons::ERR,
            format!("Не удалось проверить обновления: {err}"),
        );
    }
    if let Some(info) = &info {
        if matches!(stage, UpdateStage::Available | UpdateStage::Failed(_)) {
            ui.add_space(4.0);
            if stage == UpdateStage::Available {
                let skipped = app.persisted.skipped_update.as_deref() == Some(info.tag.as_str());
                if skipped {
                    ui.label(
                        RichText::new(format!(
                            "Версия {} пропущена; ручная проверка или следующий релиз \
                             покажут её снова.",
                            info.version.display_tag()
                        ))
                        .small()
                        .weak(),
                    );
                }
            }
            if ui.button("Открыть окно обновления…").clicked() {
                app.open_update_dialog();
            }
        }
    }
}

fn output_section(app: &mut App, ui: &mut egui::Ui) {
    ui.label(RichText::new("Режим вывода").strong());
    let gray_supported = app.profile.caps.gray_1d78;
    let mut gray = app.config.config.output_mode == "gray";
    ui.add_enabled_ui(gray_supported, |ui| {
        ui.radio_value(&mut gray, false, "Чёрно-белый (1-битный растр)");
        ui.radio_value(&mut gray, true, "Grayscale (1D 78)");
    });
    if !gray_supported {
        ui.label(
            RichText::new(
                "Grayscale недоступен: прошивка активного профиля не поддерживает 1D 78 (E19A V1.01).",
            )
            .small()
            .weak(),
        );
    }
    app.config.config.output_mode = if gray && gray_supported {
        "gray".into()
    } else {
        "bw".into()
    };
    ui.separator();
    ui.label(RichText::new("Caps активного профиля").strong());
    ui.label(format!(
        "Grayscale: {}",
        if app.profile.caps.gray_1d78 {
            "да"
        } else {
            "нет"
        }
    ));
    ui.label(format!(
        "Плотность эффективна: {}",
        if app.profile.caps.density_effective {
            "да"
        } else {
            "нет"
        }
    ));
    ui.label(format!(
        "Реткракт: {}",
        if app.profile.caps.retract {
            "есть"
        } else {
            "нет"
        }
    ));
    ui.label(
        RichText::new(
            "Grayscale-симуляция в режиме «Печать» — приближение; реальная прошивка может отличаться.",
        )
        .small()
        .weak(),
    );
}

// ======================================================================
// Unsaved-changes confirmation
// ======================================================================
fn confirm_dialog(app: &mut App, ctx: &egui::Context, quitting: bool) {
    let mut cancel = false;
    egui::Window::new(if quitting {
        "Выход из CatPrint Studio"
    } else {
        "Несохранённые изменения"
    })
    .collapsible(false)
    .resizable(false)
    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
    .show(ctx, |ui| {
        ui.label("В проекте есть несохранённые изменения. Сохранить перед продолжением?");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Сохранить").clicked() && app.save() {
                app.complete_pending();
            }
            if ui.button("Не сохранять").clicked() {
                app.complete_pending_without_save();
            }
            if ui.button("Отмена").clicked() {
                cancel = true;
            }
        });
    });
    if cancel {
        app.pending_action = None;
        // A quit request during an update download temporarily replaces the
        // update popup; cancelling the quit must bring the popup back.
        app.dialog = if quitting && app.update_is_busy() && app.update_info.is_some() {
            Dialog::Update
        } else {
            Dialog::None
        };
    }
}

fn about_dialog(app: &mut App, ctx: &egui::Context) {
    let mut open = true;
    egui::Window::new("О приложении")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.heading("CatPrint Studio");
            ui.label("Редактор и драйвер термопечати для YHK/WalkPrint (YHK-E19A).");
            ui.label("Classic Bluetooth RFCOMM, ESC/POS subset, 1-битный растр 384 точек.");
            ui.label(
                RichText::new(format!(
                    "{} · Rust + egui/eframe · Wayland",
                    updater::current_version().display_tag()
                ))
                .small()
                .weak(),
            );
            ui.separator();
            ui.label("Протокол: init 1B 40, status 1E 47 03, raster 1D 76 30 00, feed 0A×N");
            ui.label("Транспорт: RFCOMM канал 2, чанки ≤500 байт, пауза ~100 мс.");
        });
    if !open {
        app.dialog = Dialog::None;
    }
}

// ======================================================================
// Auto-update popup
// ======================================================================
fn update_dialog(app: &mut App, ctx: &egui::Context) {
    let Some(info) = app.update_info.clone() else {
        app.dialog = Dialog::None;
        return;
    };
    let stage = app.update_stage.clone();
    let printing = app.printing_in_progress();
    let mut open = true;
    egui::Window::new("Обновление CatPrint Studio")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(500.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.heading(format!("Доступна версия {}", info.version.display_tag()));
            ui.label(format!(
                "Установлена версия {}.",
                updater::current_version().display_tag()
            ));
            let size = info
                .deb
                .size
                .map(|bytes| format!(" · {}", updater::format_size(bytes)))
                .unwrap_or_default();
            ui.label(
                RichText::new(format!("Пакет: {}{size}", info.deb.name))
                    .small()
                    .weak(),
            );
            if !info.notes.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Что нового:").strong());
                egui::ScrollArea::vertical()
                    .id_salt("update_notes")
                    .max_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.label(RichText::new(&info.notes).small());
                    });
            }
            ui.separator();
            match &stage {
                UpdateStage::Downloading => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if app.update_cancel_requested {
                            "Отмена загрузки…"
                        } else {
                            "Скачивание пакета…"
                        });
                    });
                }
                UpdateStage::Installing => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Установка… Подтвердите запрос прав администратора.");
                    });
                }
                UpdateStage::Failed(err) => {
                    ui.colored_label(icons::ERR, format!("Ошибка: {err}"));
                }
                _ => {
                    ui.label(
                        "Пакет будет скачан с GitHub, проверен по SHA-256 и установлен \
                         с правами администратора (pkexec). После установки CatPrint \
                         Studio перезапустится; несохранённый проект будет предложено \
                         восстановить из автосохранения.",
                    );
                }
            }
            if printing && !matches!(stage, UpdateStage::Downloading | UpdateStage::Installing) {
                ui.colored_label(
                    icons::WARN,
                    "Идёт печать — дождитесь её окончания или отмените печать.",
                );
            }
            ui.add_space(8.0);
            match &stage {
                UpdateStage::Downloading => {
                    if ui
                        .add_enabled(!app.update_cancel_requested, egui::Button::new("Отмена"))
                        .clicked()
                    {
                        app.cancel_update_download();
                    }
                }
                UpdateStage::Installing => {}
                UpdateStage::Failed(_) => {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!printing, egui::Button::new("Повторить"))
                            .clicked()
                        {
                            app.start_update_install();
                        }
                        if ui.button("Закрыть").clicked() {
                            app.close_update_dialog();
                        }
                    });
                }
                _ => {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!printing, egui::Button::new("Установить обновление"))
                            .clicked()
                        {
                            app.start_update_install();
                        }
                        if ui.button("Позже").clicked() {
                            app.defer_update();
                        }
                        if ui.button("Пропустить эту версию").clicked() {
                            app.skip_update_version();
                        }
                    });
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new(&info.html_url).small().weak());
        });
    if !open {
        app.close_update_dialog();
    }
}

// ======================================================================
// Crash-recovery banner
// ======================================================================
pub fn recovery_banner(app: &mut App, ctx: &egui::Context) {
    if app.startup_recovery.is_none() {
        return;
    }
    let mut action: Option<bool> = None;
    egui::TopBottomPanel::bottom("recovery_banner").show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.colored_label(
                Color32::from_rgb(255, 196, 70),
                "Найден автосохранённый проект после предыдущего запуска.",
            );
            if ui.button("Восстановить").clicked() {
                action = Some(true);
            }
            if ui.button("Удалить").clicked() {
                action = Some(false);
            }
        });
    });
    if let Some(restore) = action {
        if let Some(path) = app.startup_recovery.take() {
            if restore {
                match cprint_doc::load_project(&path) {
                    Ok(doc) => {
                        app.set_project(doc, None);
                        app.dirty = true;
                        app.saved_fingerprint = None;
                        app.toast("Проект восстановлен из автосохранения", false);
                    }
                    Err(err) => app.toast(format!("Не удалось восстановить: {err}"), true),
                }
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}
