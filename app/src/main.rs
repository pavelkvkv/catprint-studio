//! CatPrint Studio — desktop editor for YHK/WalkPrint thermal printers.

#![allow(dead_code)]

mod app;
mod calibration;
mod canvas;
mod clipboard;
mod dialogs;
mod fonts;
mod icons;
mod panels;
mod render_worker;
mod state;
mod updater;
mod util;

use std::sync::{Arc, Mutex};

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[derive(Clone)]
struct FileWriter(Arc<Mutex<std::fs::File>>);

impl std::io::Write for FileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.0.lock() {
            Ok(mut f) => f.write(buf),
            Err(_) => Ok(buf.len()),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self.0.lock() {
            Ok(mut f) => f.flush(),
            Err(_) => Ok(()),
        }
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for FileWriter {
    type Writer = FileWriter;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn init_logging() {
    let dir = dirs::state_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("catprint-studio");
    let _ = std::fs::create_dir_all(&dir);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("catprint-studio.log"))
        .ok();

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,catprint_studio=debug"));

    let stderr_layer = tracing_subscriber::fmt::layer().with_ansi(true);
    let registry = tracing_subscriber::registry()
        .with(env_filter)
        .with(stderr_layer);

    if let Some(file) = file {
        let file_layer = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(FileWriter(Arc::new(Mutex::new(file))));
        registry.with(file_layer).init();
    } else {
        registry.init();
    }
}

fn main() -> eframe::Result<()> {
    init_logging();
    tracing::info!("CatPrint Studio starting (Wayland-first, eframe/egui)");
    // Opened from a file manager or the command line: the first positional
    // argument is a `.cprint` project (desktop entry passes `%F`).
    let initial_project = std::env::args()
        .nth(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(std::path::PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("catprint-studio")
            .with_title("CatPrint Studio")
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size([980.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "CatPrint Studio",
        options,
        Box::new(move |cc| {
            let mut app = state::App::new(cc);
            if let Some(path) = initial_project.clone() {
                app.request_open_path(Some(path));
            }
            Ok(Box::new(app))
        }),
    )
}
