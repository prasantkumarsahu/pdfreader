//! PDF Reader — a fast, open-source PDF reader and editor.

// Hide the console window in release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(feature = "local-ai")]
mod ai;
mod app;
mod commands;
mod create;
mod document;
mod platform;
mod settings;
mod tools;
mod ui;
mod util;

use std::path::PathBuf;

fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_env("PDFREADER_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,wgpu=warn,eframe=warn"));
    let file = platform::data_dir().and_then(|d| {
        std::fs::create_dir_all(&d).ok()?;
        std::fs::File::create(d.join("pdfreader.log")).ok()
    });
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    match file {
        Some(f) => builder.with_writer(std::sync::Mutex::new(f)).init(),
        None => builder.init(),
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("{info}\n\n{}", std::backtrace::Backtrace::force_capture());
        tracing::error!("panic: {msg}");
        if let Some(dir) = platform::data_dir() {
            let _ = std::fs::write(dir.join("crash.log"), &msg);
        }
        default(info);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("PDF Reader crashed")
            .set_description(format!(
                "Sorry, something went wrong and PDF Reader has to close.\n\n{info}\n\nA crash log was written to the application data folder."
            ))
            .show();
    }));
}

fn app_icon() -> egui::IconData {
    const PNG: &[u8] = include_bytes!("../../../assets/icon.png");
    match image::load_from_memory(PNG) {
        Ok(img) => {
            let img = img.into_rgba8();
            let (width, height) = img.dimensions();
            egui::IconData {
                rgba: img.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData::default(),
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("pdfreader {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Usage: pdfreader [FILE.pdf ...]\n\nOpens the given PDF files in tabs.\nSet PDFREADER_LOG=debug for verbose logs."
        );
        return Ok(());
    }
    init_logging();
    install_panic_hook();
    let files: Vec<PathBuf> = args
        .into_iter()
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .collect();
    let pdfium = platform::bundled_pdfium();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PDF Reader")
            .with_app_id("pdfreader")
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([640.0, 420.0])
            .with_drag_and_drop(true)
            .with_icon(app_icon()),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "pdfreader",
        options,
        Box::new(move |cc| Ok(Box::new(app::ReaderApp::new(cc, files, pdfium)))),
    )
}
