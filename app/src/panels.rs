//! Side/top/bottom panels: top bar (menus + printer status), view toolbar,
//! object list, properties, status bar.

use cprint_config::BatteryLevel;
use cprint_doc::{
    Align, BayerSize, CoalesceKey, CodeInputFormat, CodeObject, CodePrefix, CodeSymbology, Crop,
    DataMatrixSymbol, EffectStack, FontStyle, MicroQrVersion, ObjectId, ObjectKind, QrCodeOption,
    QuantSettings, SceneObject, ShapeKind, TextObject, Transform,
};
use cprint_printer::PrinterState;
use cprint_render::RenderWarning;
use egui::{Color32, RichText, Ui};

use crate::icons;
use crate::state::{App, Dialog, DrawTool, RightTab, Units, ViewMode};
use crate::util;
use egui_phosphor::regular as ph;

// ======================================================================
// Top bar: menus, actions and printer status in one row
// ======================================================================
fn icon_tip(response: egui::Response, text: String) -> egui::Response {
    if response.enabled() {
        response.on_hover_text(text)
    } else {
        response.on_disabled_hover_text(text)
    }
}

/// Compact paper-profile chip at the right end of the top bar.
fn paper_chip(ui: &mut Ui, app: &mut App) {
    let papers = app.papers_for_active();
    let mut new_paper = None;
    // The chip is narrow: keep only the width part of "57 мм (стандарт)".
    let short_name = app
        .paper
        .name
        .split(" (")
        .next()
        .unwrap_or(&app.paper.name)
        .to_string();
    egui::ComboBox::from_id_salt("status_paper")
        .width(96.0)
        .selected_text(short_name)
        .show_ui(ui, |ui| {
            for p in &papers {
                if ui.selectable_label(p.id == app.paper.id, &p.name).clicked() {
                    new_paper = Some(p.id.clone());
                }
            }
        })
        .response
        .on_hover_text("Профиль бумаги");
    if let Some(id) = new_paper {
        app.switch_paper(&id);
    }
}

/// Printer status pill at the right end of the top bar. The popup holds the
/// profile picker, connection controls and sensor details.
fn printer_indicator(ui: &mut Ui, app: &mut App) {
    let (state_text, state_color) = match app.printer_state {
        PrinterState::Disconnected => ("не подключён", icons::MUTED),
        PrinterState::Connecting => ("подключение…", icons::WARN),
        PrinterState::Ready => ("готов", icons::OK),
        PrinterState::Printing => ("печать…", Color32::from_rgb(110, 170, 255)),
        PrinterState::Error => ("ошибка", icons::ERR),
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
    ui.menu_button(job, |ui| {
        ui.label(RichText::new(&app.profile.name).strong());
        if app.profile_auto.is_some() {
            ui.label(RichText::new("(авто)").small().weak());
        }
        let device_label = app
            .serial
            .clone()
            .or_else(|| {
                app.last_mac.as_ref().and_then(|mac| {
                    app.discovered
                        .iter()
                        .find(|d| &d.mac == mac)
                        .map(|d| d.name.clone())
                })
            })
            .or_else(|| app.last_mac.clone());
        if let Some(label) = device_label {
            ui.label(RichText::new(label).small().weak());
        }
        ui.separator();
        // Profile picker (moved here from the old status bar).
        let profiles = app.config.all_profiles();
        egui::ComboBox::from_id_salt("status_profile")
            .width(170.0)
            .selected_text(app.profile.name.clone())
            .show_ui(ui, |ui| {
                for p in &profiles {
                    if ui
                        .selectable_label(p.id == app.profile.id, &p.name)
                        .clicked()
                    {
                        app.switch_profile(&p.id);
                        app.profile_auto = None;
                    }
                }
            });
        ui.separator();
        let paper_color = match app.paper_state {
            crate::state::PaperState::Ok => icons::OK,
            crate::state::PaperState::PossiblyOut => icons::WARN,
            crate::state::PaperState::CoverOrNoPaper => icons::ERR,
            crate::state::PaperState::Unknown => icons::MUTED,
        };
        ui.colored_label(paper_color, app.paper_state.label())
            .on_hover_text(match app.paper_state {
                crate::state::PaperState::PossiblyOut => {
                    "Принтер не сообщает об отсутствии бумаги явно — проверьте ленту"
                }
                crate::state::PaperState::CoverOrNoPaper => {
                    "Фотопрерыватель бумаги сообщает код 0x02: крышка открыта или лента отсутствует"
                }
                _ => "Датчик бумаги (по ответу принтера об ошибке)",
            });
        if let Some(t) = app.temperature {
            ui.label(format!("Головка: {t:.0}°C"));
        }
        if let Some(err) = &app.device_error {
            ui.colored_label(icons::ERR, format!("Ошибка: {err}"));
        }
        ui.separator();
        let connect_label = match app.printer_state {
            PrinterState::Disconnected | PrinterState::Error => "Подключить",
            PrinterState::Connecting => "…",
            PrinterState::Ready | PrinterState::Printing => "Отключить",
        };
        if ui.button(connect_label).clicked() {
            match app.printer_state {
                PrinterState::Disconnected | PrinterState::Error => app.connect_last(),
                PrinterState::Ready | PrinterState::Printing => app.disconnect(),
                PrinterState::Connecting => {}
            }
            ui.close();
        }
        if ui.button("Настройки…").clicked() {
            app.dialog = Dialog::Settings;
            ui.close();
        }
    });
}

fn battery_icon(ui: &mut egui::Ui, soc: Option<f32>, level: BatteryLevel, tooltip: String) {
    use egui::{pos2, vec2, Align2, FontId, Sense, Stroke};
    let (rect, response) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
    let painter = ui.painter();
    let body = egui::Rect::from_min_max(
        pos2(rect.left(), rect.top() + 3.0),
        pos2(rect.right() - 7.0, rect.bottom() - 3.0),
    );
    let terminal = egui::Rect::from_min_max(
        pos2(body.right() + 1.0, rect.center().y - 4.0),
        pos2(rect.right(), rect.center().y + 4.0),
    );
    let outline = Color32::from_gray(150);
    painter.rect_stroke(
        body,
        2.0,
        Stroke::new(1.2_f32, outline),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(terminal, 1.0, outline);
    let color = match level {
        BatteryLevel::Ok => Color32::from_rgb(110, 210, 120),
        BatteryLevel::Warn => Color32::from_rgb(255, 196, 70),
        BatteryLevel::Critical => Color32::from_rgb(235, 100, 100),
    };
    if let Some(soc) = soc {
        let inner = body.shrink(2.0);
        let fill_w = inner.width() * (soc.clamp(0.0, 100.0) / 100.0);
        painter.rect_filled(
            egui::Rect::from_min_size(inner.min, vec2(fill_w, inner.height())),
            1.0,
            color,
        );
        painter.text(
            body.center(),
            Align2::CENTER_CENTER,
            format!("{soc:.0}%"),
            FontId::proportional(10.0),
            Color32::WHITE,
        );
    } else {
        painter.text(
            body.center(),
            Align2::CENTER_CENTER,
            "—",
            FontId::proportional(10.0),
            Color32::from_gray(160),
        );
    }
    response.on_hover_text(tooltip);
}

// ======================================================================
// Menu bar
// ======================================================================
pub fn top_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("top_bar")
        .exact_height(36.0)
        .show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Файл", |ui| {
                    if ui.button("Новый\tCtrl+N").clicked() {
                        app.request_new();
                        ui.close();
                    }
                    if ui.button("Открыть…\tCtrl+O").clicked() {
                        app.request_open();
                        ui.close();
                    }
                    let recent = app.persisted.recent_files.clone();
                    if !recent.is_empty() {
                        ui.menu_button("Недавние", |ui| {
                            for r in recent {
                                let label = std::path::Path::new(&r)
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| r.clone());
                                if ui.button(label).on_hover_text(&r).clicked() {
                                    app.request_open_path(Some(std::path::PathBuf::from(&r)));
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.separator();
                    if ui.button("Сохранить\tCtrl+S").clicked() {
                        app.save();
                        ui.close();
                    }
                    if ui.button("Сохранить как…\tCtrl+Shift+S").clicked() {
                        app.save_as();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Экспорт PNG (растр)…").clicked() {
                        app.export_png();
                        ui.close();
                    }
                    if ui.button("Экспорт ESC/POS .bin…").clicked() {
                        app.export_bin();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Выход").clicked() {
                        app.request_quit();
                        ui.close();
                    }
                });
                ui.menu_button("Правка", |ui| {
                    if ui
                        .add_enabled(
                            app.history.can_undo(),
                            egui::Button::new("Отменить\tCtrl+Z"),
                        )
                        .clicked()
                    {
                        app.undo();
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            app.history.can_redo(),
                            egui::Button::new("Повторить\tCtrl+Shift+Z"),
                        )
                        .clicked()
                    {
                        app.redo();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Копировать\tCtrl+C").clicked() {
                        app.copy_selected();
                        ui.close();
                    }
                    if ui.button("Вставить\tCtrl+V").clicked() {
                        app.paste();
                        ui.close();
                    }
                    if ui.button("Дублировать\tCtrl+D").clicked() {
                        app.duplicate_selected();
                        ui.close();
                    }
                    if ui.button("Удалить\tDelete").clicked() {
                        app.delete_selected();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Выбрать всё\tCtrl+A").clicked() {
                        app.select_all();
                        ui.close();
                    }
                });
                ui.menu_button("Элемент", |ui| {
                    if ui.button("Изображение…").clicked() {
                        app.add_image_dialog();
                        ui.close();
                    }
                    if ui.button("Текст").clicked() {
                        app.add_text();
                        ui.close();
                    }
                    if ui.button("Фигура").clicked() {
                        app.add_shape();
                        ui.close();
                    }
                    if ui.button("Код").clicked() {
                        app.add_code();
                        ui.close();
                    }
                    if ui
                        .button("Слой для рисования")
                        .on_hover_text(
                            "Пустой слой на всю страницу: сразу можно рисовать карандашом",
                        )
                        .clicked()
                    {
                        app.add_paint_layer();
                        ui.close();
                    }
                    ui.separator();
                    let has = app.primary_selection().is_some();
                    if ui
                        .add_enabled(has, egui::Button::new("На передний план"))
                        .clicked()
                    {
                        if let Some(id) = app.primary_selection() {
                            app.doc.raise_to_top(id);
                            app.record_edit(None);
                        }
                        ui.close();
                    }
                    if ui
                        .add_enabled(has, egui::Button::new("На задний план"))
                        .clicked()
                    {
                        if let Some(id) = app.primary_selection() {
                            app.doc.lower_to_bottom(id);
                            app.record_edit(None);
                        }
                        ui.close();
                    }
                });
                ui.menu_button("Вид", |ui| {
                    ui.checkbox(&mut app.show_left, "Панель объектов\tCtrl+L");
                    ui.checkbox(&mut app.show_right, "Панель свойств");
                    ui.checkbox(&mut app.show_grid, "Сетка точек");
                    if ui
                        .checkbox(&mut app.snap_enabled, "Привязки (Alt — отключить)")
                        .changed()
                    {
                        app.config.config.editor.snapping = app.snap_enabled;
                    }
                    ui.checkbox(&mut app.snap_to_dots, "Привязка к сетке точек");
                    ui.separator();
                    if ui.button("Вписать\tCtrl+0").clicked() {
                        app.zoom_fit();
                        ui.close();
                    }
                    if ui.button("100%\tCtrl+1").clicked() {
                        app.zoom_set(1.0);
                        ui.close();
                    }
                    if ui.button("400% (точки)").clicked() {
                        app.zoom_set(4.0);
                        ui.close();
                    }
                    ui.separator();
                    let mut mm = app.units == Units::Mm;
                    if ui.checkbox(&mut mm, "Единицы: мм").changed() {
                        app.units = if mm { Units::Mm } else { Units::Dots };
                        app.config.config.editor.units = if mm { "mm" } else { "dots" }.to_string();
                    }
                });
                ui.menu_button("Печать", |ui| {
                    if ui.button("Диалог печати…\tCtrl+P").clicked() {
                        app.open_print_dialog();
                        ui.close();
                    }
                    if ui.button("Настройки…").clicked() {
                        app.dialog = Dialog::Settings;
                        ui.close();
                    }
                    if ui.button("Калибровка…").clicked() {
                        app.open_calibration();
                        ui.close();
                    }
                    if ui.button("Подключить принтер").clicked() {
                        app.connect_last();
                        ui.close();
                    }
                    if ui.button("О приложении").clicked() {
                        app.dialog = Dialog::About;
                        ui.close();
                    }
                });
                ui.menu_button("Справка", |ui| {
                    if ui.button("Мышь и клавиши").clicked() {
                        app.show_help = true;
                        ui.close();
                    }
                    if ui.button("О приложении").clicked() {
                        app.dialog = Dialog::About;
                        ui.close();
                    }
                });

                ui.separator();
                if icon_tip(
                    icons::icon_button(ui, ph::ARROW_U_UP_LEFT, 18.0, app.history.can_undo()),
                    icons::tip("Отменить", Some("Ctrl+Z"), ""),
                )
                .clicked()
                {
                    app.undo();
                }
                if icon_tip(
                    icons::icon_button(ui, ph::ARROW_U_UP_RIGHT, 18.0, app.history.can_redo()),
                    icons::tip("Повторить", Some("Ctrl+Shift+Z"), ""),
                )
                .clicked()
                {
                    app.redo();
                }
                let print_button = egui::Button::new(
                    RichText::new(ph::PRINTER).size(18.0).color(icons::ACCENT),
                )
                .frame(false)
                .min_size(egui::vec2(25.2, 25.2));
                if icon_tip(
                    ui.add_enabled(app.rendered_packed.is_some(), print_button),
                    icons::tip("Печать", Some("Ctrl+P"), ""),
                )
                .clicked()
                {
                    app.open_print_dialog();
                }
                if icon_tip(
                    icons::icon_button(ui, ph::GEAR, 18.0, true),
                    icons::tip("Настройки", Some("Ctrl+,"), ""),
                )
                .clicked()
                {
                    app.dialog = Dialog::Settings;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right edge, right-to-left: battery, temperature, paper
                    // sensor, error badge, printer pill, paper chip.
                    let tooltip = app
                        .status
                        .as_ref()
                        .and_then(|s| s.volt_mv)
                        .map(|raw| {
                            let cell = app.cell_voltage_v().unwrap_or(0.0);
                            format!(
                                "VOLT raw: {raw} мВ\nЯчейка: {cell:.2} В (cells={}, ×{:.2})\nОценка по напряжению под нагрузкой, не точный остаток.",
                                app.profile.battery.cells, app.profile.battery.volt_scale
                            )
                        })
                        .unwrap_or_else(|| "Нет данных: принтер не подключён".into());
                    battery_icon(ui, app.battery_soc(), app.battery_level(), tooltip);
                    if let Some(t) = app.temperature {
                        let color = if t > 60.0 { icons::ERR } else { Color32::from_gray(180) };
                        ui.colored_label(color, format!("{t:.0}°C")).on_hover_text(
                            if t > 60.0 {
                                "Головка горячая — печать заблокирована"
                            } else {
                                "Температура головки"
                            },
                        );
                    }
                    let paper_color = match app.paper_state {
                        crate::state::PaperState::Ok => icons::OK,
                        crate::state::PaperState::PossiblyOut => icons::WARN,
                        crate::state::PaperState::CoverOrNoPaper => icons::ERR,
                        crate::state::PaperState::Unknown => icons::MUTED,
                    };
                    ui.colored_label(paper_color, app.paper_state.label())
                        .on_hover_text(match app.paper_state {
                            crate::state::PaperState::PossiblyOut => {
                                "Принтер не сообщает об отсутствии бумаги явно — проверьте ленту"
                            }
                            crate::state::PaperState::CoverOrNoPaper => {
                                "Фотопрерыватель бумаги сообщает код 0x02: крышка открыта или лента отсутствует"
                            }
                            _ => "Датчик бумаги (по ответу принтера об ошибке)",
                        });
                    if let Some(err) = &app.device_error {
                        ui.colored_label(icons::ERR, "! Ошибка")
                            .on_hover_text(format!("{err}\nПечать заблокирована"));
                    }
                    printer_indicator(ui, app);
                    paper_chip(ui, app);
                    ui.separator();
                });
            });
        });
}

// ======================================================================
// View toolbar (above canvas)
// ======================================================================
pub fn view_toolbar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("view_toolbar")
        .exact_height(34.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // View-mode segment: a framed pair of icon toggles.
                let stroke_color = ui.visuals().widgets.noninteractive.bg_stroke.color;
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(4, 2))
                    .stroke(egui::Stroke::new(1.0_f32, stroke_color))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Вид:").weak());
                            if icon_tip(
                                icons::icon_toggle(
                                    ui,
                                    ph::IMAGE,
                                    16.0,
                                    app.mode == ViewMode::Original,
                                ),
                                icons::tip("Оригинал", None, "исходные изображения до дизеринга"),
                            )
                            .clicked()
                            {
                                app.mode = ViewMode::Original;
                            }
                            if icon_tip(
                                icons::icon_toggle(
                                    ui,
                                    ph::PRINTER,
                                    16.0,
                                    app.mode == ViewMode::Print,
                                ),
                                icons::tip("Печать", None, "то, что реально уйдёт на ленту"),
                            )
                            .clicked()
                            {
                                app.mode = ViewMode::Print;
                            }
                        });
                    });
                ui.separator();
                // Contextual parameters of the active tool.
                match app.tool {
                    DrawTool::Pencil | DrawTool::Eraser => {
                        ui.label(RichText::new("Кисть:").weak());
                        ui.add(
                            egui::Slider::new(&mut app.brush_dots, 1.0..=32.0)
                                .suffix(" точек")
                                .logarithmic(true),
                        );
                    }
                    DrawTool::PixelPencil => {
                        ui.label(RichText::new("1 клик = 1 точка").weak());
                    }
                    DrawTool::Select => {
                        if app.selection.is_empty() {
                            ui.label(
                                RichText::new("Перетащите картинку или выберите инструмент слева")
                                    .weak(),
                            );
                        }
                    }
                    DrawTool::Hand | DrawTool::Zoom => {}
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right edge, right-to-left: canvas size, grid, snapping,
                    // zoom field, fit button.
                    ui.label(
                        RichText::new(format!(
                            "{} × {} px",
                            app.paper_width_dots(),
                            app.doc.canvas_height_dots
                        ))
                        .weak(),
                    );
                    if icon_tip(
                        icons::icon_toggle(ui, ph::GRID_FOUR, 16.0, app.show_grid),
                        icons::tip("Сетка точек", None, ""),
                    )
                    .clicked()
                    {
                        app.show_grid = !app.show_grid;
                    }
                    // Snapping settings live in a magnet-icon menu; the icon
                    // is highlighted while snapping to objects is on.
                    let magnet_resp = ui
                        .menu_button(
                            RichText::new(ph::MAGNET)
                                .size(16.0)
                                .color(if app.snap_enabled {
                                    icons::ACCENT
                                } else {
                                    ui.visuals().text_color()
                                }),
                            |ui| {
                                if ui
                                    .checkbox(&mut app.snap_enabled, "Привязки (Alt — отключить)")
                                    .changed()
                                {
                                    app.config.config.editor.snapping = app.snap_enabled;
                                }
                                ui.checkbox(&mut app.snap_to_dots, "Привязка к сетке точек");
                                ui.checkbox(&mut app.show_grid, "Показывать сетку точек");
                            },
                        )
                        .response;
                    magnet_resp.on_hover_text(icons::tip("Привязки", Some("Alt — отключить"), ""));
                    let mut zoom_pct = app.zoom * 100.0;
                    let resp = ui.add(
                        util::number_drag(&mut zoom_pct)
                            .speed(5.0)
                            .suffix(" %")
                            .range(5.0..=1600.0),
                    );
                    if resp.changed() {
                        app.zoom_set((zoom_pct / 100.0).clamp(0.05, 16.0));
                    }
                    if ui.small_button("Вписать").clicked() {
                        app.zoom_fit();
                    }
                });
            });
        });
}

// ======================================================================
// Tool column: modes + instant object creation
// ======================================================================
pub fn tool_column(app: &mut App, ctx: &egui::Context) {
    egui::SidePanel::left("tool_column")
        .exact_width(46.0)
        .resizable(false)
        .show(ctx, |ui| {
            // Modes are toggle buttons (selected = accent fill).
            let modes: [(DrawTool, &str, &str, Option<&str>, &str); 6] = [
                (
                    DrawTool::Select,
                    ph::CURSOR,
                    "Выбор",
                    Some("V"),
                    "Выделять, двигать, масштабировать и вращать объекты",
                ),
                (
                    DrawTool::Hand,
                    ph::HAND,
                    "Рука",
                    Some("H"),
                    "Перемещать холст (то же — Space+ЛКМ)",
                ),
                (
                    DrawTool::Pencil,
                    ph::PENCIL,
                    "Карандаш",
                    Some("B"),
                    "Рисовать кистью на слое или картинке",
                ),
                (
                    DrawTool::PixelPencil,
                    ph::SQUARES_FOUR,
                    "Пиксель",
                    Some("N"),
                    "Ставить отдельные точки принтера: 1 клик = 1 точка",
                ),
                (
                    DrawTool::Eraser,
                    ph::ERASER,
                    "Ластик",
                    Some("E"),
                    "Стирать нарисованное до прозрачного",
                ),
                (
                    DrawTool::Zoom,
                    ph::MAGNIFYING_GLASS,
                    "Масштаб",
                    Some("Z"),
                    "Клик — приблизить, Alt+клик — отдалить",
                ),
            ];
            for (tool, glyph, title, keys, desc) in modes {
                if icon_tip(
                    icons::icon_toggle(ui, glyph, 20.0, app.tool == tool),
                    icons::tip(title, keys, desc),
                )
                .clicked()
                {
                    app.tool = tool;
                }
            }
            ui.separator();
            // Creation actions: the object appears immediately, no placement mode.
            if icon_tip(
                icons::icon(ui, ph::TEXT_T, 20.0),
                icons::tip("Текст", Some("T"), "Добавить текстовый блок"),
            )
            .clicked()
            {
                app.add_text();
            }
            if icon_tip(
                icons::icon(ui, ph::SQUARE, 20.0),
                icons::tip("Фигура", Some("U"), "Добавить прямоугольник или эллипс"),
            )
            .clicked()
            {
                app.add_shape();
            }
            if icon_tip(
                icons::icon(ui, ph::QR_CODE, 20.0),
                icons::tip(
                    "Код",
                    Some("Q"),
                    "Добавить QR, DataMatrix, Aztec или штрихкод",
                ),
            )
            .clicked()
            {
                app.add_code();
            }
            if icon_tip(
                icons::icon(ui, ph::IMAGE, 20.0),
                icons::tip("Картинка", Some("I"), "Вставить изображение из файла"),
            )
            .clicked()
            {
                app.add_image_dialog();
            }
            if icon_tip(
                icons::icon(ui, ph::STACK_PLUS, 20.0),
                icons::tip(
                    "Слой",
                    Some("Ctrl+Shift+N"),
                    "Новый прозрачный слой для рисования",
                ),
            )
            .clicked()
            {
                app.add_paint_layer();
            }
        });
}

// ======================================================================
// Left panel: objects
// ======================================================================
pub fn kind_glyph(kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Image { .. } | ObjectKind::PixToPix { .. } => ph::IMAGE,
        ObjectKind::Text(_) => ph::TEXT_T,
        ObjectKind::Shape(_) => ph::SQUARE,
        ObjectKind::Code(_) => ph::QR_CODE,
    }
}

pub fn left_panel(app: &mut App, ctx: &egui::Context) {
    if !app.show_left {
        return;
    }
    egui::SidePanel::left("objects_panel")
        .resizable(true)
        .default_width(230.0)
        .width_range(170.0..=360.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Объекты и слои").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text("Скрыть панель (Вид → Панель объектов, Ctrl+L)")
                        .clicked()
                    {
                        app.show_left = false;
                        app.toast(
                            "Панель объектов скрыта. Открыть: Вид → Панель объектов (Ctrl+L)",
                            false,
                        );
                    }
                });
            });
            // Creation icon row (same instant actions as the tool column).
            // «Пиксель в точку» is a mode of Картинка, not a separate object.
            ui.horizontal(|ui| {
                if icon_tip(
                    icons::icon(ui, ph::IMAGE, 20.0),
                    icons::tip("Картинка", Some("I"), "Вставить изображение из файла"),
                )
                .clicked()
                {
                    app.add_image_dialog();
                }
                if icon_tip(
                    icons::icon(ui, ph::TEXT_T, 20.0),
                    icons::tip("Текст", Some("T"), "Добавить текстовый блок"),
                )
                .clicked()
                {
                    app.add_text();
                }
                if icon_tip(
                    icons::icon(ui, ph::SQUARE, 20.0),
                    icons::tip("Фигура", Some("U"), "Добавить прямоугольник или эллипс"),
                )
                .clicked()
                {
                    app.add_shape();
                }
                if icon_tip(
                    icons::icon(ui, ph::QR_CODE, 20.0),
                    icons::tip(
                        "Код",
                        Some("Q"),
                        "Добавить QR, DataMatrix, Aztec или штрихкод",
                    ),
                )
                .clicked()
                {
                    app.add_code();
                }
                if icon_tip(
                    icons::icon(ui, ph::STACK_PLUS, 20.0),
                    icons::tip(
                        "Слой",
                        Some("Ctrl+Shift+N"),
                        "Новый прозрачный слой для рисования",
                    ),
                )
                .clicked()
                {
                    app.add_paint_layer();
                }
            });
            ui.separator();

            if app.doc.objects.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Нет объектов. Выберите инструмент слева, перетащите картинку или Ctrl+V.",
                    )
                    .weak(),
                );
                return;
            }

            // Row data collected first to avoid borrow conflicts.
            let objects: Vec<(usize, u64, String, bool, bool, &'static str, bool)> = app
                .doc
                .objects
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    (
                        i,
                        o.id,
                        app.doc.display_name(o),
                        o.visible,
                        o.locked,
                        kind_glyph(&o.kind),
                        matches!(
                            o.kind,
                            ObjectKind::PixToPix { .. }
                                | ObjectKind::Image {
                                    pixel_exact: Some(_),
                                    ..
                                }
                        ),
                    )
                })
                .collect();

            let mut select_action: Option<u64> = None;
            let mut toggle_visible: Option<u64> = None;
            let mut toggle_lock: Option<u64> = None;
            let mut duplicate: Option<u64> = None;
            let mut delete: Option<u64> = None;
            let mut raise: Option<u64> = None;
            let mut lower: Option<u64> = None;
            let mut start_rename: Option<u64> = None;
            let mut drop_order: Option<Vec<u64>> = None;
            let mut row_rects: Vec<(u64, egui::Rect)> = Vec::new();

            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
            scroll = scroll.max_height(ui.available_height() - 34.0);
            scroll.show(ui, |ui| {
                // One drop zone for the whole list: the row under the pointer
                // only decides the insertion point, and the empty area below
                // the last row means "move to the bottom".
                let (_, dropped) = ui.dnd_drop_zone::<u64, _>(
                    egui::Frame::new().inner_margin(egui::Margin::same(1)),
                    |ui| {
                        ui.set_min_height(ui.available_height());
                        // Topmost first.
                        for (_index, id, name, visible, locked, glyph, is_pix) in
                            objects.iter().rev()
                        {
                            let selected = app.selection.contains(id);
                            let row = egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(2, 1))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let eye_glyph =
                                            if *visible { ph::EYE } else { ph::EYE_SLASH };
                                        if icon_tip(
                                            icons::icon(ui, eye_glyph, 16.0),
                                            icons::tip("Показать/скрыть", None, ""),
                                        )
                                        .clicked()
                                        {
                                            toggle_visible = Some(*id);
                                        }
                                        // Lock is always shown when locked; the
                                        // open lock appears only on row hover.
                                        // The row rect must be known before the
                                        // widgets are added, so derive it from
                                        // the cursor instead of the panel rect.
                                        let row_rect = egui::Rect::from_min_size(
                                            ui.cursor().min,
                                            egui::vec2(
                                                ui.available_width(),
                                                ui.spacing().interact_size.y,
                                            ),
                                        );
                                        let row_hovered = ui.rect_contains_pointer(row_rect);
                                        if *locked || row_hovered {
                                            let lock_glyph =
                                                if *locked { ph::LOCK } else { ph::LOCK_OPEN };
                                            if icon_tip(
                                                icons::icon(ui, lock_glyph, 16.0),
                                                icons::tip(
                                                    if *locked {
                                                        "Разблокировать"
                                                    } else {
                                                        "Заблокировать"
                                                    },
                                                    None,
                                                    "",
                                                ),
                                            )
                                            .clicked()
                                            {
                                                toggle_lock = Some(*id);
                                            }
                                        } else {
                                            ui.add_space(22.4);
                                        }
                                        if app.renaming == Some(*id) {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut app.rename_buf)
                                                    .desired_width(f32::INFINITY),
                                            );
                                            if resp.lost_focus()
                                                || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                            {
                                                let new_name = app.rename_buf.clone();
                                                if let Some(obj) = app.doc.object_mut(*id) {
                                                    obj.name = new_name;
                                                }
                                                app.renaming = None;
                                                app.record_edit(None);
                                            }
                                            resp.request_focus();
                                        } else {
                                            // The drag handle is a separate small
                                            // widget: putting dnd on the whole row
                                            // swallowed clicks on the name.
                                            let grip = ui.dnd_drag_source(
                                                egui::Id::new(("obj_drag", *id)),
                                                *id,
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(ph::DOTS_SIX_VERTICAL)
                                                            .size(14.0)
                                                            .weak(),
                                                    );
                                                },
                                            );
                                            grip.response.on_hover_text(icons::tip(
                                                "Перетащить",
                                                None,
                                                "перетащите: порядок слоёв",
                                            ));
                                            let name_resp =
                                                ui.label(RichText::new(*glyph).size(16.0).weak());
                                            name_resp.on_hover_text(if *is_pix {
                                                "пиксель в точку"
                                            } else {
                                                ""
                                            });
                                            let label = ui.selectable_label(
                                                selected,
                                                RichText::new(name).color(if *visible {
                                                    ui.visuals().text_color()
                                                } else {
                                                    Color32::from_gray(110)
                                                }),
                                            );
                                            if label.clicked() {
                                                select_action = Some(*id);
                                            }
                                            label.context_menu(|ui| {
                                                if ui.button("Переименовать (F2)").clicked()
                                                {
                                                    start_rename = Some(*id);
                                                    ui.close();
                                                }
                                                if ui.button("Дублировать").clicked() {
                                                    duplicate = Some(*id);
                                                    ui.close();
                                                }
                                                if ui.button("На передний план").clicked()
                                                {
                                                    raise = Some(*id);
                                                    ui.close();
                                                }
                                                if ui.button("На задний план").clicked()
                                                {
                                                    lower = Some(*id);
                                                    ui.close();
                                                }
                                                ui.separator();
                                                if ui.button("Удалить").clicked() {
                                                    delete = Some(*id);
                                                    ui.close();
                                                }
                                            });
                                        }
                                    });
                                });
                            row_rects.push((*id, row.response.rect));
                        }
                    },
                );
                if let Some(dragged) = dropped {
                    let dragged = *dragged;
                    let pointer =
                        ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
                    if let Some(pointer) = pointer {
                        let display_ids: Vec<u64> =
                            objects.iter().rev().map(|(_, id, ..)| *id).collect();
                        let centers: Vec<(u64, f32)> = row_rects
                            .iter()
                            .map(|(id, rect)| (*id, rect.center().y))
                            .collect();
                        drop_order = Some(compute_drop_order(
                            &display_ids,
                            dragged,
                            &centers,
                            pointer.y,
                        ));
                    }
                }
            });

            // Footer: stack order and clipboard actions for the primary
            // selection. List order is topmost-first, so ARROW_UP raises.
            ui.separator();
            ui.horizontal(|ui| {
                let has = app.primary_selection().is_some();
                if icon_tip(
                    icons::icon_button(ui, ph::ARROW_UP, 16.0, has),
                    icons::tip("На передний план", None, "переместить выше в стопке"),
                )
                .clicked()
                {
                    if let Some(id) = app.primary_selection() {
                        app.doc.raise(id);
                        app.record_edit(None);
                    }
                }
                if icon_tip(
                    icons::icon_button(ui, ph::ARROW_DOWN, 16.0, has),
                    icons::tip("На задний план", None, "переместить ниже в стопке"),
                )
                .clicked()
                {
                    if let Some(id) = app.primary_selection() {
                        app.doc.lower(id);
                        app.record_edit(None);
                    }
                }
                if icon_tip(
                    icons::icon_button(ui, ph::COPY, 16.0, has),
                    icons::tip("Дублировать", Some("Ctrl+D"), ""),
                )
                .clicked()
                {
                    app.duplicate_selected();
                }
                if icon_tip(
                    icons::icon_button(ui, ph::TRASH, 16.0, has),
                    icons::tip("Удалить", Some("Delete"), ""),
                )
                .clicked()
                {
                    app.delete_selected();
                }
            });

            if let Some(id) = toggle_visible {
                if let Some(obj) = app.doc.object_mut(id) {
                    obj.visible = !obj.visible;
                }
                app.record_edit(None);
            }
            if let Some(id) = toggle_lock {
                if let Some(obj) = app.doc.object_mut(id) {
                    obj.locked = !obj.locked;
                }
                app.record_edit(None);
            }
            if let Some(id) = select_action {
                if ui.input(|i| i.modifiers.shift) {
                    app.toggle_selection(id);
                } else {
                    app.select_only(id);
                }
            }
            if let Some(id) = start_rename {
                app.renaming = Some(id);
                app.rename_buf = app
                    .doc
                    .object(id)
                    .map(|o| o.name.clone())
                    .unwrap_or_default();
            }
            if let Some(id) = duplicate {
                app.doc.duplicate_object(id);
                app.record_edit(None);
            }
            if let Some(id) = raise {
                app.doc.raise(id);
                app.record_edit(None);
            }
            if let Some(id) = lower {
                app.doc.lower(id);
                app.record_edit(None);
            }
            if let Some(id) = delete {
                app.delete_objects(&[id]);
            }
            if let Some(order) = drop_order {
                let current: Vec<u64> = app.doc.objects.iter().map(|obj| obj.id).collect();
                if order.len() == current.len()
                    && order.iter().all(|id| current.contains(id))
                    && order != current
                {
                    let position: std::collections::HashMap<u64, usize> = order
                        .iter()
                        .enumerate()
                        .map(|(index, id)| (*id, index))
                        .collect();
                    app.doc
                        .objects
                        .sort_by_key(|obj| position.get(&obj.id).copied().unwrap_or(usize::MAX));
                    app.record_edit(None);
                }
            }
        });
}

// ======================================================================
// Right panel: properties
// ======================================================================
pub fn right_panel(app: &mut App, ctx: &egui::Context) {
    if !app.show_right {
        return;
    }
    egui::SidePanel::right("properties_panel")
        .resizable(true)
        .default_width(360.0)
        .width_range(280.0..=520.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut app.right_tab, RightTab::Object, "Свойства");
                ui.selectable_value(&mut app.right_tab, RightTab::Paper, "Бумага");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text("Скрыть панель (Вид → Панель свойств)")
                        .clicked()
                    {
                        app.show_right = false;
                        app.toast(
                            "Панель свойств скрыта. Открыть: Вид → Панель свойств",
                            false,
                        );
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if app.right_tab == RightTab::Paper {
                        paper_properties(app, ui);
                        return;
                    }
                    let Some(id) = app.primary_selection() else {
                        ui.label(RichText::new("Ничего не выбрано").weak());
                        ui.add_space(6.0);
                        ui.label(
                            "Кликните объект на холсте или в списке слева. Параметры холста — \
                             на вкладке «Бумага».",
                        );
                        return;
                    };
                    let Some(obj) = app.doc.object(id).cloned() else {
                        return;
                    };
                    object_properties(app, ui, obj);
                });
        });
}

fn max_canvas_dots(app: &App) -> u32 {
    let limit = app
        .paper
        .max_length_mm
        .map(|mm| (mm * app.dots_per_mm()).round() as u32)
        .unwrap_or(u32::MAX);
    limit.clamp(
        cprint_doc::MIN_CANVAS_HEIGHT_DOTS,
        cprint_doc::MAX_CANVAS_HEIGHT_DOTS,
    )
}

fn reject_empty_sheet(app: &mut App) -> bool {
    if app.doc.objects.is_empty() {
        app.toast("Лист пуст — не под что подстраивать холст", true);
        return true;
    }
    false
}

fn object_name(app: &App, id: ObjectId) -> String {
    app.doc
        .object(id)
        .map(|obj| app.doc.display_name(obj))
        .unwrap_or_else(|| "неизвестный объект".into())
}

fn reject_all_locked(app: &mut App) -> bool {
    if app.doc.objects.iter().all(|obj| obj.locked) {
        let id = app.doc.objects[0].id;
        app.toast(
            format!(
                "Все объекты заблокированы: «{}» не подстраивается",
                object_name(app, id)
            ),
            true,
        );
        return true;
    }
    false
}

/// Locked objects are not moved by canvas fit, but they still must end up
/// inside the sheet; otherwise the height change is rolled back.
fn first_outside_vertically(app: &App) -> Option<ObjectId> {
    let height = app.doc.canvas_height_dots as f32;
    app.doc
        .objects
        .iter()
        .find(|obj| {
            let (_, y0, _, y1) = obj.transform.rotated_bounds();
            y0 < -0.5 || y1 > height + 0.5
        })
        .map(|obj| obj.id)
}

pub(crate) fn fit_objects_into_area(app: &mut App) {
    if reject_empty_sheet(app) {
        return;
    }
    let width = app.paper_width_dots() as f32;
    let height = app.doc.canvas_height_dots as f32;
    let snapshot = app.doc.clone();
    match app.doc.fit_all_into_checked(width, height) {
        Ok(true) => {
            let ids: Vec<_> = app
                .doc
                .objects
                .iter()
                .filter(|obj| matches!(obj.kind, ObjectKind::Text(_)))
                .map(|obj| obj.id)
                .collect();
            for id in ids {
                app.sync_text_bounds(id);
            }
            // sync_text_bounds re-rounds text raster size and can grow the
            // frame by a fraction of a dot; re-check after it, not before.
            if let Some(&id) = app.doc.objects_outside(width, height).first() {
                app.doc = snapshot;
                app.toast(
                    format!(
                        "Не удалось вписать «{}» — исходное состояние восстановлено",
                        object_name(app, id)
                    ),
                    true,
                );
                return;
            }
            app.record_edit(None);
            app.toast("Объекты вписаны в область печати", false);
        }
        Ok(false) => app.toast("Объекты уже вписаны в область печати", false),
        Err(id) => app.toast(
            format!(
                "Не удалось вписать «{}» — исходное состояние восстановлено",
                object_name(app, id)
            ),
            true,
        ),
    }
}

pub(crate) fn grow_canvas_to_objects(app: &mut App) {
    if reject_empty_sheet(app) || reject_all_locked(app) {
        return;
    }
    let Some((min_y, max_y, bottom_id)) = app.doc.content_vertical_span() else {
        return;
    };
    if min_y >= 0.0 && max_y <= app.doc.canvas_height_dots as f32 {
        app.toast("Объекты уже помещаются на холст", false);
        return;
    }
    // Objects below zero are first shifted to the top; their absolute bottom
    // then becomes the required height. Objects already inside the sheet keep
    // their position, so their bottom (not just the span) must be covered.
    let dy = if min_y < 0.0 { -min_y } else { 0.0 };
    let required = (max_y + dy).ceil().max(1.0) as u32;
    let limit = max_canvas_dots(app);
    if required > limit {
        app.toast(
            format!(
                "Не удалось увеличить холст: «{}» не помещается в предел длины бумаги",
                object_name(app, bottom_id)
            ),
            true,
        );
        return;
    }
    let snapshot = app.doc.clone();
    if dy > 0.0 {
        app.doc.shift_objects_y(dy);
    }
    let target = app.doc.canvas_height_dots.max(required).min(limit);
    app.set_canvas_height(target);
    if let Some(id) = first_outside_vertically(app) {
        app.set_canvas_height(snapshot.canvas_height_dots);
        app.doc = snapshot;
        app.toast(
            format!(
                "Не удалось подстроить холст: «{}» остаётся вне листа",
                object_name(app, id)
            ),
            true,
        );
        return;
    }
    app.record_edit(Some(CoalesceKey::document("canvas-fit-grow")));
    app.toast("Холст увеличен под объекты", false);
}

pub(crate) fn shrink_canvas_to_objects(app: &mut App) {
    if reject_empty_sheet(app) || reject_all_locked(app) {
        return;
    }
    let margin_mm = app.config.config.editor.canvas_fit_margin_mm.max(0.0);
    let margin_dots = crate::util::mm_to_dots(margin_mm, app.dpi())
        .round()
        .max(0.0) as u32;
    let Some((min_y, max_y, bottom_id)) = app.doc.content_vertical_span() else {
        return;
    };
    let span = (max_y - min_y).ceil().max(1.0) as u32;
    let Some(target) = span.checked_add(margin_dots.saturating_mul(2)) else {
        app.toast("Отступ слишком большой — холст не изменён", true);
        return;
    };
    let limit = max_canvas_dots(app);
    if target > limit {
        app.toast(
            format!(
                "Не удалось уменьшить холст: «{}» не помещается с заданным отступом",
                object_name(app, bottom_id)
            ),
            true,
        );
        return;
    }
    let target = target.clamp(cprint_doc::MIN_CANVAS_HEIGHT_DOTS, limit);
    if target >= app.doc.canvas_height_dots {
        app.toast("Уменьшать холст больше некуда", false);
        return;
    }
    let snapshot = app.doc.clone();
    app.doc.shift_objects_y(margin_dots as f32 - min_y);
    app.set_canvas_height(target);
    if let Some(id) = first_outside_vertically(app) {
        app.set_canvas_height(snapshot.canvas_height_dots);
        app.doc = snapshot;
        app.toast(
            format!(
                "Не удалось подстроить холст: «{}» остаётся вне листа",
                object_name(app, id)
            ),
            true,
        );
        return;
    }
    app.record_edit(Some(CoalesceKey::document("canvas-fit-shrink")));
    app.toast("Холст уменьшен под объекты", false);
}

fn paper_properties(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new("Ничего не выбрано").weak());
    ui.separator();
    egui::CollapsingHeader::new("Бумага и холст")
        .default_open(true)
        .show(ui, |ui| {
            ui.label(format!(
                "Область печати: {} × {} точек ({:.1} × {:.1} мм)",
                app.paper_width_dots(),
                app.doc.canvas_height_dots,
                app.paper_width_mm(),
                app.canvas_height_mm()
            ));
            ui.label(format!("Профиль бумаги: {}", app.paper.name));
            ui.label(format!("DPI печати: {:.0}", app.dpi()));

            ui.horizontal(|ui| {
                ui.label("Высота холста:");
                let mut h_dots = app.doc.canvas_height_dots as f32;
                if length_drag(ui, &mut h_dots, app.dpi(), app.units, 0.5) {
                    let mut dots = h_dots.round().max(1.0) as u32;
                    if let Some(max_mm) = app.paper.max_length_mm {
                        let max_dots = (max_mm * app.dots_per_mm()).round() as u32;
                        dots = dots.min(max_dots.max(cprint_doc::MIN_CANVAS_HEIGHT_DOTS));
                    }
                    app.set_canvas_height(dots);
                    app.record_edit(Some(CoalesceKey::document("canvas-height")));
                }
            });
        });

    egui::CollapsingHeader::new("Подгонка холста")
        .default_open(true)
        .show(ui, |ui| {
            if ui.button("Вписать содержимое в размер холста").clicked()
            {
                fit_objects_into_area(app);
            }
            if ui.button("Увеличить размер холста под объекты").clicked()
            {
                grow_canvas_to_objects(app);
            }
            ui.horizontal(|ui| {
                ui.label("Отступ сверху/снизу, мм:");
                let mut margin = app.config.config.editor.canvas_fit_margin_mm;
                if ui
                    .add(util::number_drag(&mut margin).speed(0.1).range(0.0..=20.0))
                    .changed()
                {
                    app.config.config.editor.canvas_fit_margin_mm = margin.max(0.0);
                    let _ = app.config.save();
                }
            });
            if ui.button("Уменьшить размер холста под объекты").clicked()
            {
                shrink_canvas_to_objects(app);
            }
        });
    let outside = app
        .doc
        .objects_outside(
            app.paper_width_dots() as f32,
            app.doc.canvas_height_dots as f32,
        )
        .len();
    if outside > 0 {
        ui.colored_label(
            Color32::from_rgb(255, 196, 70),
            format!("! {outside} объект(ов) выходит за область бумаги"),
        );
    }
}

fn object_properties(app: &mut App, ui: &mut Ui, mut obj: SceneObject) {
    let id = obj.id;
    let dpi = app.dpi();
    let _dpm = app.dots_per_mm();
    let mut edited = false;
    let mut edit_key: Option<CoalesceKey> = None;

    // Header (always visible): name + visibility/lock icon toggles in one row.
    ui.horizontal(|ui| {
        ui.label("Имя:");
        let resp = ui.add(egui::TextEdit::singleline(&mut obj.name).desired_width(170.0));
        if resp.changed() {
            edited = true;
        }
        let eye_glyph = if obj.visible {
            icons::ph::EYE
        } else {
            icons::ph::EYE_SLASH
        };
        if icon_tip(
            icons::icon(ui, eye_glyph, 16.0),
            icons::tip(
                if obj.visible {
                    "Скрыть"
                } else {
                    "Показать"
                },
                None,
                "",
            ),
        )
        .clicked()
        {
            obj.visible = !obj.visible;
            edited = true;
        }
        let lock_glyph = if obj.locked {
            icons::ph::LOCK
        } else {
            icons::ph::LOCK_OPEN
        };
        if icon_tip(
            icons::icon(ui, lock_glyph, 16.0),
            icons::tip(
                if obj.locked {
                    "Разблокировать"
                } else {
                    "Заблокировать"
                },
                None,
                "",
            ),
        )
        .clicked()
        {
            obj.locked = !obj.locked;
            edited = true;
        }
    });

    // Transform.
    egui::CollapsingHeader::new("Положение и размер")
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("transform_grid")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label("X:");
                    if length_drag(ui, &mut obj.transform.x, dpi, app.units, 0.1) {
                        edited = true;
                        edit_key = Some(CoalesceKey::new(Some(id), "transform-x"));
                    }
                    ui.label("Y:");
                    if length_drag(ui, &mut obj.transform.y, dpi, app.units, 0.1) {
                        edited = true;
                        edit_key = Some(CoalesceKey::new(Some(id), "transform-y"));
                    }
                    ui.label("Ш:");
                    let w_editable =
                        !matches!(&obj.kind, ObjectKind::Text(_) | ObjectKind::Code(_));
                    if w_editable {
                        if length_drag(ui, &mut obj.transform.w, dpi, app.units, 0.1) {
                            edited = true;
                            edit_key = Some(CoalesceKey::new(Some(id), "transform-w"));
                        }
                    } else {
                        ui.label(format!(
                            "{:.1} мм (авто)",
                            util::dots_to_mm(obj.transform.w, dpi)
                        ));
                    }
                    ui.label("В:");
                    let h_editable =
                        !matches!(&obj.kind, ObjectKind::Text(_) | ObjectKind::Code(_));
                    if h_editable {
                        if length_drag(ui, &mut obj.transform.h, dpi, app.units, 0.1) {
                            edited = true;
                            edit_key = Some(CoalesceKey::new(Some(id), "transform-h"));
                        }
                    } else {
                        ui.label(format!(
                            "{:.1} мм (авто)",
                            util::dots_to_mm(obj.transform.h, dpi)
                        ));
                    }
                    ui.end_row();
                });

            ui.horizontal(|ui| {
                ui.label("Поворот:");
                let mut rot = obj.transform.rotation_deg;
                if ui
                    .add(
                        util::number_drag(&mut rot)
                            .speed(1.0)
                            .suffix("°")
                            .range(0.0..=360.0),
                    )
                    .changed()
                {
                    obj.transform.rotation_deg = rot;
                    edited = true;
                    edit_key = Some(CoalesceKey::new(Some(id), "rotation"));
                }
                if ui
                    .checkbox(&mut obj.transform.flip_h, "отразить X")
                    .changed()
                {
                    edited = true;
                }
                if ui
                    .checkbox(&mut obj.transform.flip_v, "отразить Y")
                    .changed()
                {
                    edited = true;
                }
            });
        });

    // Kind-specific editors.
    // Service info for the "Расширенные" section: same for both image kinds.
    let source_label = match &obj.kind {
        ObjectKind::Image { asset_id, .. } => {
            let w = obj.transform.w;
            app.doc.asset(*asset_id).map(|asset| {
                let src_dpi = if w > 0.0 {
                    asset.width as f32 / (util::dots_to_mm(w, dpi) / 25.4)
                } else {
                    0.0
                };
                let factor = if asset.width > 0 {
                    w / asset.width as f32
                } else {
                    1.0
                };
                format!(
                    "{} × {} px · источник ≈{:.0} dpi -> печать {:.0} dpi (×{:.2})",
                    asset.width, asset.height, src_dpi, dpi, factor
                )
            })
        }
        ObjectKind::PixToPix { asset_id, .. } => app.doc.asset(*asset_id).map(|asset| {
            format!(
                "Источник: {} × {} px, печать {:.0} dpi, nearest-ресемплинг",
                asset.width, asset.height, dpi
            )
        }),
        _ => None,
    };
    match &mut obj.kind {
        ObjectKind::Image {
            asset_id,
            crop,
            effects,
            quant,
            nearest,
            paint,
            pixel_exact,
        } => {
            let asset_id = *asset_id;
            egui::CollapsingHeader::new("Картинка")
                .default_open(true)
                .show(ui, |ui| {
                    image_properties(
                        app,
                        ui,
                        id,
                        &mut obj.transform,
                        asset_id,
                        crop,
                        effects,
                        quant,
                        nearest,
                        paint,
                        pixel_exact,
                        &mut edited,
                        &mut edit_key,
                    );
                });
        }
        ObjectKind::PixToPix {
            asset_id,
            scale,
            paint,
            transparent,
        } => {
            let asset_id = *asset_id;
            let mut s = *scale;
            let is_paint_layer = obj.name == "Слой для рисования";
            let title = if is_paint_layer {
                "Слой"
            } else {
                "Картинка"
            };
            egui::CollapsingHeader::new(title)
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(transparent, "Прозрачный фон")
                        .on_hover_text("Белые пиксели не печатаются и не закрывают слои ниже")
                        .changed()
                    {
                        edited = true;
                        edit_key = Some(CoalesceKey::new(Some(id), "pix-transparent"));
                    }
                    if !paint.is_empty() && ui.button("Очистить мазки").clicked() {
                        paint.clear();
                        edited = true;
                        edit_key = Some(CoalesceKey::new(Some(id), "paint-clear"));
                    }
                    {
                        ui.horizontal(|ui| {
                            ui.label("Масштаб:");
                            if ui
                                .add(
                                    util::number_drag(&mut s)
                                        .speed(1.0)
                                        .range(1..=16)
                                        .suffix("×"),
                                )
                                .changed()
                            {
                                *scale = s;
                                if let Some(asset) = app.doc.asset(asset_id) {
                                    obj.transform.w = (asset.width * s) as f32;
                                    obj.transform.h = (asset.height * s) as f32;
                                }
                                edited = true;
                                edit_key = Some(CoalesceKey::new(Some(id), "pix-scale"));
                            }
                        });
                    }
                    obj.transform.x = obj.transform.x.round();
                    obj.transform.y = obj.transform.y.round();
                    if ui.button("Заменить файл…").clicked() {
                        app.replace_image_dialog(id);
                    }
                });
        }
        ObjectKind::Text(text) => {
            let w = obj.transform.w;
            egui::CollapsingHeader::new("Текст")
                .default_open(true)
                .show(ui, |ui| {
                    text_properties(app, ui, id, w, text, dpi, &mut edited, &mut edit_key);
                });
        }
        ObjectKind::Shape(shape) => {
            egui::CollapsingHeader::new("Фигура")
                .default_open(true)
                .show(ui, |ui| {
                    shape_properties(ui, shape, dpi, app.units, id, &mut edited, &mut edit_key)
                });
        }
        ObjectKind::Code(code) => {
            let mut transform = obj.transform;
            egui::CollapsingHeader::new("Код")
                .default_open(true)
                .show(ui, |ui| {
                    code_properties(
                        app,
                        ui,
                        id,
                        code,
                        &mut transform,
                        &mut edited,
                        &mut edit_key,
                    );
                });
            obj.transform = transform;
        }
    }

    egui::CollapsingHeader::new("Расширенные")
        .default_open(false)
        .show(ui, |ui| {
            if let Some(source) = &source_label {
                ui.label(RichText::new(source).small().weak());
            }
            ui.label(RichText::new(format!("ID: {id}")).small().weak());
        });

    if edited {
        obj.transform.w = obj.transform.w.max(1.0);
        obj.transform.h = obj.transform.h.max(1.0);
        if let ObjectKind::Text(t) = &mut obj.kind {
            t.height_dots = t.height_dots.max(1.0);
            if let Some(w) = &mut t.block_width_dots {
                *w = w.max(1.0);
            }
        }
        // `code.bytes` is owned by code_properties: only bytes that actually
        // encode and fit become the fallback. Other edits must not touch it.
        if let Some(dst) = app.doc.object_mut(id) {
            *dst = obj;
        }
        match &app.doc.object(id).map(|o| &o.kind) {
            Some(ObjectKind::Text(_)) => app.sync_text_bounds(id),
            Some(ObjectKind::Code(_)) => app.sync_code_bounds(id),
            _ => {}
        }
        app.record_edit(edit_key);
    } else {
        // A project saved without `bytes` must still acquire the fallback as
        // soon as the properties panel decodes a valid draft — no undo entry.
        let decoded = match &obj.kind {
            ObjectKind::Code(code) => Some(code.bytes.clone()),
            _ => None,
        };
        let mut changed = false;
        if let Some(bytes) = decoded {
            if let Some(dst) = app.doc.object_mut(id) {
                if let ObjectKind::Code(saved) = &mut dst.kind {
                    if saved.bytes != bytes {
                        saved.bytes = bytes;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            app.render_dirty = true;
        }
    }
}

fn shape_properties(
    ui: &mut Ui,
    shape: &mut cprint_doc::ShapeObject,
    dpi: f32,
    units: Units,
    id: u64,
    edited: &mut bool,
    edit_key: &mut Option<CoalesceKey>,
) {
    let mut kind = shape.shape;
    ui.horizontal(|ui| {
        let kind_caption = ui.label("Тип:");
        egui::ComboBox::from_id_salt("shape_kind")
            .selected_text(match kind {
                ShapeKind::Rect => "Прямоугольник",
                ShapeKind::Line => "Линия",
                ShapeKind::Frame => "Рамка",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut kind, ShapeKind::Rect, "Прямоугольник");
                ui.selectable_value(&mut kind, ShapeKind::Line, "Линия");
                ui.selectable_value(&mut kind, ShapeKind::Frame, "Рамка");
            })
            .response
            .labelled_by(kind_caption.id);
    });
    if kind != shape.shape {
        shape.shape = kind;
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "shape-kind"));
    }
    let mut stroke = shape.stroke_dots;
    ui.horizontal(|ui| {
        ui.label("Толщина:");
        if length_drag(ui, &mut stroke, dpi, units, 0.1) {
            shape.stroke_dots = stroke.max(1.0);
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "stroke"));
        }
    });
    if matches!(shape.shape, ShapeKind::Rect) && ui.checkbox(&mut shape.filled, "Заливка").changed()
    {
        *edited = true;
    }
}

/// Visible captions use the same capitalization and colon everywhere.
fn caption(label: &str) -> String {
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str() + ":",
        None => ":".to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HintKind {
    None,
    Enabled,
    Disabled,
}

/// egui suppresses `on_hover_text` on disabled widgets; they need the
/// disabled-specific API. Kept as a pure helper so the choice is testable.
fn hint_kind(enabled: bool, hint: &str) -> HintKind {
    if hint.is_empty() {
        HintKind::None
    } else if enabled {
        HintKind::Enabled
    } else {
        HintKind::Disabled
    }
}

/// A labelled row of highlighted buttons. Inapplicable choices stay visible
/// but disabled, so the panel does not jump when the selected type changes.
fn selectable_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &'static str,
    caption: &str,
    row_enabled: bool,
    items: &[(T, &'static str, bool, &'static str)],
    selected: Option<T>,
) -> Option<T> {
    ui.push_id(id_salt, |ui| {
        ui.add_enabled_ui(row_enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(caption);
                let mut picked = None;
                for &(value, label, enabled, hint) in items {
                    let button = egui::Button::selectable(Some(value) == selected, label);
                    let response = ui.add_enabled(enabled, button);
                    let response = match hint_kind(response.enabled(), hint) {
                        HintKind::None => response,
                        HintKind::Enabled => response.on_hover_text(hint),
                        HintKind::Disabled => response.on_disabled_hover_text(hint),
                    };
                    if response.clicked() {
                        picked = Some(value);
                    }
                }
                picked
            })
            .inner
        })
        .inner
    })
    .inner
}

fn selected_qr_option(code: &CodeObject, symbology: CodeSymbology) -> Option<QrCodeOption> {
    if code.symbology != symbology || code.settings_error().is_some() {
        return None;
    }
    QrCodeOption::all().into_iter().find(|option| {
        if option.symbology() != symbology || !option.enabled_for(code) {
            return false;
        }
        let (level, version) = option.settings();
        if symbology == CodeSymbology::Qr {
            level == code.qr_ec_level
        } else if version == MicroQrVersion::M1 {
            // M1 is detection-only: old projects could store any EC with it.
            code.micro_qr_version == MicroQrVersion::M1
        } else {
            (level, version) == (code.qr_ec_level, code.micro_qr_version)
        }
    })
}

fn qr_option_items(
    code: &CodeObject,
    symbology: CodeSymbology,
    row_enabled: bool,
) -> Vec<(QrCodeOption, &'static str, bool, &'static str)> {
    QrCodeOption::all()
        .into_iter()
        .filter(|option| option.symbology() == symbology)
        .map(|option| {
            (
                option,
                option.label(),
                row_enabled && option.enabled_for(code),
                option.hint(),
            )
        })
        .collect()
}

/// Final document order (bottom-to-top) after dropping `dragged` at
/// `pointer_y` inside the object list. `display_ids` is topmost-first and
/// `row_centers` maps each visible row to its screen centre.
fn compute_drop_order(
    display_ids: &[u64],
    dragged: u64,
    row_centers: &[(u64, f32)],
    pointer_y: f32,
) -> Vec<u64> {
    let others: Vec<u64> = display_ids
        .iter()
        .copied()
        .filter(|id| *id != dragged)
        .collect();
    let before = others
        .iter()
        .filter(|id| {
            row_centers
                .iter()
                .find(|(row_id, _)| row_id == *id)
                .is_some_and(|(_, center_y)| *center_y < pointer_y)
        })
        .count();
    let mut display = others;
    display.insert(before.min(display.len()), dragged);
    display.into_iter().rev().collect()
}

/// Code 128 needs a ten-module quiet zone; every other symbology keeps the
/// editor's one-module default. Only implemented symbologies are shown.
fn default_quiet_zone(symbology: CodeSymbology) -> u32 {
    match symbology {
        CodeSymbology::Code128 => 10,
        _ => 1,
    }
}

fn symbology_items() -> Vec<(CodeSymbology, &'static str, bool, &'static str)> {
    [
        CodeSymbology::DataMatrix,
        CodeSymbology::Qr,
        CodeSymbology::MicroQr,
        CodeSymbology::Pdf417,
        CodeSymbology::MicroPdf417,
        CodeSymbology::Code128,
        CodeSymbology::Aztec,
    ]
    .into_iter()
    .map(|value| (value, value.label(), value.implemented(), ""))
    .collect()
}

/// The shape row is shown only for DataMatrix; every standard symbol is
/// offered and the auto-square default is always the first button.
fn data_matrix_symbol_items() -> Vec<(DataMatrixSymbol, &'static str, bool, &'static str)> {
    DataMatrixSymbol::all()
        .into_iter()
        .map(|symbol| (symbol, symbol.label(), true, ""))
        .collect()
}

fn apply_qr_option(
    code: &mut CodeObject,
    option: QrCodeOption,
    id: ObjectId,
    edited: &mut bool,
    edit_key: &mut Option<CoalesceKey>,
) {
    if !code.apply_qr_option(option) {
        return;
    }
    let key = match option.symbology() {
        CodeSymbology::Qr => "code-qr-ec",
        CodeSymbology::MicroQr => "code-micro-mode",
        _ => "code-qr-option",
    };
    *edited = true;
    *edit_key = Some(CoalesceKey::new(Some(id), key));
}

fn code_properties(
    app: &mut App,
    ui: &mut Ui,
    id: ObjectId,
    code: &mut CodeObject,
    transform: &mut Transform,
    edited: &mut bool,
    edit_key: &mut Option<CoalesceKey>,
) {
    // Only the types that can actually be encoded are shown; reserved values
    // stay in the model for additive .cprint support, not in the UI.
    let symbology_items = symbology_items();
    if let Some(value) = selectable_row(
        ui,
        "code_symbology",
        "Тип кода:",
        true,
        &symbology_items,
        Some(code.symbology),
    ) {
        if value != code.symbology {
            let previous_default = default_quiet_zone(code.symbology);
            code.symbology = value;
            // Follow the standard's quiet zone unless the user customised it.
            if code.quiet_zone_modules == previous_default {
                code.quiet_zone_modules = default_quiet_zone(value);
            }
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "code-symbology"));
        }
    }

    // Shape is a DataMatrix-only setting. Auto-square stays the default so
    // existing projects and the "add code" action keep their previous symbol.
    if code.symbology == CodeSymbology::DataMatrix {
        let symbol_items = data_matrix_symbol_items();
        if let Some(symbol) = selectable_row(
            ui,
            "code_data_matrix_symbol",
            "Форма DataMatrix:",
            true,
            &symbol_items,
            Some(code.data_matrix_symbol),
        ) {
            if symbol != code.data_matrix_symbol {
                code.data_matrix_symbol = symbol;
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "code-dm-symbol"));
            }
        }
    }

    // Options that belong to another symbology are hidden, not merely greyed:
    // keeping all of them visible made this panel too noisy.
    if code.symbology == CodeSymbology::Qr {
        let qr_items = qr_option_items(code, CodeSymbology::Qr, true);
        if let Some(option) = selectable_row(
            ui,
            "code_qr_ec",
            "Коррекция QR:",
            true,
            &qr_items,
            selected_qr_option(code, CodeSymbology::Qr),
        ) {
            apply_qr_option(code, option, id, edited, edit_key);
        }
    }

    if code.symbology == CodeSymbology::MicroQr {
        let micro_items = qr_option_items(code, CodeSymbology::MicroQr, true);
        if let Some(option) = selectable_row(
            ui,
            "code_micro_mode",
            "Микро-QR (версия + коррекция):",
            true,
            &micro_items,
            selected_qr_option(code, CodeSymbology::MicroQr),
        ) {
            apply_qr_option(code, option, id, edited, edit_key);
        }
    }

    let mut prefix = code.prefix;
    ui.horizontal(|ui| {
        ui.label("Префикс:");
        egui::ComboBox::from_id_salt("code_prefix")
            .selected_text(prefix.label())
            .show_ui(ui, |ui| {
                for value in [
                    CodePrefix::None,
                    CodePrefix::VCard,
                    CodePrefix::Mailto,
                    CodePrefix::Wifi,
                    CodePrefix::Tel,
                    CodePrefix::Url,
                ] {
                    ui.selectable_value(&mut prefix, value, value.label());
                }
            });
    });
    if prefix != code.prefix {
        code.prefix = prefix;
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "code-prefix"));
    }

    // A prefix template owns the payload, so byte format does not apply to it.
    if prefix == CodePrefix::None {
        let format_items = [
            (
                CodeInputFormat::Auto,
                CodeInputFormat::Auto.label(),
                true,
                "",
            ),
            (CodeInputFormat::Hex, CodeInputFormat::Hex.label(), true, ""),
            (
                CodeInputFormat::Base64,
                CodeInputFormat::Base64.label(),
                true,
                "",
            ),
            (
                CodeInputFormat::Text,
                CodeInputFormat::Text.label(),
                true,
                "",
            ),
        ];
        if let Some(format) = selectable_row(
            ui,
            "code_format",
            "Формат данных:",
            true,
            &format_items,
            Some(code.input_format),
        ) {
            code.input_format = format;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "code-format"));
        }
    }

    // A placeholder disappears as soon as the user types; the field needs a
    // visible caption that says which value the prefix expects (SSID, etc.).
    let primary_caption = ui.label(caption(prefix.primary_label()));
    let resp = ui
        .add(
            egui::TextEdit::multiline(&mut code.input)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(prefix.example()),
        )
        .labelled_by(primary_caption.id);
    if resp.changed() {
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "code-input"));
    }
    if app.focus_text_request {
        resp.request_focus();
        app.focus_text_request = false;
    }

    for (key, label, example) in prefix.fields() {
        let mut value = code.fields.get(*key).cloned().unwrap_or_default();
        ui.horizontal(|ui| {
            let field_caption = ui.label(caption(label));
            if ui
                .add(egui::TextEdit::singleline(&mut value).hint_text(*example))
                .labelled_by(field_caption.id)
                .changed()
            {
                code.fields.insert((*key).to_owned(), value.clone());
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "code-field"));
            }
        });
    }

    // SMS-style usage line: counts are exact, the remaining capacity is
    // probed with the real encoder for each character class.
    if let Ok(bytes) = code.resolve() {
        let signature = util::code_usage_signature(code, &bytes);
        let stale = app.code_usage.as_ref().map(|(saved, _)| *saved) != Some(signature);
        // Probing the encoder for three character classes costs tens of
        // milliseconds; wait until typing pauses instead of hitching every
        // keystroke.
        if stale && app.last_change.elapsed() >= std::time::Duration::from_millis(250) {
            app.code_usage = Some((signature, util::code_usage(code, &bytes)));
        }
        if let Some((saved, usage)) = &app.code_usage {
            if *saved == signature {
                ui.label(
                    RichText::new(format!(
                        "Символов: {} · UTF-8: {} байт",
                        usage.chars, usage.utf8_bytes
                    ))
                    .small()
                    .weak(),
                );
                if let Some([digits, latin, cyrillic]) = usage.remaining {
                    ui.label(
                        RichText::new(format!(
                            "Осталось: цифры +{digits} · латиница +{latin} · кириллица +{cyrillic}"
                        ))
                        .small()
                        .weak(),
                    )
                    .on_hover_text(
                        "Оценка по текущему содержимому и настройкам кодирования. \
                         Точный запас зависит от чередования режимов; кириллица в UTF-8 \
                         занимает два байта.",
                    );
                }
            }
        }
    }

    // Only the renderer's technical raster cap bounds the module size. A code
    // larger than the paper is allowed: the render layer clips it and warns.
    let pre_grid = code
        .resolve()
        .ok()
        .and_then(|bytes| util::code_grid(code, &bytes).ok());
    let (units_x, units_y) = pre_grid
        .map(|grid| {
            let extra_x = code.quiet_zone_modules.saturating_mul(2);
            // Code 128 has no vertical quiet zone.
            let extra_y = code.quiet_zone_y_modules().saturating_mul(2);
            (
                grid.cols.saturating_add(extra_x).max(1),
                grid.rows.saturating_add(extra_y).max(1),
            )
        })
        .unwrap_or((1, 1));
    let max_dots_x =
        (cprint_render::MAX_CODE_SIDE_DOTS / units_x).clamp(1, cprint_render::MAX_CODE_SIDE_DOTS);
    let max_dots_y =
        (cprint_render::MAX_CODE_SIDE_DOTS / units_y).clamp(1, cprint_render::MAX_CODE_SIDE_DOTS);
    let max_dots = max_dots_x.min(max_dots_y);

    let mut lock_aspect = code.lock_aspect;
    if ui
        .checkbox(&mut lock_aspect, "Фиксировать пропорции")
        .on_hover_text(
            "Выключено: модуль можно растянуть по осям независимо (например, \
             клетка 2×1 точки). Кратность целым точкам сохраняется.",
        )
        .changed()
    {
        code.lock_aspect = lock_aspect;
        code.module_dots_y = if lock_aspect {
            None
        } else {
            Some(code.module_dots_y())
        };
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "code-aspect"));
    }

    ui.horizontal(|ui| {
        ui.label(if code.lock_aspect {
            "Модуль, точек:"
        } else {
            "Модуль X, точек:"
        });
        let mut dots = code.module_dots_x();
        if ui
            .add(
                util::number_drag(&mut dots)
                    .speed(1.0)
                    .range(1..=max_dots_x),
            )
            .changed()
        {
            code.module_dots = dots;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "code-module"));
        }
    });
    if !code.lock_aspect {
        ui.horizontal(|ui| {
            ui.label("Модуль Y, точек:");
            let mut dots = code.module_dots_y();
            if ui
                .add(
                    util::number_drag(&mut dots)
                        .speed(1.0)
                        .range(1..=max_dots_y),
                )
                .changed()
            {
                code.module_dots_y = Some(dots);
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "code-module-y"));
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Тихая зона, модулей:");
        let mut quiet = code.quiet_zone_modules;
        if ui
            .add(
                util::number_drag(&mut quiet)
                    .speed(1.0)
                    .range(0..=cprint_render::MAX_QUIET_ZONE_MODULES),
            )
            .changed()
        {
            code.quiet_zone_modules = quiet;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "code-quiet"));
        }
    });

    // Non-blocking validation: the draft stays editable, the last valid bytes
    // remain printable, and the error is shown inline in red.
    let error_color = Color32::from_rgb(235, 100, 100);
    if let Some(e) = code.settings_error() {
        ui.colored_label(error_color, e.to_string());
    }
    match code.resolve() {
        Ok(bytes) => match util::code_grid(code, &bytes) {
            Ok(grid) => {
                let raster = cprint_render::code::rasterize_code_rect(
                    code.symbology,
                    &bytes,
                    code.module_dots_x(),
                    code.module_dots_y(),
                    code.quiet_zone_modules,
                    code.qr_ec_level,
                    code.micro_qr_version,
                    code.data_matrix_symbol,
                );
                match raster {
                    Ok(raster) => {
                        // Only bytes that actually encode become the fallback;
                        // a code larger than the page is still printable in
                        // its visible part, so it is a valid fallback too.
                        code.bytes = bytes;
                        transform.w = raster.width as f32;
                        transform.h = raster.height as f32;
                        ui.label(
                            RichText::new(format!(
                                "{}×{} модулей, растр {}×{} точек; тихая зона {} модуль(ей); максимум {} по осям (предел растра, не бумаги)",
                                grid.cols,
                                grid.rows,
                                raster.width,
                                raster.height,
                                code.quiet_zone_modules,
                                if code.lock_aspect {
                                    max_dots.to_string()
                                } else {
                                    format!("{max_dots_x}/{max_dots_y}")
                                }
                            ))
                            .small()
                            .weak(),
                        );
                    }
                    Err(e) => {
                        ui.colored_label(error_color, format!("Код не печатается: {e}"));
                    }
                }
            }
            Err(e) => {
                ui.colored_label(error_color, e.to_string());
            }
        },
        Err(e) => {
            ui.colored_label(error_color, e.to_string());
        }
    }
    ui.label(
        RichText::new("Для читаемости поворот 0/90/180/270°; тихая зона остаётся белой.")
            .small()
            .weak(),
    );
}

#[allow(clippy::too_many_arguments)]
fn image_properties(
    app: &mut App,
    ui: &mut Ui,
    id: u64,
    transform: &mut Transform,
    asset_id: u64,
    crop: &mut Option<Crop>,
    effects: &mut EffectStack,
    quant: &mut QuantSettings,
    nearest: &mut bool,
    paint: &mut Vec<cprint_doc::PaintStroke>,
    pixel_exact: &mut Option<u32>,
    edited: &mut bool,
    edit_key: &mut Option<CoalesceKey>,
) {
    // Source size the pixel-exact mode prints from (crop-aware, like the
    // renderer), so the frame always equals source × k.
    let source_size = app.doc.asset(asset_id).map(|asset| match crop {
        Some(c) => c.pixel_size(),
        None => (asset.width, asset.height),
    });
    let mut exact = pixel_exact.is_some();
    ui.horizontal(|ui| {
        ui.label("Режим:");
        ui.selectable_value(&mut exact, false, "Сглаженная")
            .on_hover_text("Масштаб и дизеринг как у обычной фотографии");
        ui.selectable_value(&mut exact, true, "Пиксель в точку")
            .on_hover_text("Каждый пиксель источника — целый блок точек принтера, без сглаживания");
    });
    if exact != pixel_exact.is_some() {
        if exact {
            *pixel_exact = Some(1);
            *nearest = true;
            if let Some((sw, sh)) = source_size {
                // Keep the object's centre where it was.
                let (cx, cy) = (
                    transform.x + transform.w * 0.5,
                    transform.y + transform.h * 0.5,
                );
                transform.w = sw.max(1) as f32;
                transform.h = sh.max(1) as f32;
                transform.x = (cx - transform.w * 0.5).round();
                transform.y = (cy - transform.h * 0.5).round();
            }
        } else {
            *pixel_exact = None;
        }
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "image-mode"));
    }

    if let Some(k) = pixel_exact {
        let mut scale = *k;
        ui.horizontal(|ui| {
            ui.label("Масштаб:");
            if ui
                .add(
                    util::number_drag(&mut scale)
                        .speed(1.0)
                        .range(1..=16)
                        .suffix("×"),
                )
                .changed()
            {
                let scale = scale.clamp(1, 16);
                *k = scale;
                if let Some((sw, sh)) = source_size {
                    // The top-left corner stays put; the frame grows right/down.
                    transform.w = (sw.max(1) * scale) as f32;
                    transform.h = (sh.max(1) * scale) as f32;
                }
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "pixel-exact-scale"));
            }
        });
        ui.label(
            RichText::new(format!("1 пиксель = {0}×{0} точек", *k))
                .small()
                .weak(),
        );
        transform.x = transform.x.round();
        transform.y = transform.y.round();
        ui.horizontal(|ui| {
            if ui.button("Заменить файл…").clicked() {
                app.replace_image_dialog(id);
            }
            if !paint.is_empty() && ui.button("Очистить мазки").clicked() {
                paint.clear();
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "paint-clear"));
            }
        });
        // Effects, dithering and crop do not apply: every source pixel is
        // printed as is (threshold 128).
        return;
    }

    if let Some(asset) = app.doc.asset(asset_id) {
        let factor = if asset.width > 0 {
            transform.w / asset.width as f32
        } else {
            1.0
        };
        if factor > 2.0 {
            ui.colored_label(
                Color32::from_rgb(255, 196, 70),
                "! сильный апскейл: возможна потеря деталей",
            );
        }
    }
    ui.horizontal(|ui| {
        if ui.button("Заменить файл…").clicked() {
            app.replace_image_dialog(id);
        }
        if !paint.is_empty() && ui.button("Очистить мазки").clicked() {
            paint.clear();
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "paint-clear"));
        }
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Эффекты").strong());
    let changed = effects_sliders(ui, effects);
    if changed {
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "effects"));
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("Фото").clicked() {
            *effects = EffectStack::default();
            *nearest = false;
            *quant = QuantSettings::FloydSteinberg { strength: 1.0 };
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "preset"));
        }
        if ui.small_button("Текст/документ").clicked() {
            *effects = EffectStack::default();
            *nearest = false;
            *quant = QuantSettings::Threshold { threshold: 140 };
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "preset"));
        }
        if ui.small_button("Логотип").clicked() {
            *effects = EffectStack::default();
            *nearest = false;
            *quant = QuantSettings::Atkinson { strength: 1.0 };
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "preset"));
        }
        if ui.small_button("Пиксель-арт").clicked() {
            *effects = EffectStack::default();
            *nearest = true;
            *quant = QuantSettings::Threshold { threshold: 100 };
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "preset"));
        }
        if ui.small_button("Сброс").clicked() {
            *effects = EffectStack::default();
            *nearest = false;
            *quant = QuantSettings::default();
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "preset"));
        }
    });

    if ui
        .checkbox(nearest, "nearest (без сглаживания, для пиксель-арта)")
        .changed()
    {
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "nearest"));
    }

    ui.add_space(4.0);
    ui.label(RichText::new("Квантование").strong());
    let mut kind_idx = match quant {
        QuantSettings::Threshold { .. } => 0,
        QuantSettings::FloydSteinberg { .. } => 1,
        QuantSettings::Atkinson { .. } => 2,
        QuantSettings::Bayer {
            size: BayerSize::N4,
            ..
        } => 3,
        QuantSettings::Bayer {
            size: BayerSize::N8,
            ..
        } => 4,
    };
    ui.horizontal(|ui| {
        let method_caption = ui.label("Метод:");
        egui::ComboBox::from_id_salt("quant_kind")
            .selected_text(quant.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut kind_idx, 0, "Порог");
                ui.selectable_value(&mut kind_idx, 1, "Floyd–Steinberg");
                ui.selectable_value(&mut kind_idx, 2, "Atkinson");
                ui.selectable_value(&mut kind_idx, 3, "Bayer 4×4");
                ui.selectable_value(&mut kind_idx, 4, "Bayer 8×8");
            })
            .response
            .labelled_by(method_caption.id);
    });
    let current_idx = match quant {
        QuantSettings::Threshold { .. } => 0,
        QuantSettings::FloydSteinberg { .. } => 1,
        QuantSettings::Atkinson { .. } => 2,
        QuantSettings::Bayer {
            size: BayerSize::N4,
            ..
        } => 3,
        QuantSettings::Bayer {
            size: BayerSize::N8,
            ..
        } => 4,
    };
    if kind_idx != current_idx {
        *quant = match kind_idx {
            0 => QuantSettings::Threshold { threshold: 128 },
            1 => QuantSettings::FloydSteinberg { strength: 1.0 },
            2 => QuantSettings::Atkinson { strength: 1.0 },
            3 => QuantSettings::Bayer {
                size: BayerSize::N4,
                strength: 1.0,
            },
            _ => QuantSettings::Bayer {
                size: BayerSize::N8,
                strength: 1.0,
            },
        };
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "quant"));
    }
    match quant {
        QuantSettings::Threshold { threshold } => {
            let mut t = *threshold as f32;
            if ui
                .add(egui::Slider::new(&mut t, 1.0..=254.0).text("порог"))
                .changed()
            {
                *threshold = t.round() as u8;
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "quant-threshold"));
            }
        }
        QuantSettings::FloydSteinberg { strength }
        | QuantSettings::Atkinson { strength }
        | QuantSettings::Bayer { strength, .. } => {
            if ui
                .add(egui::Slider::new(strength, 0.0..=1.0).text("сила дизеринга"))
                .changed()
            {
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "quant-strength"));
            }
        }
    }

    ui.add_space(4.0);
    ui.label(RichText::new("Обрезка (crop)").strong());
    let mut has_crop = crop.is_some();
    if ui.checkbox(&mut has_crop, "обрезать края").changed() {
        if has_crop {
            let (w, h) = app
                .doc
                .asset(asset_id)
                .map(|a| (a.width as f32, a.height as f32))
                .unwrap_or((100.0, 100.0));
            *crop = Some(Crop {
                x: 0.0,
                y: 0.0,
                w,
                h,
            });
        } else {
            *crop = None;
        }
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "crop"));
    }
    if let Some(c) = crop {
        egui::Grid::new("crop_grid").num_columns(2).show(ui, |ui| {
            ui.label("X px:");
            if ui.add(util::number_drag(&mut c.x).speed(1.0)).changed() {
                *edited = true;
            }
            ui.label("Y px:");
            if ui.add(util::number_drag(&mut c.y).speed(1.0)).changed() {
                *edited = true;
            }
            ui.label("Ш px:");
            if ui
                .add(util::number_drag(&mut c.w).speed(1.0).range(1.0..=20000.0))
                .changed()
            {
                *edited = true;
            }
            ui.label("В px:");
            if ui
                .add(util::number_drag(&mut c.h).speed(1.0).range(1.0..=20000.0))
                .changed()
            {
                *edited = true;
            }
            ui.end_row();
        });
        *edit_key = Some(CoalesceKey::new(Some(id), "crop-values"));
    }
}

fn effects_sliders(ui: &mut Ui, fx: &mut EffectStack) -> bool {
    let mut changed = false;
    changed |= ui
        .add(egui::Slider::new(&mut fx.brightness, -1.0..=1.0).text("яркость"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut fx.contrast, -1.0..=1.0).text("контраст"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut fx.gamma, 0.2..=3.0).text("гамма"))
        .changed();
    changed |= ui.checkbox(&mut fx.invert, "инверсия").changed();
    if fx != &EffectStack::default() && ui.small_button("Сбросить эффекты").clicked()
    {
        *fx = EffectStack::default();
        changed = true;
    }
    changed
}

// Параметры — cohesion по одной правке текста; обёртка из struct только
// добавит косвенности, выигрыша для читаемости не даст.
#[expect(
    clippy::too_many_arguments,
    reason = "cohesive text-edit parameters, single call site"
)]
fn text_properties(
    app: &mut App,
    ui: &mut Ui,
    id: u64,
    transform_w: f32,
    text: &mut TextObject,
    dpi: f32,
    edited: &mut bool,
    edit_key: &mut Option<CoalesceKey>,
) {
    let content_caption = ui.label("Содержимое:");
    let resp = ui
        .add(
            egui::TextEdit::multiline(&mut text.content)
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .hint_text("Введите текст…"),
        )
        .labelled_by(content_caption.id);
    if resp.changed() {
        *edited = true;
        *edit_key = Some(CoalesceKey::new(Some(id), "text-content"));
    }
    if app.focus_text_request {
        resp.request_focus();
        app.focus_text_request = false;
    }

    ui.horizontal(|ui| {
        ui.label("Гарнитура:");
        let families = app.font_families.clone();
        let mut search = app.font_search.clone();
        let mut selected = text.family.clone();
        font_combo(ui, &mut app.fonts, &families, &mut search, &mut selected);
        app.font_search = search;
        if selected != text.family {
            text.family = selected;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "text-font"));
        }
    });
    ui.horizontal(|ui| {
        ui.label("Начертание:");
        let mut style = text.style;
        egui::ComboBox::from_id_salt("font_style")
            .selected_text(style.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut style, FontStyle::Regular, FontStyle::Regular.label());
                ui.selectable_value(&mut style, FontStyle::Bold, FontStyle::Bold.label());
                ui.selectable_value(&mut style, FontStyle::Italic, FontStyle::Italic.label());
                ui.selectable_value(
                    &mut style,
                    FontStyle::BoldItalic,
                    FontStyle::BoldItalic.label(),
                );
            });
        if style != text.style {
            text.style = style;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "text-style"));
        }
    });

    // Height in mm.
    ui.horizontal(|ui| {
        ui.label("Высота строки:");
        let mut h_mm = util::dots_to_mm(text.height_dots, dpi);
        let r = ui.add(
            util::number_drag(&mut h_mm)
                .speed(0.05)
                .suffix(" мм")
                .range(0.2..=200.0),
        );
        if r.changed() {
            text.height_dots = util::mm_to_dots(h_mm, dpi).max(1.0);
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "text-height"));
        }
        ui.label(
            RichText::new(format!("({:.0} px)", text.height_dots))
                .small()
                .weak(),
        );
        let min_mm = util::dots_to_mm(app.config.config.editor.min_text_height_dots.max(1.0), dpi);
        if h_mm < min_mm {
            ui.colored_label(
                Color32::from_rgb(255, 196, 70),
                format!("< минимума {min_mm:.1} мм — текст может быть нечитаем"),
            );
        }
    });

    ui.horizontal(|ui| {
        let mut auto = text.block_width_dots.is_none();
        if ui.checkbox(&mut auto, "Ширина блока: авто").changed() {
            text.block_width_dots = if auto {
                None
            } else {
                Some(transform_w.max(1.0))
            };
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "text-width"));
        }
        if let Some(bw) = &mut text.block_width_dots {
            let mut w = *bw;
            if length_drag(ui, &mut w, dpi, app.units, 0.2) {
                *bw = w.max(1.0);
                *edited = true;
                *edit_key = Some(CoalesceKey::new(Some(id), "text-width"));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Выравнивание:");
        let mut align = text.align;
        egui::ComboBox::from_id_salt("text_align")
            .selected_text(match align {
                Align::Left => "слева",
                Align::Center => "центр",
                Align::Right => "справа",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut align, Align::Left, "слева");
                ui.selectable_value(&mut align, Align::Center, "центр");
                ui.selectable_value(&mut align, Align::Right, "справа");
            });
        if align != text.align {
            text.align = align;
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "text-align"));
        }
        ui.checkbox(&mut text.wrap, "перенос")
            .on_hover_text("Перенос строк по ширине блока");
        if ui
            .add(
                util::number_drag(&mut text.line_spacing)
                    .speed(0.02)
                    .range(0.6..=3.0)
                    .prefix("межстрочный ×"),
            )
            .changed()
        {
            *edited = true;
            *edit_key = Some(CoalesceKey::new(Some(id), "line-spacing"));
        }
    });
}

fn font_combo(
    ui: &mut Ui,
    fonts: &mut crate::fonts::FontPreview,
    families: &[String],
    search: &mut String,
    selected: &mut String,
) {
    egui::ComboBox::from_id_salt("font_combo")
        .width(190.0)
        .selected_text(preview_text(ui, fonts, selected))
        .show_ui(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("поиск шрифта…")
                    .desired_width(180.0),
            );
            let needle = search.to_lowercase();
            let mut shown = 0usize;
            for fam in families {
                if !needle.is_empty() && !fam.to_lowercase().contains(&needle) {
                    continue;
                }
                let family = fonts.ensure(ui.ctx(), fam);
                let text = RichText::new(fam).family(family);
                if ui.selectable_label(*selected == *fam, text).clicked() {
                    *selected = fam.clone();
                    ui.close();
                }
                shown += 1;
                if shown >= 40 {
                    ui.label(RichText::new("… уточните запрос").small().weak());
                    break;
                }
            }
        });
}

fn preview_text(ui: &Ui, fonts: &mut crate::fonts::FontPreview, family: &str) -> RichText {
    let fam = fonts.ensure(ui.ctx(), family);
    RichText::new(family).family(fam)
}

fn format_length(dots: f32, dpi: f32, units: Units) -> String {
    match units {
        Units::Mm => format!("{:.1} мм", util::dots_to_mm(dots, dpi)),
        Units::Dots => format!("{dots:.0} px"),
    }
}

fn length_drag(ui: &mut Ui, dots: &mut f32, dpi: f32, units: Units, speed_mm: f32) -> bool {
    match units {
        Units::Mm => {
            let mut mm = util::dots_to_mm(*dots, dpi);
            let r = ui.add(
                util::number_drag(&mut mm)
                    .speed(speed_mm)
                    .suffix(" мм")
                    .max_decimals(2),
            );
            if r.changed() {
                *dots = util::mm_to_dots(mm, dpi);
                true
            } else {
                false
            }
        }
        Units::Dots => {
            let mut px = *dots;
            let r = ui.add(
                util::number_drag(&mut px)
                    .speed(1.0)
                    .suffix(" px")
                    .max_decimals(1),
            );
            if r.changed() {
                *dots = px;
                true
            } else {
                false
            }
        }
    }
}

// ======================================================================
// Bottom status bar
// ======================================================================
pub fn bottom_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::bottom("status_bar_bottom")
        .exact_height(26.0)
        .show(ctx, |ui| {
            // Two disjoint zones with explicit rects: a long left label can no
            // longer run under the right-aligned project name.
            let full = ui.available_rect_before_wrap();
            let right_w = (full.width() * 0.5).clamp(380.0, 560.0);
            let split = full.right() - right_w;
            let left_rect = egui::Rect::from_min_max(full.min, egui::pos2(split, full.max.y));
            let right_rect = egui::Rect::from_min_max(egui::pos2(split, full.min.y), full.max);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_clip_rect(left_rect);
                    // Left zone: size, tape/progress and clipping warnings.
                    ui.label(format!(
                        "{} × {} px · {:.1} × {:.1} мм",
                        app.paper_width_dots(),
                        app.doc.canvas_height_dots,
                        app.paper_width_mm(),
                        app.canvas_height_mm()
                    ));
                    ui.separator();
                    let mm = util::tape_length_mm(app.doc.canvas_height_dots, app.dpi());
                    if let Some((sent, total)) = app.print_progress {
                        let pct = if total > 0 {
                            sent as f32 * 100.0 / total as f32
                        } else {
                            0.0
                        };
                        let design_rows = if app.print_design_rows > 0 {
                            app.print_design_rows
                        } else {
                            app.doc.canvas_height_dots
                        };
                        let sent_design = util::progress_design_rows(design_rows, sent, total);
                        let sent_mm = util::tape_length_mm(sent_design, app.dpi());
                        ui.label(format!(
                            "печать: {sent}/{total} строк ({pct:.0}%), {:.1} см",
                            sent_mm / 10.0
                        ));
                    } else {
                        ui.label(format!("лента ≈ {:.1} см", mm / 10.0));
                    }
                    ui.separator();
                    let outside = app.clipped_object_ids().len();
                    if outside > 0 {
                        ui.colored_label(
                            icons::WARN,
                            format!("! {outside} объект(ов) обрезано бумагой"),
                        );
                    }
                    if app
                        .rendered
                        .as_ref()
                        .map(|r| {
                            r.warnings
                                .iter()
                                .any(|w| matches!(w, RenderWarning::DenseInk { .. }))
                        })
                        .unwrap_or(false)
                    {
                        ui.colored_label(icons::WARN, "! очень тёмная область");
                    }
                },
            );
            // Right zone (its own rect): units, selection, project name.
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.set_clip_rect(right_rect);
                    ui.selectable_value(&mut app.units, Units::Dots, "точки");
                    ui.selectable_value(&mut app.units, Units::Mm, "мм");
                    let sel = app.selection.len();
                    if sel > 0 {
                        ui.separator();
                        ui.label(format!("выбрано: {sel}"));
                    }
                    ui.separator();
                    if let Some(path) = &app.file_path {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let star = if app.dirty { "*" } else { "" };
                        let shown = if name.chars().count() > 28 {
                            format!("{}…", name.chars().take(27).collect::<String>())
                        } else {
                            name.into_owned()
                        };
                        ui.label(format!("{shown}{star}"))
                            .on_hover_text(path.display().to_string());
                    } else if app.dirty {
                        ui.label("несохранённый проект *");
                    }
                    if app.render_busy {
                        ui.label(RichText::new("пересчёт…").small().weak());
                    }
                },
            );
        });
}

// ======================================================================
// Toasts
// ======================================================================
pub fn toasts(app: &mut App, ctx: &egui::Context) {
    app.toasts
        .retain(|t| t.created.elapsed() < std::time::Duration::from_secs(4));
    if app.toasts.is_empty() {
        return;
    }
    let screen = ctx.screen_rect();
    let mut offset = 0.0;
    let toasts: Vec<(String, bool)> = app
        .toasts
        .iter()
        .map(|t| (t.text.clone(), t.error))
        .collect();
    for (text, error) in toasts {
        let rect = egui::Rect::from_min_size(
            egui::Pos2::new(screen.right() - 360.0, screen.bottom() - 80.0 - offset),
            egui::vec2(340.0, 34.0),
        );
        let bg = if error {
            Color32::from_rgb(90, 30, 30)
        } else {
            Color32::from_rgb(30, 50, 38)
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new(("toast", offset as i32)),
        ));
        painter.rect_filled(rect, 6.0, bg);
        painter.text(
            rect.left_center() + egui::vec2(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(13.0),
            Color32::from_gray(230),
        );
        offset += 40.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cprint_doc::{MicroQrVersion, QrEcLevel};

    #[test]
    fn qr_option_rows_stay_visible_but_disable_inapplicable_choices() {
        let data_matrix = CodeObject::default();
        let qr_items = qr_option_items(&data_matrix, CodeSymbology::Qr, true);
        assert_eq!(qr_items.len(), 4);
        assert!(qr_items.iter().all(|item| !item.2));
        let micro_items = qr_option_items(&data_matrix, CodeSymbology::MicroQr, true);
        assert_eq!(micro_items.len(), 11);
        assert!(micro_items.iter().all(|item| !item.2));
        assert_eq!(selected_qr_option(&data_matrix, CodeSymbology::Qr), None);

        let qr = CodeObject {
            symbology: CodeSymbology::Qr,
            ..Default::default()
        };
        assert!(qr_option_items(&qr, CodeSymbology::Qr, true)
            .iter()
            .all(|item| item.2));
        assert_eq!(
            selected_qr_option(&qr, CodeSymbology::Qr),
            Some(QrCodeOption::QrM)
        );

        let micro = CodeObject {
            symbology: CodeSymbology::MicroQr,
            ..Default::default()
        };
        assert_eq!(
            selected_qr_option(&micro, CodeSymbology::MicroQr),
            Some(QrCodeOption::MicroAutoM)
        );
        assert_eq!(
            selected_qr_option(
                &CodeObject {
                    qr_ec_level: QrEcLevel::Q,
                    micro_qr_version: MicroQrVersion::M2,
                    ..micro
                },
                CodeSymbology::MicroQr
            ),
            None,
            "an incompatible legacy pair must not highlight a valid mode"
        );
    }

    #[test]
    fn m1_mode_is_disabled_for_non_numeric_payload() {
        let mut code = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "HELLO".into(),
            ..Default::default()
        };
        let m1_enabled = |code: &CodeObject| {
            qr_option_items(code, CodeSymbology::MicroQr, true)
                .into_iter()
                .find(|item| item.0 == QrCodeOption::MicroM1)
                .unwrap()
                .2
        };
        assert!(!m1_enabled(&code));
        code.input = "12345".into();
        code.input_format = cprint_doc::CodeInputFormat::Text;
        assert!(m1_enabled(&code));
    }

    #[test]
    fn applying_an_option_uses_one_undo_key_per_symbology() {
        let mut code = CodeObject {
            symbology: CodeSymbology::Qr,
            ..Default::default()
        };
        let mut edited = false;
        let mut key = None;

        apply_qr_option(&mut code, QrCodeOption::MicroM4Q, 7, &mut edited, &mut key);
        assert!(!edited);
        assert!(key.is_none());

        apply_qr_option(&mut code, QrCodeOption::QrQ, 7, &mut edited, &mut key);
        assert!(edited);
        assert_eq!(key.as_ref().unwrap().property, "code-qr-ec");
        assert_eq!(code.qr_ec_level, QrEcLevel::Q);

        edited = false;
        key = None;
        code.symbology = CodeSymbology::MicroQr;
        apply_qr_option(&mut code, QrCodeOption::MicroM2M, 7, &mut edited, &mut key);
        assert!(edited);
        assert_eq!(key.as_ref().unwrap().property, "code-micro-mode");
        assert_eq!(code.qr_ec_level, QrEcLevel::M);
        assert_eq!(code.micro_qr_version, MicroQrVersion::M2);
    }

    #[test]
    fn m1_is_one_mode_for_legacy_levels_and_loses_highlight_when_inapplicable() {
        let legacy = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "12345".into(),
            input_format: cprint_doc::CodeInputFormat::Text,
            qr_ec_level: QrEcLevel::L,
            micro_qr_version: MicroQrVersion::M1,
            ..Default::default()
        };
        assert_eq!(
            selected_qr_option(&legacy, CodeSymbology::MicroQr),
            Some(QrCodeOption::MicroM1)
        );
        let mut same = legacy.clone();
        assert!(!same.apply_qr_option(QrCodeOption::MicroM1));
        assert_eq!(same.qr_ec_level, QrEcLevel::L);

        let mut non_numeric = legacy;
        non_numeric.input = "HELLO".into();
        assert_eq!(
            selected_qr_option(&non_numeric, CodeSymbology::MicroQr),
            None
        );
        assert!(!QrCodeOption::MicroM1.enabled_for(&non_numeric));
    }

    #[test]
    fn disabled_hints_use_the_disabled_tooltip_api() {
        assert_eq!(hint_kind(true, "подсказка"), HintKind::Enabled);
        assert_eq!(hint_kind(false, "подсказка"), HintKind::Disabled);
        assert_eq!(hint_kind(false, ""), HintKind::None);
    }

    #[test]
    fn data_matrix_symbol_rows_are_scoped_to_data_matrix() {
        let items = data_matrix_symbol_items();
        assert_eq!(items.len(), 7);
        assert_eq!(items[0].0, DataMatrixSymbol::Square);
        assert_eq!(items[0].1, "Квадрат (авто)");
        for (symbol, label, enabled, _) in items {
            assert!(enabled);
            assert_eq!(label, symbol.label());
        }
        // The shape row is guarded by symbology in code_properties; QR and
        // Micro QR keep their own option rows and ignore this field entirely.
        let mut code = CodeObject {
            symbology: CodeSymbology::Qr,
            data_matrix_symbol: DataMatrixSymbol::Rect8x18,
            ..Default::default()
        };
        assert!(code.settings_error().is_none());
        code.symbology = CodeSymbology::MicroQr;
        assert!(code.settings_error().is_none());
    }

    #[test]
    fn symbology_row_shows_every_implemented_type() {
        let items = symbology_items();
        let shown: Vec<CodeSymbology> = items.iter().map(|item| item.0).collect();
        assert_eq!(
            shown,
            vec![
                CodeSymbology::DataMatrix,
                CodeSymbology::Qr,
                CodeSymbology::MicroQr,
                CodeSymbology::Pdf417,
                CodeSymbology::MicroPdf417,
                CodeSymbology::Code128,
                CodeSymbology::Aztec,
            ]
        );
        assert!(items.iter().all(|item| item.2));
        assert_eq!(default_quiet_zone(CodeSymbology::Code128), 10);
        assert_eq!(default_quiet_zone(CodeSymbology::Qr), 1);
    }

    #[test]
    fn property_captions_are_capitalized_and_unique() {
        use cprint_doc::CodePrefix;
        for (raw, expected) in [
            ("имя", "Имя:"),
            ("адрес", "Адрес:"),
            ("SSID", "SSID:"),
            ("номер", "Номер:"),
            ("URL", "URL:"),
            ("данные", "Данные:"),
        ] {
            assert_eq!(caption(raw), expected);
        }
        for prefix in [
            CodePrefix::None,
            CodePrefix::VCard,
            CodePrefix::Mailto,
            CodePrefix::Wifi,
            CodePrefix::Tel,
            CodePrefix::Url,
        ] {
            let primary = caption(prefix.primary_label());
            for (_, label, _) in prefix.fields() {
                assert_ne!(primary, caption(label), "{prefix:?}");
            }
        }
    }

    #[test]
    fn object_list_drop_order_covers_the_whole_list() {
        // Display order is topmost-first: doc order [1, 2, 3] shows [3, 2, 1].
        let display = [3u64, 2, 1];
        let centers = [(3u64, 10.0f32), (2, 30.0), (1, 50.0)];
        // Below the last row: the dragged object goes to the bottom.
        assert_eq!(
            compute_drop_order(&display, 3, &centers, 100.0),
            vec![3, 1, 2]
        );
        // Above the first row: top of the display, top of the document.
        assert_eq!(
            compute_drop_order(&display, 1, &centers, 0.0),
            vec![2, 3, 1]
        );
        // Between rows 3 and 2.
        assert_eq!(
            compute_drop_order(&display, 1, &centers, 20.0),
            vec![2, 1, 3]
        );
    }
}
