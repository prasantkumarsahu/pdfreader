//! Modal dialogs.

use std::path::PathBuf;

use egui::{Color32, DragValue, Grid, Id, Modal, RichText, Sense, Stroke, TextEdit, Ui, vec2};
use pdf_core::edit::StampPosition;
use pdf_core::{Color, DocId, EditOp, Point, Rect, StdFont, TextStyle};
use pdf_engine_pdfium::Request;

use crate::app::ReaderApp;
use crate::commands::{Command, shortcut_text};
use crate::util::{from_egui, human_size, parse_page_ranges, to_egui};

/// Width/height ratio of the signature pad (and placed signatures).
pub const SIGNATURE_ASPECT: f32 = 3.0;

pub enum Dialog {
    Error {
        title: String,
        message: String,
    },
    Password {
        id: DocId,
        path: PathBuf,
        password: String,
        wrong: bool,
    },
    GoToPage {
        input: String,
    },
    Properties,
    Metadata {
        entries: Vec<(String, String)>,
    },
    Note {
        page: usize,
        at: Point,
        text: String,
        color: Color,
    },
    AddText {
        page: usize,
        at: Point,
        text: String,
        style: TextStyle,
    },
    TextBox {
        page: usize,
        rect: Rect,
        text: String,
        style: TextStyle,
    },
    EditText {
        page: usize,
        index: usize,
        text: String,
        size: f32,
        color: Color,
        font: String,
    },
    Watermark {
        text: String,
        size: f32,
        color: Color,
        angle: f32,
    },
    PageNumbers {
        format: String,
        position: StampPosition,
        size: f32,
        color: Color,
    },
    Extract {
        input: String,
        error: Option<String>,
    },
    Split {
        every: usize,
        error: Option<String>,
    },
    Signature {
        strokes: Vec<Vec<Point>>,
        current: Vec<Point>,
        typed: String,
    },
    ConfirmClose {
        tab: usize,
    },
    ConfirmQuit,
    ConfirmReload,
    ConfirmRedact,
    ConfirmFlatten,
    Shortcuts,
    About,
}

impl Dialog {
    pub fn error(title: impl Into<String>, message: impl Into<String>) -> Self {
        Dialog::Error {
            title: title.into(),
            message: message.into(),
        }
    }

    pub fn signature(existing: Option<Vec<Vec<Point>>>) -> Self {
        Dialog::Signature {
            strokes: existing.unwrap_or_default(),
            current: Vec::new(),
            typed: String::new(),
        }
    }

    pub fn watermark() -> Self {
        Dialog::Watermark {
            text: "CONFIDENTIAL".into(),
            size: 64.0,
            color: Color::rgba(220, 38, 38, 60),
            angle: 45.0,
        }
    }

    pub fn page_numbers() -> Self {
        Dialog::PageNumbers {
            format: "Page {n} of {total}".into(),
            position: StampPosition::BottomCenter,
            size: 10.0,
            color: Color::rgb(60, 60, 60),
        }
    }
}

enum Outcome {
    Keep,
    Close,
}

fn buttons(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    let mut ok_clicked = false;
    let mut cancel = false;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ok_clicked = ui
            .add_enabled(enabled, egui::Button::new(RichText::new(ok).strong()))
            .clicked()
            || (enabled && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift));
        cancel = ui.button("Cancel").clicked();
    });
    (ok_clicked, cancel)
}

fn color_edit(ui: &mut Ui, c: &mut Color) {
    let mut e = to_egui(*c);
    if ui.color_edit_button_srgba(&mut e).changed() {
        *c = from_egui(e);
    }
}

fn style_row(ui: &mut Ui, style: &mut TextStyle) {
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("dlg_font")
            .selected_text(style.font.label())
            .show_ui(ui, |ui| {
                for f in StdFont::ALL {
                    ui.selectable_value(&mut style.font, f, f.label());
                }
            });
        ui.add(
            DragValue::new(&mut style.size)
                .range(4.0..=144.0)
                .speed(0.2)
                .suffix(" pt"),
        );
        color_edit(ui, &mut style.color);
    });
}

pub fn show(app: &mut ReaderApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.dialog.take() else {
        return;
    };
    let mut outcome = Outcome::Keep;
    let modal = Modal::new(Id::unique("dialog")).show(ctx, |ui| {
        ui.set_min_width(320.0);
        ui.set_max_width(560.0);
        outcome = body(app, ui, &mut dialog);
    });
    if modal.should_close() && !matches!(dialog, Dialog::Signature { .. }) {
        outcome = Outcome::Close;
    }
    if matches!(outcome, Outcome::Keep) && app.dialog.is_none() {
        app.dialog = Some(dialog);
    }
}

fn body(app: &mut ReaderApp, ui: &mut Ui, dialog: &mut Dialog) -> Outcome {
    match dialog {
        Dialog::Error { title, message } => {
            ui.heading(title.as_str());
            ui.label(message.as_str());
            ui.add_space(8.0);
            if ui.button("OK").clicked() {
                return Outcome::Close;
            }
        }
        Dialog::Password {
            id,
            path,
            password,
            wrong,
        } => {
            ui.heading("Password required");
            ui.label(format!(
                "{} is protected. Enter the password to open it.",
                path.display()
            ));
            let r = ui.add(
                TextEdit::singleline(password)
                    .password(true)
                    .hint_text("Password"),
            );
            r.request_focus();
            if *wrong {
                ui.colored_label(Color32::RED, "Incorrect password, try again.");
            }
            let (ok, cancel) = buttons(ui, "Open", !password.is_empty());
            if ok {
                let req = Request::Open {
                    id: *id,
                    path: path.clone(),
                    password: Some(password.clone()),
                };
                app.send(req);
                return Outcome::Close;
            }
            if cancel {
                if let Some(i) = app.tabs.iter().position(|t| t.id == *id) {
                    app.tabs.remove(i);
                    app.active = app.active.min(app.tabs.len().saturating_sub(1));
                }
                return Outcome::Close;
            }
        }
        Dialog::GoToPage { input } => {
            let n = app.tab().map_or(0, |t| t.page_count());
            ui.heading("Go to page");
            let r = ui.add(TextEdit::singleline(input).hint_text(format!("1–{n}")));
            r.request_focus();
            let page = input
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|p| (1..=n).contains(p));
            let (ok, cancel) = buttons(ui, "Go", page.is_some());
            if ok {
                if let (Some(p), Some(t)) = (page, app.tab_mut()) {
                    t.go_to(p - 1, None);
                }
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Properties => {
            ui.heading("Document properties");
            if let Some(t) = app.tab() {
                Grid::new("props")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label("File");
                        ui.label(t.path.display().to_string());
                        ui.end_row();
                        if let Some(info) = &t.info {
                            ui.label("Pages");
                            ui.label(info.page_count().to_string());
                            ui.end_row();
                            ui.label("Size");
                            ui.label(human_size(info.file_size));
                            ui.end_row();
                            ui.label("PDF version");
                            ui.label(info.pdf_version.trim_start_matches("Pdf").replace('_', "."));
                            ui.end_row();
                            ui.label("Forms");
                            ui.label(if info.has_form { "Yes" } else { "No" });
                            ui.end_row();
                            if let Some(s) = info.page_sizes.first() {
                                ui.label("Page size");
                                ui.label(format!(
                                    "{:.0} × {:.0} pt ({:.0} × {:.0} mm)",
                                    s.w,
                                    s.h,
                                    s.w / 72.0 * 25.4,
                                    s.h / 72.0 * 25.4
                                ));
                                ui.end_row();
                            }
                            for (k, v) in &info.metadata {
                                ui.label(k);
                                ui.label(v);
                                ui.end_row();
                            }
                        }
                    });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Edit metadata…").clicked() {
                    app.queue(Command::EditMetadata);
                }
                if ui.button("Close").clicked() {
                    ui.close();
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.should_close() {
                return Outcome::Close;
            }
        }
        Dialog::Metadata { entries } => {
            ui.heading("Edit metadata");
            Grid::new("meta").num_columns(2).show(ui, |ui| {
                for (k, v) in entries.iter_mut() {
                    ui.label(k.as_str());
                    ui.add(TextEdit::singleline(v).desired_width(320.0));
                    ui.end_row();
                }
            });
            let (ok, cancel) = buttons(ui, "Apply", true);
            if ok {
                app.edit(EditOp::SetMetadata {
                    entries: entries.clone(),
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Note {
            page,
            at,
            text,
            color,
        } => {
            ui.heading("Sticky note");
            let r = ui.add(
                TextEdit::multiline(text)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text("Write a note…"),
            );
            r.request_focus();
            ui.horizontal(|ui| {
                ui.label("Color");
                color_edit(ui, color);
            });
            let (ok, cancel) = ok_cancel_ctrl_enter(ui, "Add note", !text.trim().is_empty());
            if ok {
                app.edit(EditOp::AddNote {
                    page: *page,
                    at: *at,
                    text: text.clone(),
                    color: *color,
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::AddText {
            page,
            at,
            text,
            style,
        } => {
            ui.heading("Add text");
            let r = ui.add(
                TextEdit::multiline(text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            r.request_focus();
            style_row(ui, style);
            ui.weak("Text is added to the page content using a standard PDF font.");
            let (ok, cancel) = ok_cancel_ctrl_enter(ui, "Add", !text.trim().is_empty());
            if ok {
                app.settings.tools.text = style.clone();
                app.edit(EditOp::AddText {
                    page: *page,
                    at: *at,
                    text: text.clone(),
                    style: style.clone(),
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::TextBox {
            page,
            rect,
            text,
            style,
        } => {
            ui.heading("Text box");
            let r = ui.add(
                TextEdit::multiline(text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            r.request_focus();
            style_row(ui, style);
            ui.weak("A text box is an annotation: it can be moved or deleted later.");
            let (ok, cancel) = ok_cancel_ctrl_enter(ui, "Add", !text.trim().is_empty());
            if ok {
                app.settings.tools.text = style.clone();
                app.edit(EditOp::AddFreeText {
                    page: *page,
                    rect: *rect,
                    text: text.clone(),
                    style: style.clone(),
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::EditText {
            page,
            index,
            text,
            size,
            color,
            font,
        } => {
            ui.heading("Edit text");
            ui.weak(format!("Font: {font}"));
            let r = ui.add(
                TextEdit::multiline(text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            r.request_focus();
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(size)
                        .range(2.0..=200.0)
                        .speed(0.2)
                        .suffix(" pt"),
                );
                color_edit(ui, color);
            });
            ui.weak("Characters missing from an embedded font subset may not display. If that happens, undo and use Whiteout + Add text instead.");
            let (ok, cancel) = ok_cancel_ctrl_enter(ui, "Apply", true);
            if ok {
                let style = TextStyle {
                    font: StdFont::Helvetica,
                    size: *size,
                    color: *color,
                };
                app.edit(EditOp::EditTextObject {
                    page: *page,
                    index: *index,
                    text: text.replace('\n', " "),
                    style: Some(style),
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Watermark {
            text,
            size,
            color,
            angle,
        } => {
            ui.heading("Add watermark");
            Grid::new("wm").num_columns(2).show(ui, |ui| {
                ui.label("Text");
                ui.text_edit_singleline(text);
                ui.end_row();
                ui.label("Size");
                ui.add(DragValue::new(size).range(8.0..=300.0).suffix(" pt"));
                ui.end_row();
                ui.label("Angle");
                ui.add(DragValue::new(angle).range(-90.0..=90.0).suffix("°"));
                ui.end_row();
                ui.label("Color / opacity");
                color_edit(ui, color);
                ui.end_row();
            });
            let (ok, cancel) = buttons(ui, "Apply to all pages", !text.trim().is_empty());
            if ok {
                app.edit(EditOp::Watermark {
                    text: text.clone(),
                    size: *size,
                    color: *color,
                    angle_deg: *angle,
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::PageNumbers {
            format,
            position,
            size,
            color,
        } => {
            ui.heading("Add page numbers");
            Grid::new("pn").num_columns(2).show(ui, |ui| {
                ui.label("Format");
                ui.text_edit_singleline(format);
                ui.end_row();
                ui.label("");
                ui.weak("{n} = page number, {total} = page count");
                ui.end_row();
                ui.label("Position");
                egui::ComboBox::from_id_salt("pnpos")
                    .selected_text(format!("{position:?}"))
                    .show_ui(ui, |ui| {
                        use StampPosition::*;
                        for p in [
                            TopLeft,
                            TopCenter,
                            TopRight,
                            BottomLeft,
                            BottomCenter,
                            BottomRight,
                        ] {
                            ui.selectable_value(position, p, format!("{p:?}"));
                        }
                    });
                ui.end_row();
                ui.label("Size");
                ui.add(DragValue::new(size).range(6.0..=48.0).suffix(" pt"));
                ui.end_row();
                ui.label("Color");
                color_edit(ui, color);
                ui.end_row();
            });
            let (ok, cancel) = buttons(ui, "Apply", !format.trim().is_empty());
            if ok {
                app.edit(EditOp::PageNumbers {
                    format: format.clone(),
                    position: *position,
                    size: *size,
                    color: *color,
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Extract { input, error } => {
            let n = app.tab().map_or(0, |t| t.page_count());
            ui.heading("Extract pages");
            ui.label(format!("Pages to extract (1–{n}), e.g. 1-3, 7, 10-"));
            ui.add(TextEdit::singleline(input).desired_width(f32::INFINITY));
            if let Some(e) = error {
                ui.colored_label(Color32::RED, e.as_str());
            }
            let (ok, cancel) = buttons(ui, "Extract…", true);
            if ok {
                match parse_page_ranges(input, n) {
                    Ok(pages) => {
                        if let Some(t) = app.tab() {
                            let stem = t
                                .path
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            if let Some(dest) = rfd::FileDialog::new()
                                .add_filter("PDF documents", &["pdf"])
                                .set_file_name(format!("{stem}-extract.pdf"))
                                .save_file()
                            {
                                let id = t.id;
                                app.send(Request::ExtractPages { id, pages, dest });
                            }
                        }
                        return Outcome::Close;
                    }
                    Err(e) => *error = Some(e),
                }
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Split { every, error } => {
            let n = app.tab().map_or(0, |t| t.page_count());
            ui.heading("Split document");
            ui.horizontal(|ui| {
                ui.label("Split every");
                ui.add(DragValue::new(every).range(1..=n.max(1)));
                ui.label("page(s)");
            });
            let files = n.div_ceil((*every).max(1));
            ui.weak(format!("Creates {files} file(s)"));
            if let Some(e) = error {
                ui.colored_label(Color32::RED, e.as_str());
            }
            let (ok, cancel) = buttons(ui, "Choose folder…", n > 0);
            if ok && let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let step = (*every).max(1);
                let ranges = (0..n)
                    .step_by(step)
                    .map(|a| (a, (a + step - 1).min(n - 1)))
                    .collect();
                if let Some(t) = app.tab() {
                    let id = t.id;
                    app.send(Request::Split {
                        id,
                        ranges,
                        dest_dir: dir,
                    });
                }
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Signature {
            strokes,
            current,
            typed,
        } => {
            ui.heading("Your signature");
            ui.label("Draw your signature below, or type it (placed in an italic font).");
            let mut typed_done = false;
            let w = 480.0;
            let h = w / SIGNATURE_ASPECT;
            let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::drag());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4.0, Color32::WHITE);
            painter.line_segment(
                [
                    rect.left_bottom() + vec2(20.0, -24.0),
                    rect.right_bottom() + vec2(-20.0, -24.0),
                ],
                Stroke::new(1.0, Color32::LIGHT_GRAY),
            );
            let to_unit = |p: egui::Pos2| {
                Point::new(
                    ((p.x - rect.min.x) / w).clamp(0.0, 1.0),
                    ((p.y - rect.min.y) / h).clamp(0.0, 1.0),
                )
            };
            let to_screen = |p: &Point| rect.min + vec2(p.x * w, p.y * h);
            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
            {
                current.push(to_unit(p));
            }
            if resp.drag_stopped() && current.len() > 1 {
                strokes.push(std::mem::take(current));
            }
            let ink = to_egui(app.settings.tools.ink);
            for s in strokes.iter().chain(std::iter::once(&*current)) {
                if s.len() > 1 {
                    painter.add(egui::Shape::line(
                        s.iter().map(to_screen).collect(),
                        Stroke::new(2.5, ink),
                    ));
                }
            }
            ui.horizontal(|ui| {
                ui.label("Type:");
                ui.text_edit_singleline(typed);
                if ui
                    .add_enabled(!typed.trim().is_empty(), egui::Button::new("Use typed"))
                    .clicked()
                {
                    app.signature = None;
                    app.typed_signature = Some(typed.trim().to_string());
                    app.tool = crate::tools::Tool::Signature;
                    typed_done = true;
                }
                if ui.button("Clear").clicked() {
                    strokes.clear();
                    current.clear();
                }
            });
            if typed_done {
                app.toast("Drag on the page to place your signature");
                return Outcome::Close;
            }
            let (ok, cancel) = buttons(ui, "Use signature", !strokes.is_empty());
            if ok {
                app.signature = Some(strokes.clone());
                app.typed_signature = None;
                app.tool = crate::tools::Tool::Signature;
                app.toast("Drag on the page to place your signature");
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::ConfirmClose { tab } => {
            let name = app
                .tabs
                .get(*tab)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            ui.heading("Unsaved changes");
            ui.label(format!("Save changes to “{name}” before closing?"));
            ui.add_space(8.0);
            let mut out = Outcome::Keep;
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Save").strong()).clicked() {
                    if let Some(t) = app.tabs.get(*tab) {
                        let id = t.id;
                        app.send(Request::Save { id, path: None });
                    }
                    app.close_tab(*tab, true);
                    out = Outcome::Close;
                }
                if ui.button("Don't save").clicked() {
                    app.close_tab(*tab, true);
                    out = Outcome::Close;
                }
                if ui.button("Cancel").clicked() {
                    out = Outcome::Close;
                }
            });
            return out;
        }
        Dialog::ConfirmQuit => {
            let dirty: Vec<String> = app
                .tabs
                .iter()
                .filter(|t| t.edit.dirty)
                .map(|t| t.title.clone())
                .collect();
            ui.heading("Unsaved changes");
            ui.label("These documents have unsaved changes:");
            for d in &dirty {
                ui.label(format!("• {d}"));
            }
            let mut out = Outcome::Keep;
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new("Save all and quit").strong())
                    .clicked()
                {
                    for t in app.tabs.iter().filter(|t| t.edit.dirty) {
                        app.send(Request::Save {
                            id: t.id,
                            path: None,
                        });
                    }
                    // Give the engine a moment to flush the saves before exit.
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    app.quit_now(ui.ctx());
                    out = Outcome::Close;
                }
                if ui.button("Quit without saving").clicked() {
                    app.quit_now(ui.ctx());
                    out = Outcome::Close;
                }
                if ui.button("Cancel").clicked() {
                    out = Outcome::Close;
                }
            });
            return out;
        }
        Dialog::ConfirmReload => {
            ui.heading("Reload from disk?");
            ui.label("Your unsaved changes will be lost.");
            let (ok, cancel) = buttons(ui, "Reload", true);
            if ok {
                if let Some(t) = app.tab() {
                    let id = t.id;
                    app.send(Request::Reload { id });
                }
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::ConfirmRedact => {
            let n = app.tab().map_or(0, |t| t.redactions.len());
            ui.heading("Apply redactions");
            ui.label(format!(
                "{n} area(s) will be blacked out and all text, images and graphics touching them permanently removed. \
                 Content objects that extend beyond an area are removed entirely."
            ));
            let (ok, cancel) = buttons(ui, "Redact permanently", n > 0);
            if ok {
                if let Some(t) = app.tab_mut() {
                    let mut by_page: std::collections::BTreeMap<usize, Vec<Rect>> =
                        Default::default();
                    for (p, r) in t.redactions.drain(..) {
                        by_page.entry(p).or_default().push(r);
                    }
                    for (page, rects) in by_page {
                        app.edit(EditOp::Redact { page, rects });
                    }
                }
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::ConfirmFlatten => {
            ui.heading("Flatten annotations and forms");
            ui.label("Annotations and form fields become part of the page content and can no longer be edited.");
            let (ok, cancel) = buttons(ui, "Flatten", true);
            if ok {
                app.edit(EditOp::FlattenAll);
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        Dialog::Shortcuts => {
            ui.heading("Keyboard shortcuts");
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    Grid::new("keys")
                        .num_columns(2)
                        .striped(true)
                        .show(ui, |ui| {
                            for c in Command::all() {
                                let s = shortcut_text(ui.ctx(), c);
                                if !s.is_empty() {
                                    ui.label(c.label());
                                    ui.monospace(s);
                                    ui.end_row();
                                }
                            }
                            ui.label("Zoom at pointer");
                            ui.monospace("Ctrl + mouse wheel");
                            ui.end_row();
                            ui.label("Pan");
                            ui.monospace("Middle mouse drag / Hand tool");
                            ui.end_row();
                        });
                });
            if ui.button("Close").clicked() {
                return Outcome::Close;
            }
        }
        Dialog::About => {
            ui.heading(format!("PDF Reader {}", env!("CARGO_PKG_VERSION")));
            ui.label("A fast, open-source PDF reader and editor.");
            ui.label("Rendering by PDFium (BSD/Apache-2.0). UI by egui.");
            ui.hyperlink(env!("CARGO_PKG_REPOSITORY"));
            ui.weak("Licensed under MIT OR Apache-2.0.");
            if ui.button("Close").clicked() {
                return Outcome::Close;
            }
        }
    }
    Outcome::Keep
}

/// Multi-line dialogs: Ctrl+Enter confirms, Enter inserts a newline.
fn ok_cancel_ctrl_enter(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    let mut ok_clicked = false;
    let mut cancel = false;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ok_clicked = ui
            .add_enabled(enabled, egui::Button::new(RichText::new(ok).strong()))
            .on_hover_text("Ctrl+Enter")
            .clicked()
            || (enabled && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command));
        cancel = ui.button("Cancel").clicked();
    });
    (ok_clicked, cancel)
}
