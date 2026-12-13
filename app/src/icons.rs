//! Phosphor icon helpers: font installation, palette and button widgets.

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{Color32, FontFamily, Response, RichText, Ui};

/// Phosphor glyph constants (`icons::ph::PENCIL`, …).
pub use egui_phosphor::regular as ph;

/// Selection accent (blue) used for selected toggles and primary actions.
pub const ACCENT: Color32 = Color32::from_rgb(45, 120, 180);
pub const OK: Color32 = Color32::from_rgb(110, 210, 120);
pub const WARN: Color32 = Color32::from_rgb(255, 196, 70);
pub const ERR: Color32 = Color32::from_rgb(235, 100, 100);
pub const MUTED: Color32 = Color32::from_gray(140);

/// Install the Phosphor Regular font as a lowest-priority fallback for the
/// proportional family. `add_font` keeps dynamically loaded preview fonts
/// (fonts.rs) intact, unlike `set_fonts`.
pub fn install(ctx: &egui::Context) {
    ctx.add_font(FontInsert::new(
        "phosphor",
        egui_phosphor::Variant::Regular.font_data(),
        vec![InsertFontFamily {
            family: FontFamily::Proportional,
            priority: FontPriority::Lowest,
        }],
    ));
}

/// Frameless icon button.
pub fn icon(ui: &mut Ui, glyph: &str, size: f32) -> Response {
    ui.add(
        egui::Button::new(RichText::new(glyph).size(size))
            .frame(false)
            .min_size(egui::vec2(size * 1.4, size * 1.4)),
    )
}

/// Icon button that can be disabled.
pub fn icon_button(ui: &mut Ui, glyph: &str, size: f32, enabled: bool) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(glyph).size(size))
            .frame(false)
            .min_size(egui::vec2(size * 1.4, size * 1.4)),
    )
}

/// Icon toggle: selected state is highlighted with the accent fill.
pub fn icon_toggle(ui: &mut Ui, glyph: &str, size: f32, selected: bool) -> Response {
    let mut button = egui::Button::new(RichText::new(glyph).size(size))
        .min_size(egui::vec2(size * 1.4, size * 1.4));
    if selected {
        button = button.fill(ACCENT).stroke(egui::Stroke::NONE);
    }
    ui.add(button)
}

/// Tooltip text in egui markdown: `**Title** (Ctrl+Z)` on the first line.
pub fn tip(title: &str, keys: Option<&str>, desc: &str) -> String {
    let header = match keys {
        Some(k) => format!("**{title}** ({k})"),
        None => format!("**{title}**"),
    };
    if desc.is_empty() {
        header
    } else {
        format!("{header}\n{desc}")
    }
}
