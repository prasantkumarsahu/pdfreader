//! Toolbar, tool strip, tab bar, search bar and status bar.

use egui::{Button, Color32, DragValue, RichText, TextEdit, Ui};
use pdf_core::StdFont;
use pdf_core::layout::{ViewMode, ZoomMode};

use crate::app::ReaderApp;
use crate::commands::{Command, shortcut_text};
use crate::settings::ReadingMode;
use crate::tools::{Tool, ToolGroup};
use crate::ui::icons;
use crate::util::{from_egui, to_egui};

fn icon_button(app: &mut ReaderApp, ui: &mut Ui, icon: &str, cmd: Command, enabled: bool) {
    let tip = {
        let s = shortcut_text(ui.ctx(), cmd);
        if s.is_empty() {
            cmd.label()
        } else {
            format!("{} ({s})", cmd.label())
        }
    };
    if ui
        .add_enabled(
            enabled,
            Button::new(RichText::new(icon).size(16.0)).frame(false),
        )
        .on_hover_text(tip)
        .clicked()
    {
        app.queue(cmd);
    }
}

pub fn toolbar(app: &mut ReaderApp, ui: &mut Ui) {
    let doc = app.tab().is_some_and(|t| t.is_loaded());
    ui.horizontal(|ui| {
        icon_button(app, ui, icons::FOLDER_OPEN, Command::Open, true);
        icon_button(
            app,
            ui,
            icons::FLOPPY_DISK,
            Command::Save,
            doc && app.tab().is_some_and(|t| t.edit.dirty),
        );
        icon_button(app, ui, icons::PRINTER, Command::Print, doc);
        ui.separator();
        icon_button(
            app,
            ui,
            icons::ARROW_U_UP_LEFT,
            Command::Undo,
            app.tab().is_some_and(|t| t.edit.undo.is_some()),
        );
        icon_button(
            app,
            ui,
            icons::ARROW_U_UP_RIGHT,
            Command::Redo,
            app.tab().is_some_and(|t| t.edit.redo.is_some()),
        );
        ui.separator();
        icon_button(app, ui, icons::SIDEBAR_SIMPLE, Command::ToggleSidebar, doc);
        icon_button(app, ui, icons::CARET_LEFT, Command::PrevPage, doc);

        if let Some(t) = app.tab_mut().filter(|t| t.is_loaded()) {
            let n = t.page_count();
            let mut page = t.current_page + 1;
            let r = ui.add(DragValue::new(&mut page).range(1..=n.max(1)).speed(0.1));
            if r.changed() {
                t.go_to(page - 1, None);
            }
            ui.label(format!("/ {n}"));
        }
        icon_button(app, ui, icons::CARET_RIGHT, Command::NextPage, doc);
        ui.separator();

        icon_button(
            app,
            ui,
            icons::MAGNIFYING_GLASS_MINUS,
            Command::ZoomOut,
            doc,
        );
        if let Some(t) = app.tab_mut().filter(|t| t.is_loaded()) {
            let z = t.layout.zoom;
            let label = match t.zoom {
                ZoomMode::FitWidth => format!("Fit width ({:.0}%)", z * 100.0),
                ZoomMode::FitPage => format!("Fit page ({:.0}%)", z * 100.0),
                ZoomMode::Custom(c) => format!("{:.0}%", c * 100.0),
            };
            egui::ComboBox::from_id_salt("zoom")
                .selected_text(label)
                .width(130.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut t.zoom, ZoomMode::FitWidth, "Fit width");
                    ui.selectable_value(&mut t.zoom, ZoomMode::FitPage, "Fit page");
                    ui.separator();
                    for z in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0] {
                        ui.selectable_value(
                            &mut t.zoom,
                            ZoomMode::Custom(z),
                            format!("{:.0}%", z * 100.0),
                        );
                    }
                });
        }
        icon_button(app, ui, icons::MAGNIFYING_GLASS_PLUS, Command::ZoomIn, doc);
        ui.separator();

        if let Some(t) = app.tab_mut().filter(|t| t.is_loaded()) {
            let before = t.view;
            ui.selectable_value(&mut t.view, ViewMode::Continuous, icons::ROWS)
                .on_hover_text("Continuous scroll");
            ui.selectable_value(&mut t.view, ViewMode::SinglePage, icons::FILE)
                .on_hover_text("Single page");
            ui.selectable_value(&mut t.view, ViewMode::TwoPage, icons::COLUMNS)
                .on_hover_text("Two-page spread");
            if t.view != before {
                let p = t.current_page;
                t.scroll_to_page(p);
            }
        }
        icon_button(app, ui, icons::ARROW_CLOCKWISE, Command::RotateCw, doc);
        ui.separator();

        let mode = app.settings.reading_mode;
        let (icon, next, tip) = match mode {
            ReadingMode::Normal => (
                icons::SUN,
                Command::ReadingNight,
                "Reading mode: normal (click for night)",
            ),
            ReadingMode::Night => (
                icons::MOON,
                Command::ReadingSepia,
                "Reading mode: night (click for sepia)",
            ),
            ReadingMode::Sepia => (
                icons::COFFEE,
                Command::ReadingNormal,
                "Reading mode: sepia (click for normal)",
            ),
        };
        if ui
            .add(Button::new(RichText::new(icon).size(16.0)).frame(false))
            .on_hover_text(tip)
            .clicked()
        {
            app.queue(next);
        }
        icon_button(app, ui, icons::PROJECTOR_SCREEN, Command::Presentation, doc);
        icon_button(app, ui, icons::SQUARES_FOUR, Command::OrganizePages, doc);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            icon_button(app, ui, icons::COMMAND, Command::CommandPalette, true);
            icon_button(app, ui, icons::MAGNIFYING_GLASS, Command::Find, doc);
        });
    });
}

pub fn tool_strip(app: &mut ReaderApp, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        let mut last_group = None;
        for t in Tool::ALL {
            if last_group.is_some_and(|g| g != t.group()) {
                ui.separator();
            }
            last_group = Some(t.group());
            let selected = app.tool == t;
            let key = t
                .shortcut()
                .map(|k| format!(" (Alt+{})", k.name()))
                .unwrap_or_default();
            if ui
                .add(Button::selectable(
                    selected,
                    RichText::new(t.icon()).size(15.0),
                ))
                .on_hover_text(format!("{}{key}", t.label()))
                .clicked()
            {
                app.queue(Command::Tool(if selected { Tool::Select } else { t }));
            }
        }
        ui.separator();
        tool_options(app, ui);
    });
}

fn color_button(ui: &mut Ui, c: &mut pdf_core::Color) {
    let mut ec = to_egui(*c);
    if ui.color_edit_button_srgba(&mut ec).changed() {
        *c = from_egui(ec);
    }
}

fn tool_options(app: &mut ReaderApp, ui: &mut Ui) {
    let tools = &mut app.settings.tools;
    match app.tool {
        t if t.markup().is_some() => {
            ui.label("Color");
            color_button(ui, &mut tools.highlight);
            ui.weak("Drag across text");
        }
        Tool::Ink | Tool::Signature => {
            ui.label("Color");
            color_button(ui, &mut tools.ink);
            ui.add(
                DragValue::new(&mut tools.ink_width)
                    .range(0.5..=20.0)
                    .speed(0.1)
                    .suffix(" pt"),
            );
            if app.tool == Tool::Signature {
                if ui.button("Edit signature…").clicked() {
                    app.dialog = Some(crate::ui::dialogs::Dialog::signature(app.signature.clone()));
                }
                ui.weak("Drag to place the signature");
            }
        }
        t if t.shape().is_some() => {
            ui.label("Stroke");
            color_button(ui, &mut tools.shape_stroke);
            ui.add(
                DragValue::new(&mut tools.shape_width)
                    .range(0.5..=20.0)
                    .speed(0.1)
                    .suffix(" pt"),
            );
            let mut fill = tools.shape_fill.is_some();
            if ui.checkbox(&mut fill, "Fill").changed() {
                tools.shape_fill = fill.then_some(pdf_core::Color::rgba(255, 255, 0, 80));
            }
            if let Some(f) = &mut tools.shape_fill {
                color_button(ui, f);
            }
        }
        Tool::Note => {
            ui.label("Color");
            color_button(ui, &mut tools.note);
            ui.weak("Click to place a note");
        }
        Tool::TextBox | Tool::AddText => {
            egui::ComboBox::from_id_salt("font")
                .selected_text(tools.text.font.label())
                .show_ui(ui, |ui| {
                    for f in StdFont::ALL {
                        ui.selectable_value(&mut tools.text.font, f, f.label());
                    }
                });
            ui.add(
                DragValue::new(&mut tools.text.size)
                    .range(4.0..=144.0)
                    .speed(0.2)
                    .suffix(" pt"),
            );
            color_button(ui, &mut tools.text.color);
            ui.weak(if app.tool == Tool::AddText {
                "Click to add text"
            } else {
                "Drag to draw a text box"
            });
        }
        Tool::EditContent => {
            ui.weak("Click an object to select · drag to move · double-click text to edit · Del to delete");
        }
        Tool::Redact => {
            let n = app.tab().map_or(0, |t| t.redactions.len());
            ui.weak(format!("{n} area(s) marked"));
            if ui
                .add_enabled(
                    n > 0,
                    Button::new(
                        RichText::new("Apply redactions").color(Color32::from_rgb(220, 38, 38)),
                    ),
                )
                .clicked()
            {
                app.queue(Command::ApplyRedactions);
            }
            if ui.add_enabled(n > 0, Button::new("Clear")).clicked()
                && let Some(t) = app.tab_mut()
            {
                t.redactions.clear();
            }
        }
        Tool::Whiteout => {
            ui.weak("Drag to cover an area with white");
        }
        Tool::Image => {
            ui.weak("Drag the area for the image");
        }
        _ => {
            if app.tool.group() == ToolGroup::Navigate {
                ui.weak("Select text · click links · fill forms · click annotations to edit");
            }
        }
    }
}

pub fn tab_bar(app: &mut ReaderApp, ui: &mut Ui) {
    egui::ScrollArea::horizontal()
        .id_salt("tabbar")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut close = None;
                for i in 0..app.tabs.len() {
                    let selected = i == app.active;
                    let t = &app.tabs[i];
                    let title = t.display_title();
                    let tip = t.path.display().to_string();
                    let r = ui
                        .add(Button::selectable(selected, title))
                        .on_hover_text(tip);
                    if r.clicked() {
                        app.active = i;
                    }
                    if r.middle_clicked() {
                        close = Some(i);
                    }
                    if ui
                        .add(Button::new(icons::X).frame(false).small())
                        .on_hover_text("Close")
                        .clicked()
                    {
                        close = Some(i);
                    }
                    ui.add_space(4.0);
                }
                if let Some(i) = close {
                    app.close_tab(i, false);
                }
            });
        });
}

pub fn search_bar(app: &mut ReaderApp, ui: &mut Ui) {
    let mut restart = false;
    let mut step: Option<bool> = None;
    let mut close = false;
    egui::Frame::side_top_panel(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            let Some(t) = app.tab_mut() else { return };
            let s = &mut t.search;
            ui.label(icons::MAGNIFYING_GLASS);
            let r = ui.add(
                TextEdit::singleline(&mut s.query)
                    .hint_text("Find in document")
                    .desired_width(260.0),
            );
            if s.focus_request {
                r.request_focus();
                s.focus_request = false;
            }
            if r.changed() {
                restart = true;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                step = Some(!ui.input(|i| i.modifiers.shift));
                r.request_focus();
            }
            if ui
                .toggle_value(&mut s.options.match_case, "Aa")
                .on_hover_text("Match case")
                .changed()
            {
                restart = true;
            }
            if ui
                .toggle_value(&mut s.options.whole_word, "“ab”")
                .on_hover_text("Whole words")
                .changed()
            {
                restart = true;
            }
            if ui
                .button(icons::CARET_UP)
                .on_hover_text("Previous (Shift+Enter)")
                .clicked()
            {
                step = Some(false);
            }
            if ui
                .button(icons::CARET_DOWN)
                .on_hover_text("Next (Enter)")
                .clicked()
            {
                step = Some(true);
            }
            let n = s.hits.len();
            let status = match (s.current, n) {
                (_, 0) if !s.done && !s.query.is_empty() => {
                    format!("Searching… {}/{}", s.searched, s.total)
                }
                (_, 0) if !s.query.is_empty() => "No results".to_string(),
                (Some(c), n) => format!("{} of {n}{}", c + 1, if s.done { "" } else { "+" }),
                (None, n) if n > 0 => format!("{n} results"),
                _ => String::new(),
            };
            ui.label(status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(icons::X).clicked() {
                    close = true;
                }
            });
        });
    });
    if restart {
        app.restart_search();
    }
    if let Some(f) = step {
        app.step_search(f);
    }
    if close && let Some(t) = app.tab_mut() {
        t.search.visible = false;
    }
}

pub fn status_bar(app: &mut ReaderApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let Some(t) = app.tab() else {
            ui.weak("Ready");
            return;
        };
        if let Some(info) = &t.info {
            ui.label(format!(
                "Page {} of {}",
                t.current_page + 1,
                info.page_count()
            ));
            ui.separator();
            ui.label(format!("{:.0}%", t.layout.zoom * 100.0));
            if let Some(size) = info.page_sizes.get(t.current_page) {
                ui.separator();
                ui.weak(format!(
                    "{:.0} × {:.0} mm",
                    size.w / 72.0 * 25.4,
                    size.h / 72.0 * 25.4
                ));
            }
            if let Some(text) = t.selected_text() {
                ui.separator();
                ui.weak(format!("{} characters selected", text.chars().count()));
            }
        } else if let Some(e) = &t.load_error {
            ui.colored_label(Color32::RED, e);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.weak(format!("Tool: {}", app.tool.label()));
            if t.edit.dirty {
                ui.separator();
                ui.colored_label(Color32::from_rgb(217, 119, 6), "Unsaved changes");
            }
        });
    });
}
