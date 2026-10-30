//! Modal dialogs.

use std::path::PathBuf;

use egui::{Color32, DragValue, Grid, Id, Modal, RichText, Sense, Stroke, TextEdit, Ui, vec2};
use pdf_core::edit::StampPosition;
use pdf_core::{
    Color, CreateSource, CreateSpec, DocId, EditOp, ImageFit, OutlineNode, PaperSize, PaperStyle,
    Point, Rect, StdFont, TextStyle,
};
use pdf_engine_pdfium::Request;

use crate::app::ReaderApp;
use crate::commands::{Command, shortcut_text};
use crate::create::SourceItem;
use crate::settings::CreateDefaults;
use crate::ui::icons;
use crate::util::{from_egui, human_size, parse_page_ranges, to_egui};

/// Width/height ratio of the signature pad (and placed signatures).
pub const SIGNATURE_ASPECT: f32 = 3.0;

pub enum Dialog {
    CreatePdf {
        items: Vec<SourceItem>,
        options: CreateDefaults,
        error: Option<String>,
    },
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
    ConfirmBookmarks {
        outline: Vec<OutlineNode>,
        existing: usize,
    },
    /// Download, status and removal of the local AI model; `then_title`
    /// starts topic titling once the model is ready.
    #[cfg(feature = "local-ai")]
    LocalAi {
        then_title: bool,
    },
    Shortcuts,
    About,
}

impl Dialog {
    /// The Create PDF dialog, prefilled with `items` and the remembered options.
    pub fn create_pdf(app: &ReaderApp, items: Vec<SourceItem>) -> Self {
        Dialog::CreatePdf {
            items,
            options: app.settings.create,
            error: None,
        }
    }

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

#[cfg(feature = "local-ai")]
fn local_ai(app: &mut ReaderApp, ui: &mut Ui, then_title: bool) -> Outcome {
    use crate::ai;
    const MB: u64 = 1_000_000;
    ui.heading("Local AI model");
    ui.label(format!(
        "Topic titles are written by {}, a small language model that runs on          this computer. Page text never leaves your device.",
        ai::MODEL_NAME
    ));
    ui.add_space(4.0);
    Grid::new("local-ai").num_columns(2).show(ui, |ui| {
        ui.weak("Download");
        ui.label(format!("{} MB, once", ai::download_size() / MB));
        ui.end_row();
        ui.weak("Source");
        ui.label("Hugging Face (Qwen), checked against published checksums");
        ui.end_row();
        ui.weak("License");
        ui.label(ai::MODEL_LICENSE);
        ui.end_row();
        if let Some(dir) = ai::model_dir() {
            ui.weak("Folder");
            ui.label(dir.display().to_string());
            ui.end_row();
        }
    });
    ui.add_space(8.0);
    if let Some(download) = &app.ai_download {
        let p = download.progress();
        if !p.finished {
            let total = p.total.max(1);
            ui.add(
                egui::ProgressBar::new(p.done as f32 / total as f32).text(format!(
                    "{} of {} MB",
                    p.done / MB,
                    total / MB
                )),
            );
            ui.add_space(8.0);
            if ui.button("Cancel download").clicked() {
                app.ai_download = None;
            }
            return Outcome::Keep;
        }
        app.ai_download = None;
        match p.error {
            Some(e) if e == "cancelled" => {}
            Some(e) => app.toast_error(format!("Model download failed: {e}")),
            None if then_title => {
                app.queue(Command::AddTopicTitles);
                return Outcome::Close;
            }
            None => app.toast("Local AI model installed"),
        }
    }
    if ai::installed() {
        ui.label("Installed and ready.");
        ui.add_space(8.0);
        let mut outcome = Outcome::Keep;
        ui.horizontal(|ui| {
            if then_title
                && ui
                    .button(RichText::new("Add topic titles").strong())
                    .clicked()
            {
                app.queue(Command::AddTopicTitles);
                outcome = Outcome::Close;
            }
            if ui.button("Remove model").clicked() {
                app.topic_job = None;
                match ai::remove() {
                    Ok(()) => app.toast("Local AI model removed"),
                    Err(e) => app.toast_error(format!("Could not remove the model: {e}")),
                }
            }
            if ui.button("Close").clicked() {
                outcome = Outcome::Close;
            }
        });
        return outcome;
    }
    let label = format!("Download {} MB", ai::download_size() / MB);
    let (ok, cancel) = buttons(ui, &label, true);
    if ok {
        app.ai_download = Some(ai::Download::start(ui.ctx().clone()));
    }
    if cancel {
        return Outcome::Close;
    }
    Outcome::Keep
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
        Dialog::CreatePdf {
            items,
            options,
            error,
        } => return create_pdf(app, ui, items, options, error),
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
                        ui.label(t.location());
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
                            let stem = t.stem();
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
                if ui.button(RichText::new("Save").strong()).clicked() && app.save_tab(*tab) {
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
                    let dirty: Vec<usize> = (0..app.tabs.len())
                        .filter(|&i| app.tabs[i].edit.dirty)
                        .collect();
                    // Stop if the user cancels choosing a location for a new document.
                    if dirty.into_iter().all(|i| app.save_tab(i)) {
                        // Give the engine a moment to flush the saves before exit.
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        app.quit_now(ui.ctx());
                    }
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
        Dialog::ConfirmBookmarks { outline, existing } => {
            ui.heading("Replace bookmarks");
            ui.label(format!(
                "This document already has {existing} bookmark{}. Replace {} with the {} automatic entr{}?",
                if *existing == 1 { "" } else { "s" },
                if *existing == 1 { "it" } else { "them" },
                crate::app::count_nodes(outline),
                if crate::app::count_nodes(outline) == 1 { "y" } else { "ies" },
            ));
            let (ok, cancel) = buttons(ui, "Replace", true);
            if ok {
                app.edit(EditOp::SetOutline {
                    outline: std::mem::take(outline),
                });
                return Outcome::Close;
            }
            if cancel {
                return Outcome::Close;
            }
        }
        #[cfg(feature = "local-ai")]
        Dialog::LocalAi { then_title } => return local_ai(app, ui, *then_title),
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

fn create_pdf(
    app: &mut ReaderApp,
    ui: &mut Ui,
    items: &mut Vec<SourceItem>,
    options: &mut CreateDefaults,
    error: &mut Option<String>,
) -> Outcome {
    ui.set_min_width(480.0);
    ui.heading("Create PDF");
    ui.label(
        "Pages are added in this order. PDFs, images, text files and blank pages can be mixed.",
    );
    ui.add_space(6.0);

    // ---- sources ----
    let mut action: Option<(usize, i32)> = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if items.is_empty() {
                    ui.weak("No pages yet: add files, blank pages or paste from the clipboard.");
                }
                let n = items.len();
                for (i, item) in items.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(item.icon);
                        if let CreateSource::Blank { count, style } = &mut item.source {
                            let suffix = if *count == 1 {
                                " blank page"
                            } else {
                                " blank pages"
                            };
                            let mut changed = ui
                                .add(DragValue::new(count).range(1..=1000).suffix(suffix))
                                .changed();
                            egui::ComboBox::from_id_salt(("blank-style", i))
                                .selected_text(style.label())
                                .show_ui(ui, |ui| {
                                    for s in
                                        paper_styles(style.spacing().unwrap_or(DEFAULT_SPACING))
                                    {
                                        changed |=
                                            ui.selectable_value(style, s, s.label()).changed();
                                    }
                                });
                            if changed {
                                item.relabel();
                            }
                        } else {
                            ui.label(&item.label);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(icons::X).on_hover_text("Remove").clicked() {
                                action = Some((i, 0));
                            }
                            if ui
                                .add_enabled(
                                    i + 1 < n,
                                    egui::Button::new(icons::CARET_DOWN).small(),
                                )
                                .on_hover_text("Move down")
                                .clicked()
                            {
                                action = Some((i, 1));
                            }
                            if ui
                                .add_enabled(i > 0, egui::Button::new(icons::CARET_UP).small())
                                .on_hover_text("Move up")
                                .clicked()
                            {
                                action = Some((i, -1));
                            }
                        });
                    });
                }
            });
    });
    match action {
        Some((i, 0)) => {
            items.remove(i);
        }
        Some((i, -1)) => items.swap(i, i - 1),
        Some((i, _)) => items.swap(i, i + 1),
        None => {}
    }

    ui.horizontal(|ui| {
        if ui
            .button(format!("{}  Add files…", icons::FOLDER_OPEN))
            .clicked()
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter("PDFs, images and text", &crate::create::all_extensions())
                .add_filter("All files", &["*"])
                .pick_files()
        {
            for p in paths {
                match crate::create::source_from_file(&p) {
                    Ok(item) => items.push(item),
                    Err(e) => *error = Some(e),
                }
            }
        }
        if ui
            .button(format!("{}  Add blank pages", icons::FILE_PLUS))
            .clicked()
        {
            items.push(SourceItem::blank(1, options.style));
        }
        if ui
            .button(format!("{}  Paste", icons::CLIPBOARD))
            .on_hover_text("Add the image or text on the clipboard")
            .clicked()
        {
            match crate::create::source_from_clipboard() {
                Ok(item) => items.push(item),
                Err(e) => *error = Some(e),
            }
        }
    });

    // ---- page options ----
    ui.add_space(6.0);
    Grid::new("create-options")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Page size");
            ui.horizontal(|ui| {
                let setup = &mut options.setup;
                let current = setup.paper;
                egui::ComboBox::from_id_salt("paper")
                    .selected_text(current.label())
                    .show_ui(ui, |ui| {
                        for p in PaperSize::PRESETS {
                            let s = p.size_pt();
                            let text =
                                format!("{}  ({:.0} × {:.0} mm)", p.label(), s.w / MM, s.h / MM);
                            ui.selectable_value(&mut setup.paper, p, text);
                        }
                        if ui
                            .selectable_label(matches!(current, PaperSize::Custom(_)), "Custom")
                            .clicked()
                        {
                            setup.paper = PaperSize::Custom(current.size_pt());
                        }
                    });
                if let PaperSize::Custom(size) = &mut setup.paper {
                    let mut w = size.w / MM;
                    let mut h = size.h / MM;
                    ui.add(DragValue::new(&mut w).range(25.0..=5000.0).suffix(" mm"));
                    ui.label("×");
                    ui.add(DragValue::new(&mut h).range(25.0..=5000.0).suffix(" mm"));
                    *size = pdf_core::Size::new(w * MM, h * MM);
                }
                ui.selectable_value(&mut setup.landscape, false, "Portrait");
                ui.selectable_value(&mut setup.landscape, true, "Landscape");
            });
            ui.end_row();

            ui.label("Margins");
            let mut mm = options.setup.margin / MM;
            if ui
                .add(
                    DragValue::new(&mut mm)
                        .range(0.0..=100.0)
                        .speed(0.5)
                        .suffix(" mm"),
                )
                .changed()
            {
                options.setup.margin = mm * MM;
            }
            ui.end_row();

            ui.label("Images");
            egui::ComboBox::from_id_salt("image-fit")
                .selected_text(options.image_fit.label())
                .show_ui(ui, |ui| {
                    for f in ImageFit::ALL {
                        ui.selectable_value(&mut options.image_fit, f, f.label());
                    }
                });
            ui.end_row();

            ui.label("Text size");
            ui.add(
                DragValue::new(&mut options.text_size)
                    .range(6.0..=36.0)
                    .speed(0.2)
                    .suffix(" pt"),
            );
            ui.end_row();

            ui.label("New blank pages");
            ui.horizontal(|ui| {
                let spacing = options.style.spacing().unwrap_or(DEFAULT_SPACING);
                egui::ComboBox::from_id_salt("paper-style")
                    .selected_text(options.style.label())
                    .show_ui(ui, |ui| {
                        for s in paper_styles(spacing) {
                            ui.selectable_value(&mut options.style, s, s.label());
                        }
                    });
                if let Some(sp) = options.style.spacing() {
                    let mut mm = sp / MM;
                    if ui
                        .add(
                            DragValue::new(&mut mm)
                                .range(3.0..=30.0)
                                .speed(0.1)
                                .suffix(" mm"),
                        )
                        .on_hover_text("Line spacing")
                        .changed()
                    {
                        options.style = options.style.with_spacing(mm * MM);
                    }
                }
            });
            ui.end_row();
        });

    if let Some(e) = error.as_deref() {
        ui.colored_label(Color32::from_rgb(220, 60, 60), e);
    }

    let (ok, cancel) = buttons(ui, "Create", !items.is_empty());
    if ok {
        app.settings.create = *options;
        let spec = CreateSpec {
            title: app.next_untitled_title(),
            setup: options.setup,
            image_fit: options.image_fit,
            text_size: options.text_size,
            sources: items.iter().map(|i| i.source.clone()).collect(),
        };
        app.create(spec);
        return Outcome::Close;
    }
    if cancel {
        return Outcome::Close;
    }
    Outcome::Keep
}

/// Points per millimetre.
const MM: f32 = 72.0 / 25.4;
/// Default ruling spacing (about 7 mm, like college-ruled paper).
const DEFAULT_SPACING: f32 = 20.0;

fn paper_styles(spacing: f32) -> [PaperStyle; 4] {
    [
        PaperStyle::Plain,
        PaperStyle::Lined { spacing },
        PaperStyle::Grid { spacing },
        PaperStyle::Dots { spacing },
    ]
}
