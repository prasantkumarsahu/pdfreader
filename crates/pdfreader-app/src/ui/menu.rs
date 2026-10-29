//! Main menu bar.

use egui::{Button, Ui};

use crate::app::ReaderApp;
use crate::commands::{Command, shortcut_text};
use crate::settings::{ReadingMode, Theme};
use crate::tools::{Tool, ToolGroup};

fn item(app: &mut ReaderApp, ui: &mut Ui, cmd: Command, enabled: bool) {
    let text = shortcut_text(ui.ctx(), cmd);
    if ui
        .add_enabled(enabled, Button::new(cmd.label()).shortcut_text(text))
        .clicked()
    {
        app.queue(cmd);
        ui.close();
    }
}

pub fn menu_bar(app: &mut ReaderApp, ui: &mut Ui) {
    let doc = app.tab().is_some_and(|t| t.is_loaded());
    let (can_undo, can_redo, undo_label, redo_label) = app
        .tab()
        .map(|t| {
            (
                t.edit.undo.is_some(),
                t.edit.redo.is_some(),
                t.edit.undo,
                t.edit.redo,
            )
        })
        .unwrap_or_default();

    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            ui.menu_button("New", |ui| {
                item(app, ui, Command::NewBlank, true);
                item(app, ui, Command::CreateFromFiles, true);
                item(app, ui, Command::CreateFromClipboard, true);
            });
            item(app, ui, Command::Open, true);
            ui.menu_button("Open recent", |ui| {
                if app.settings.recent.is_empty() {
                    ui.weak("No recent files");
                }
                let recent: Vec<_> = app.settings.recent.iter().cloned().enumerate().collect();
                for (i, p) in recent {
                    if ui.button(p.display().to_string()).clicked() {
                        app.queue(Command::OpenRecent(i));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Clear list").clicked() {
                    app.settings.recent.clear();
                    ui.close();
                }
            });
            ui.separator();
            item(app, ui, Command::Save, doc);
            item(app, ui, Command::SaveAs, doc);
            item(app, ui, Command::Reload, doc);
            ui.separator();
            item(app, ui, Command::ExportPng, doc);
            item(app, ui, Command::ExtractPages, doc);
            item(app, ui, Command::SplitDocument, doc);
            item(app, ui, Command::MergeFiles, true);
            ui.separator();
            item(app, ui, Command::Print, doc);
            item(app, ui, Command::Properties, doc);
            ui.separator();
            item(app, ui, Command::CloseTab, doc);
            item(app, ui, Command::Quit, true);
        });

        ui.menu_button("Edit", |ui| {
            let undo = undo_label.map_or("Undo".to_string(), |l| format!("Undo {l}"));
            let redo = redo_label.map_or("Redo".to_string(), |l| format!("Redo {l}"));
            if ui
                .add_enabled(
                    can_undo,
                    Button::new(undo).shortcut_text(shortcut_text(ui.ctx(), Command::Undo)),
                )
                .clicked()
            {
                app.queue(Command::Undo);
                ui.close();
            }
            if ui
                .add_enabled(
                    can_redo,
                    Button::new(redo).shortcut_text(shortcut_text(ui.ctx(), Command::Redo)),
                )
                .clicked()
            {
                app.queue(Command::Redo);
                ui.close();
            }
            ui.separator();
            item(app, ui, Command::Copy, doc);
            item(app, ui, Command::SelectAll, doc);
            item(app, ui, Command::DeleteSelection, doc);
            ui.separator();
            item(app, ui, Command::Find, doc);
            item(app, ui, Command::FindNext, doc);
            item(app, ui, Command::FindPrev, doc);
            ui.separator();
            ui.label("Default author for annotations:");
            ui.text_edit_singleline(&mut app.settings.author_name);
        });

        ui.menu_button("View", |ui| {
            item(app, ui, Command::ZoomIn, doc);
            item(app, ui, Command::ZoomOut, doc);
            item(app, ui, Command::ActualSize, doc);
            item(app, ui, Command::FitWidth, doc);
            item(app, ui, Command::FitPage, doc);
            ui.separator();
            item(app, ui, Command::ViewContinuous, doc);
            item(app, ui, Command::ViewSingle, doc);
            item(app, ui, Command::ViewTwoPage, doc);
            ui.separator();
            item(app, ui, Command::ToggleSidebar, true);
            item(app, ui, Command::ToggleFullscreen, true);
            item(app, ui, Command::Presentation, doc);
            ui.separator();
            ui.menu_button("Reading mode", |ui| {
                let m = app.settings.reading_mode;
                for (mode, cmd) in [
                    (ReadingMode::Normal, Command::ReadingNormal),
                    (ReadingMode::Night, Command::ReadingNight),
                    (ReadingMode::Sepia, Command::ReadingSepia),
                ] {
                    if ui
                        .radio(m == mode, cmd.label().trim_start_matches("Reading mode: "))
                        .clicked()
                    {
                        app.queue(cmd);
                        ui.close();
                    }
                }
            });
            ui.menu_button("Theme", |ui| {
                for (t, label) in [
                    (Theme::System, "Follow system"),
                    (Theme::Light, "Light"),
                    (Theme::Dark, "Dark"),
                ] {
                    ui.radio_value(&mut app.settings.theme, t, label);
                }
            });
            ui.separator();
            ui.checkbox(
                &mut app.settings.restore_session,
                "Reopen documents on startup",
            );
        });

        ui.menu_button("Go", |ui| {
            item(app, ui, Command::NextPage, doc);
            item(app, ui, Command::PrevPage, doc);
            item(app, ui, Command::FirstPage, doc);
            item(app, ui, Command::LastPage, doc);
            item(app, ui, Command::GoToPage, doc);
            ui.separator();
            item(app, ui, Command::Back, doc);
            item(app, ui, Command::Forward, doc);
        });

        ui.menu_button("Annotate", |ui| {
            for t in Tool::ALL
                .iter()
                .copied()
                .filter(|t| t.group() == ToolGroup::Annotate)
            {
                item(app, ui, Command::Tool(t), doc);
            }
            ui.separator();
            item(app, ui, Command::FlattenForms, doc);
        });

        ui.menu_button("Edit PDF", |ui| {
            for t in Tool::ALL
                .iter()
                .copied()
                .filter(|t| t.group() == ToolGroup::Edit)
            {
                item(app, ui, Command::Tool(t), doc);
            }
            item(app, ui, Command::ApplyRedactions, doc);
            ui.separator();
            item(app, ui, Command::Watermark, doc);
            item(app, ui, Command::PageNumbers, doc);
            item(app, ui, Command::EditMetadata, doc);
        });

        ui.menu_button("Pages", |ui| {
            item(app, ui, Command::OrganizePages, doc);
            ui.separator();
            item(app, ui, Command::RotateCw, doc);
            item(app, ui, Command::RotateCcw, doc);
            item(app, ui, Command::InsertBlankPage, doc);
            item(app, ui, Command::InsertFromFile, doc);
            item(app, ui, Command::DuplicateCurrentPage, doc);
            item(app, ui, Command::DeleteCurrentPage, doc);
            ui.separator();
            item(app, ui, Command::ExtractPages, doc);
            item(app, ui, Command::SplitDocument, doc);
        });

        ui.menu_button("Help", |ui| {
            item(app, ui, Command::CommandPalette, true);
            item(app, ui, Command::Shortcuts, true);
            if ui.button("Report an issue…").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(concat!(
                    env!("CARGO_PKG_REPOSITORY"),
                    "/issues"
                )));
                ui.close();
            }
            item(app, ui, Command::About, true);
        });
    });
}
