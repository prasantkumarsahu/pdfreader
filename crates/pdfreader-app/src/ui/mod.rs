//! User interface.

pub mod dialogs;
pub mod icons;
pub mod inspector;
pub mod menu;
pub mod organizer;
pub mod palette;
pub mod sidebar;
pub mod style;
pub mod toolbar;
pub mod viewer;

use std::time::Duration;

use egui::{Align2, CentralPanel, Color32, Frame, Panel, RichText, Ui};

use crate::app::ReaderApp;
use crate::commands::Command;

pub fn draw(app: &mut ReaderApp, ui: &mut Ui) {
    let presenting = app.presentation.is_some();
    let loaded = app.tab().is_some_and(|t| t.is_loaded());

    if !presenting {
        Panel::top("menubar").show(ui, |ui| menu::menu_bar(app, ui));
        Panel::top("toolbar").show(ui, |ui| toolbar::toolbar(app, ui));
        if loaded {
            Panel::top("tool_strip").show(ui, |ui| toolbar::tool_strip(app, ui));
        }
        if !app.tabs.is_empty() {
            Panel::top("tabs")
                .frame(
                    Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(6, 2)),
                )
                .show(ui, |ui| toolbar::tab_bar(app, ui));
        }
        Panel::bottom("status").show(ui, |ui| toolbar::status_bar(app, ui));
        if app.settings.show_sidebar && loaded {
            Panel::left("sidebar")
                .resizable(true)
                .default_size(230.0)
                .min_size(160.0)
                .show(ui, |ui| sidebar::sidebar(app, ui));
        }
        let inspecting = app.tab().is_some_and(|t| t.selected.is_some());
        if inspecting && loaded {
            Panel::right("inspector")
                .resizable(true)
                .default_size(250.0)
                .show(ui, |ui| inspector::inspector(app, ui));
        }
    }

    let bg = if presenting {
        Color32::BLACK
    } else {
        ui.visuals().extreme_bg_color
    };
    CentralPanel::default()
        .frame(Frame::NONE.fill(bg))
        .show(ui, |ui| {
            if let Some(err) = app.engine_error.clone() {
                engine_missing(ui, &err);
                return;
            }
            match app.tab() {
                None => welcome(app, ui),
                Some(t) if t.info.is_none() => {
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Spinner::new().size(32.0));
                    });
                }
                Some(t) if t.organize => organizer::organizer(app, ui),
                Some(_) => {
                    if !presenting && app.tab().is_some_and(|t| t.search.visible) {
                        toolbar::search_bar(app, ui);
                    }
                    viewer::viewer(app, ui);
                }
            }
        });

    dialogs::show(app, ui.ctx());
    palette::show(app, ui.ctx());
    toasts(app, ui.ctx());
}

fn welcome(app: &mut ReaderApp, ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.18);
        ui.label(RichText::new(icons::FILE_PDF).size(64.0));
        ui.heading(RichText::new("PDF Reader").size(28.0).strong());
        ui.label("Open a PDF, or drop files anywhere in this window.");
        ui.add_space(12.0);
        if ui
            .add(
                egui::Button::new(
                    RichText::new(format!("{}  Open file…", icons::FOLDER_OPEN)).size(16.0),
                )
                .min_size(egui::vec2(180.0, 36.0)),
            )
            .clicked()
        {
            app.queue(Command::Open);
        }
        ui.add_space(4.0);
        if ui
            .button(format!("{}  Merge PDF files…", icons::FILES))
            .clicked()
        {
            app.queue(Command::MergeFiles);
        }
        ui.add_space(20.0);
        if !app.settings.recent.is_empty() {
            ui.label(RichText::new("Recent files").strong());
            ui.add_space(4.0);
            let recent: Vec<_> = app.settings.recent.iter().cloned().enumerate().collect();
            for (i, p) in recent.into_iter().take(10) {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let exists = p.exists();
                let r = ui
                    .add_enabled(exists, egui::Button::new(name).frame(false))
                    .on_hover_text(p.display().to_string());
                if r.clicked() {
                    app.queue(Command::OpenRecent(i));
                }
            }
        }
        ui.add_space(16.0);
        ui.weak(format!(
            "Press {} for all commands",
            crate::commands::shortcut_text(ui.ctx(), Command::CommandPalette)
        ));
    });
}

fn engine_missing(ui: &mut Ui, err: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.heading("The PDF engine could not be loaded");
        ui.add_space(8.0);
        ui.label(err);
        ui.add_space(8.0);
        ui.label("Reinstall the application, or place the PDFium library next to the executable.");
    });
}

fn toasts(app: &mut ReaderApp, ctx: &egui::Context) {
    const LIFETIME: Duration = Duration::from_secs(4);
    app.toasts
        .retain(|t| t.since.elapsed() < if t.error { LIFETIME * 2 } else { LIFETIME });
    if app.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            for t in app.toasts.iter().rev().take(4) {
                let fill = if t.error {
                    Color32::from_rgb(153, 27, 27)
                } else {
                    Color32::from_rgb(30, 41, 59)
                };
                Frame::popup(ui.style()).fill(fill).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(RichText::new(&t.text).color(Color32::WHITE));
                });
                ui.add_space(6.0);
            }
        });
}
