//! Page organizer: thumbnail grid with drag-to-reorder and page operations.

use egui::{Color32, Sense, Stroke, StrokeKind, Ui, vec2};
use pdf_core::{EditOp, Rotation};
use pdf_engine_pdfium::Request;

use crate::app::ReaderApp;
use crate::commands::Command;
use crate::ui::icons;
use crate::ui::style::ACCENT;

const CELL_W: f32 = 150.0;
const CELL_H: f32 = 220.0;

pub fn organizer(app: &mut ReaderApp, ui: &mut Ui) {
    let mode = app.reading_mode();
    let mut ops: Vec<EditOp> = Vec::new();
    let mut requests = Vec::new();
    let mut commands = Vec::new();

    egui::Frame::side_top_panel(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong("Organize pages");
            ui.weak("Drag pages to reorder · Ctrl+click to multi-select · right-click for actions");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Done").clicked() {
                    commands.push(Command::OrganizePages);
                }
                if ui.button(format!("{} Delete", icons::TRASH)).clicked() {
                    commands.push(Command::DeleteCurrentPage);
                }
                if ui.button(format!("{} Extract…", icons::EXPORT)).clicked() {
                    commands.push(Command::ExtractPages);
                }
                if ui
                    .button(icons::ARROW_COUNTER_CLOCKWISE)
                    .on_hover_text("Rotate counter-clockwise")
                    .clicked()
                {
                    commands.push(Command::RotateCcw);
                }
                if ui
                    .button(icons::ARROW_CLOCKWISE)
                    .on_hover_text("Rotate clockwise")
                    .clicked()
                {
                    commands.push(Command::RotateCw);
                }
                if ui
                    .button(format!("{} Insert from file…", icons::PLUS))
                    .clicked()
                {
                    commands.push(Command::InsertFromFile);
                }
                if ui.button(format!("{} Blank page", icons::PLUS)).clicked() {
                    commands.push(Command::InsertBlankPage);
                }
            });
        });
    });

    let Some(tab) = app.tabs.get_mut(app.active) else {
        return;
    };
    let Some(info) = tab.info.clone() else { return };
    let n = info.page_count();
    let cols = ((ui.available_width() - 16.0) / (CELL_W + 12.0))
        .floor()
        .max(1.0) as usize;
    let rows = n.div_ceil(cols);

    egui::ScrollArea::vertical()
        .id_salt(("organize", tab.id.0))
        .auto_shrink(false)
        .show_rows(ui, CELL_H + 12.0, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    for col in 0..cols {
                        let page = row * cols + col;
                        if page >= n {
                            break;
                        }
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(CELL_W, CELL_H), Sense::click_and_drag());
                        let size = info.page_sizes[page];
                        let s = ((CELL_W - 16.0) / size.w).min((CELL_H - 34.0) / size.h);
                        let img = egui::Rect::from_center_size(
                            egui::pos2(rect.center().x, rect.min.y + 8.0 + (CELL_H - 34.0) * 0.5),
                            vec2(size.w * s, size.h * s),
                        );
                        let selected = tab.organize_selected.contains(&page);
                        let painter = ui.painter();
                        if selected {
                            painter.rect_filled(rect, 6.0, ACCENT.gamma_multiply(0.18));
                        } else if resp.hovered() {
                            painter.rect_filled(
                                rect,
                                6.0,
                                ui.visuals().widgets.hovered.weak_bg_fill,
                            );
                        }
                        painter.rect_filled(img, 2.0, Color32::WHITE);
                        match tab.thumbnails.get(&page) {
                            Some((tex, rev)) => {
                                painter.image(
                                    tex.id(),
                                    img,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                                if *rev != tab.revision && tab.pending_thumb.insert(page) {
                                    requests.push(page);
                                }
                            }
                            None => {
                                if tab.pending_thumb.insert(page) {
                                    requests.push(page);
                                }
                            }
                        }
                        painter.rect_stroke(
                            img,
                            2.0,
                            Stroke::new(1.0, Color32::from_gray(150)),
                            StrokeKind::Outside,
                        );
                        painter.text(
                            egui::pos2(rect.center().x, rect.max.y - 12.0),
                            egui::Align2::CENTER_CENTER,
                            (page + 1).to_string(),
                            egui::FontId::proportional(13.0),
                            ui.visuals().text_color(),
                        );

                        // Drag and drop reordering.
                        resp.dnd_set_drag_payload(page);
                        if let Some(from) = resp.dnd_hover_payload::<usize>()
                            && *from != page
                        {
                            let left = ui
                                .input(|i| i.pointer.hover_pos())
                                .is_some_and(|p| p.x < rect.center().x);
                            let x = if left { rect.min.x } else { rect.max.x };
                            painter.line_segment(
                                [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
                                Stroke::new(3.0, ACCENT),
                            );
                        }
                        if let Some(from) = resp.dnd_release_payload::<usize>() {
                            let from = *from;
                            let left = ui
                                .input(|i| i.pointer.hover_pos())
                                .is_some_and(|p| p.x < rect.center().x);
                            let mut to = if left { page } else { page + 1 };
                            if from < to {
                                to -= 1;
                            }
                            if from != to {
                                ops.push(EditOp::MovePage {
                                    from,
                                    to: to.min(n - 1),
                                });
                                tab.organize_selected.clear();
                            }
                        }

                        if resp.clicked() {
                            let multi = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                            if !multi {
                                tab.organize_selected.clear();
                            }
                            if !tab.organize_selected.insert(page) {
                                tab.organize_selected.remove(&page);
                            }
                            tab.current_page = page;
                        }
                        if resp.double_clicked() {
                            tab.organize = false;
                            tab.go_to(page, None);
                        }
                        resp.context_menu(|ui| {
                            if !tab.organize_selected.contains(&page) {
                                tab.organize_selected.clear();
                                tab.organize_selected.insert(page);
                            }
                            let pages: Vec<usize> = {
                                let mut v: Vec<usize> =
                                    tab.organize_selected.iter().copied().collect();
                                v.sort_unstable();
                                v
                            };
                            if ui.button("Rotate clockwise").clicked() {
                                ops.push(EditOp::RotatePages {
                                    pages: pages.clone(),
                                    rotation: Rotation::R90,
                                });
                                ui.close();
                            }
                            if ui.button("Rotate counter-clockwise").clicked() {
                                ops.push(EditOp::RotatePages {
                                    pages: pages.clone(),
                                    rotation: Rotation::R270,
                                });
                                ui.close();
                            }
                            if ui.button("Duplicate").clicked() {
                                ops.push(EditOp::DuplicatePage { page });
                                ui.close();
                            }
                            if ui.button("Insert blank page after").clicked() {
                                ops.push(EditOp::InsertBlankPage { at: page + 1, size });
                                ui.close();
                            }
                            if ui.button("Extract…").clicked() {
                                commands.push(Command::ExtractPages);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Delete").clicked() {
                                ops.push(EditOp::DeletePages {
                                    pages: pages.clone(),
                                });
                                tab.organize_selected.clear();
                                ui.close();
                            }
                        });
                        ui.add_space(12.0);
                    }
                });
                ui.add_space(12.0);
            }
        });

    let (id, revision) = (tab.id, tab.revision);
    for page in requests {
        app.send(Request::Thumbnail {
            id,
            page,
            width: 220,
            mode,
            revision,
        });
    }
    for op in ops {
        app.edit(op);
    }
    for c in commands {
        app.queue(c);
    }
}
