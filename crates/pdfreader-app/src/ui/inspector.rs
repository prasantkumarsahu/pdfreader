//! Right panel showing properties of the selected annotation or page object.

use egui::{RichText, TextEdit, Ui};
use pdf_core::{EditOp, ObjectKind};

use crate::app::ReaderApp;
use crate::document::Selected;
use crate::ui::dialogs::Dialog;
use crate::ui::icons;
use crate::util::{from_egui, to_egui};

pub fn inspector(app: &mut ReaderApp, ui: &mut Ui) {
    let Some(tab) = app.tab() else { return };
    let Some(sel) = tab.selected else { return };
    let mut ops = Vec::new();
    let mut dialog = None;
    let mut deselect = false;

    match sel {
        Selected::Annotation { page, index } => {
            let Some(a) = tab
                .detail(page)
                .and_then(|d| d.annotations.iter().find(|a| a.index == index))
                .cloned()
            else {
                ui.spinner();
                return;
            };
            ui.heading(a.kind.label());
            ui.weak(format!("Page {}", page + 1));
            ui.separator();
            let id = ui.make_persistent_id(("annot-edit", page, index));
            let mut contents: String = ui
                .data_mut(|d| d.get_temp(id))
                .unwrap_or_else(|| a.contents.clone());
            ui.label("Comment");
            let r = ui.add(
                TextEdit::multiline(&mut contents)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            ui.data_mut(|d| d.insert_temp(id, contents.clone()));
            if let Some(c) = a.color {
                ui.horizontal(|ui| {
                    ui.label("Color");
                    let mut e = to_egui(c);
                    if ui.color_edit_button_srgba(&mut e).changed() {
                        ops.push(EditOp::UpdateAnnotation {
                            page,
                            index,
                            contents: None,
                            color: Some(from_egui(e)),
                            rect: None,
                        });
                    }
                });
            }
            ui.horizontal(|ui| {
                let changed = contents != a.contents;
                if ui
                    .add_enabled(changed, egui::Button::new("Save comment"))
                    .clicked()
                    || (changed && r.lost_focus())
                {
                    ops.push(EditOp::UpdateAnnotation {
                        page,
                        index,
                        contents: Some(contents.clone()),
                        color: None,
                        rect: None,
                    });
                    ui.data_mut(|d| d.remove::<String>(id));
                }
                if ui
                    .button(RichText::new(format!("{} Delete", icons::TRASH)))
                    .clicked()
                {
                    ops.push(EditOp::DeleteAnnotation { page, index });
                    deselect = true;
                }
            });
        }
        Selected::Object { page, index } => {
            let Some(o) = tab
                .detail(page)
                .and_then(|d| d.objects.iter().find(|o| o.index == index))
                .cloned()
            else {
                ui.spinner();
                return;
            };
            let kind = match o.kind {
                ObjectKind::Text => "Text object",
                ObjectKind::Image => "Image",
                ObjectKind::Path => "Vector graphic",
                ObjectKind::Other => "Object",
            };
            ui.heading(kind);
            ui.weak(format!(
                "Page {} · {:.0} × {:.0} pt",
                page + 1,
                o.rect.width(),
                o.rect.height()
            ));
            ui.separator();
            if let Some(t) = &o.text {
                ui.label(RichText::new(t).italics());
                if let (Some(size), Some(font)) = (o.font_size, &o.font_name) {
                    ui.weak(format!("{font}, {size:.1} pt"));
                }
                if ui
                    .button(format!("{} Edit text…", icons::PENCIL_SIMPLE))
                    .clicked()
                {
                    dialog = Some(Dialog::EditText {
                        page,
                        index,
                        text: t.clone(),
                        size: o.font_size.unwrap_or(12.0),
                        color: o.color.unwrap_or(pdf_core::Color::BLACK),
                        font: o.font_name.clone().unwrap_or_default(),
                    });
                }
            }
            ui.label("Nudge");
            ui.horizontal(|ui| {
                for (label, dx, dy) in [
                    (icons::ARROW_LEFT, -2.0, 0.0),
                    (icons::ARROW_RIGHT, 2.0, 0.0),
                    (icons::ARROW_UP, 0.0, -2.0),
                    (icons::ARROW_DOWN, 0.0, 2.0),
                ] {
                    if ui.button(label).clicked() {
                        ops.push(EditOp::MoveObject {
                            page,
                            index,
                            dx,
                            dy,
                        });
                    }
                }
            });
            if ui
                .button(format!("{} Delete object", icons::TRASH))
                .clicked()
            {
                ops.push(EditOp::DeleteObject { page, index });
                deselect = true;
            }
        }
    }
    ui.add_space(8.0);
    if ui.button("Close").clicked() {
        deselect = true;
    }

    for op in ops {
        app.edit(op);
    }
    if dialog.is_some() {
        app.dialog = dialog;
    }
    if deselect && let Some(t) = app.tab_mut() {
        t.selected = None;
    }
}
