//! Left sidebar: thumbnails, outline, annotations, search results.

use egui::{Color32, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use pdf_core::OutlineNode;
use pdf_engine_pdfium::Request;

use crate::app::ReaderApp;
use crate::document::Selected;
use crate::settings::SidebarTab;
use crate::ui::icons;
use crate::ui::style::ACCENT;
use crate::util::to_egui;

const THUMB_W: f32 = 132.0;

pub fn sidebar(app: &mut ReaderApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let tab = &mut app.settings.sidebar_tab;
        ui.selectable_value(tab, SidebarTab::Thumbnails, icons::IMAGE)
            .on_hover_text("Pages");
        ui.selectable_value(tab, SidebarTab::Outline, icons::TREE_STRUCTURE)
            .on_hover_text("Outline (bookmarks)");
        ui.selectable_value(tab, SidebarTab::Contents, icons::LIST_BULLETS)
            .on_hover_text("Contents (auto-detected)");
        ui.selectable_value(tab, SidebarTab::Annotations, icons::CHAT_TEXT)
            .on_hover_text("Annotations");
        ui.selectable_value(tab, SidebarTab::Search, icons::MAGNIFYING_GLASS)
            .on_hover_text("Search results");
    });
    ui.separator();
    match app.settings.sidebar_tab {
        SidebarTab::Thumbnails => thumbnails(app, ui),
        SidebarTab::Outline => outline(app, ui),
        SidebarTab::Contents => contents(app, ui),
        SidebarTab::Annotations => annotations(app, ui),
        SidebarTab::Search => search_results(app, ui),
    }
}

fn thumbnails(app: &mut ReaderApp, ui: &mut Ui) {
    let mode = app.reading_mode();
    let mut requests = Vec::new();
    let Some(tab) = app.tabs.get_mut(app.active) else {
        return;
    };
    let Some(info) = &tab.info else { return };
    let n = info.page_count();
    let sizes = info.page_sizes.clone();
    let row_h = THUMB_W * 1.42 + 26.0;
    let current = tab.current_page;
    let mut go = None;

    egui::ScrollArea::vertical()
        .id_salt(("thumbs", tab.id.0))
        .auto_shrink(false)
        .show_rows(ui, row_h, n, |ui, range| {
            for page in range {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let size = sizes[page];
                let scale = (THUMB_W / size.w).min((row_h - 26.0) / size.h);
                let box_size = vec2(size.w * scale, size.h * scale);
                let img_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.min.y + 4.0 + (row_h - 26.0) * 0.5),
                    box_size,
                );
                let painter = ui.painter();
                painter.rect_filled(img_rect, 2.0, Color32::WHITE);
                match tab.thumbnails.get(&page) {
                    Some((tex, rev)) => {
                        painter.image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if *rev != tab.revision && !tab.pending_thumb.contains(&page) {
                            requests.push(page);
                        }
                    }
                    None if !tab.pending_thumb.contains(&page) => requests.push(page),
                    None => {}
                }
                let stroke = if page == current {
                    Stroke::new(2.5, ACCENT)
                } else if resp.hovered() {
                    Stroke::new(1.0, ui.visuals().widgets.hovered.fg_stroke.color)
                } else {
                    Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
                };
                painter.rect_stroke(img_rect, 2.0, stroke, StrokeKind::Outside);
                painter.text(
                    egui::pos2(rect.center().x, img_rect.max.y + 12.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", page + 1),
                    egui::FontId::proportional(12.0),
                    ui.visuals().text_color(),
                );
                if resp.clicked() {
                    go = Some(page);
                }
            }
        });
    if let Some(p) = go {
        tab.go_to(p, None);
    }
    let id = tab.id;
    let revision = tab.revision;
    tab.pending_thumb.extend(requests.iter().copied());
    for page in requests {
        app.send(Request::Thumbnail {
            id,
            page,
            width: (THUMB_W * 1.5) as u32,
            mode,
            revision,
        });
    }
}

fn outline(app: &mut ReaderApp, ui: &mut Ui) {
    let Some(tab) = app.tabs.get_mut(app.active) else {
        return;
    };
    let Some(info) = &tab.info else { return };
    if info.outline.is_empty() {
        ui.weak("This document has no outline.");
        if ui.link("Generate contents automatically →").clicked() {
            app.settings.sidebar_tab = SidebarTab::Contents;
        }
        return;
    }
    let nodes = info.outline.clone();
    let mut go = None;
    egui::ScrollArea::vertical()
        .id_salt(("outline", tab.id.0))
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, n) in nodes.iter().enumerate() {
                outline_node(ui, n, &mut go, format!("outline/{i}"), tab.current_page);
            }
        });
    if let Some(p) = go {
        tab.go_to(p, None);
    }
}

fn contents(app: &mut ReaderApp, ui: &mut Ui) {
    let Some(tab) = app.tabs.get(app.active) else {
        return;
    };
    if tab.info.is_none() {
        return;
    }
    if tab.contents.revision != Some(tab.revision) {
        app.analyze_contents();
    }
    let mut reanalyze = false;
    let mut save = false;
    // (done, total, model loaded) of a topic run for this tab.
    #[cfg(feature = "local-ai")]
    let titling = app
        .topic_job
        .as_ref()
        .filter(|j| Some(j.doc) == app.tab().map(|t| t.id))
        .map(|j| (j.done, j.total, j.ready));
    #[cfg(not(feature = "local-ai"))]
    let titling: Option<(usize, usize, bool)> = None;
    #[cfg(feature = "local-ai")]
    let (mut add_topics, mut stop_topics) = (false, false);
    let tab = &mut app.tabs[app.active];
    let c = &tab.contents;
    // `Sides` rather than a right-to-left layout, which would claim the full
    // width and stop the resizable sidebar from getting narrower.
    egui::containers::Sides::new()
        .shrink_left()
        .truncate()
        .show(
            ui,
            |ui| {
                if let Some((done, total, ready)) = titling {
                    ui.spinner();
                    ui.weak(if ready {
                        format!("Titling page {}/{total}", (done + 1).min(total))
                    } else {
                        "Loading the AI model…".to_string()
                    });
                } else if c.done {
                    let n = crate::app::count_nodes(&c.view);
                    ui.weak(format!("{n} entr{}", if n == 1 { "y" } else { "ies" }));
                } else {
                    ui.spinner();
                    ui.weak(format!(
                        "Analyzing {}/{} pages",
                        c.analyzed,
                        c.total.max(c.analyzed)
                    ));
                }
            },
            |ui| {
                save = ui
                    .add_enabled(
                        c.done && !c.view.is_empty() && titling.is_none(),
                        egui::Button::new(icons::BOOKMARK_SIMPLE),
                    )
                    .on_hover_text("Save as bookmarks in the PDF")
                    .clicked();
                reanalyze = ui
                    .add_enabled(c.done, egui::Button::new(icons::ARROW_CLOCKWISE))
                    .on_hover_text("Analyze again")
                    .clicked();
                #[cfg(feature = "local-ai")]
                if titling.is_some() {
                    stop_topics = ui
                        .button(icons::X)
                        .on_hover_text("Stop writing topic titles")
                        .clicked();
                } else {
                    add_topics = ui
                        .add_enabled(c.done, egui::Button::new(icons::SPARKLE))
                        .on_hover_text("Add topic titles with local AI")
                        .clicked();
                }
            },
        );
    ui.separator();
    if c.done && c.view.is_empty() && titling.is_none() {
        ui.weak(if c.lines.is_empty() {
            "No text found. Scanned pages need OCR, which is not supported."
        } else if cfg!(feature = "local-ai") {
            "No headings found in this document. Try topic titles from the local AI."
        } else {
            "No headings found in this document."
        });
    }
    let nodes = c.view.clone();
    let mut go = None;
    egui::ScrollArea::vertical()
        .id_salt(("contents", tab.id.0))
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, n) in nodes.iter().enumerate() {
                outline_node(ui, n, &mut go, format!("contents/{i}"), tab.current_page);
            }
        });
    if let Some(p) = go {
        tab.go_to(p, None);
    }
    if reanalyze {
        app.analyze_contents();
    }
    if save {
        app.save_contents_as_bookmarks();
    }
    #[cfg(feature = "local-ai")]
    {
        if add_topics {
            app.queue(crate::commands::Command::AddTopicTitles);
        }
        if stop_topics {
            app.topic_job = None;
        }
    }
}

fn outline_node(
    ui: &mut Ui,
    node: &OutlineNode,
    go: &mut Option<usize>,
    path: String,
    current: usize,
) {
    let label = if node.title.is_empty() {
        "(untitled)".to_string()
    } else {
        node.title.clone()
    };
    let is_current = node.page == Some(current);
    let text = if is_current {
        RichText::new(&label).strong()
    } else {
        RichText::new(&label)
    };
    if node.children.is_empty() {
        let r = ui.add(egui::Button::selectable(is_current, text).wrap());
        if r.clicked() {
            *go = node.page;
        }
    } else {
        let id = ui.make_persistent_id(&path);
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                // Wrap so long titles don't set a minimum sidebar width.
                if ui
                    .add(egui::Button::selectable(is_current, text).wrap())
                    .clicked()
                {
                    *go = node.page;
                }
            })
            .body(|ui| {
                for (i, c) in node.children.iter().enumerate() {
                    outline_node(ui, c, go, format!("{path}/{i}"), current);
                }
            });
    }
}

fn annotations(app: &mut ReaderApp, ui: &mut Ui) {
    let Some(tab) = app.tab() else { return };
    let (id, revision) = (tab.id, tab.revision);
    let fresh = app
        .annotations
        .as_ref()
        .is_some_and(|(aid, rev, _)| *aid == id && *rev == revision);
    if !fresh {
        // Mark as requested so we only ask once per revision.
        app.annotations = Some((id, revision, Vec::new()));
        app.send(Request::Annotations { id });
        ui.spinner();
        return;
    }
    let list = app
        .annotations
        .as_ref()
        .map(|(_, _, l)| l.clone())
        .unwrap_or_default();
    if list.is_empty() {
        ui.weak(
            "No annotations yet. Use the Annotate tools to add highlights, notes and drawings.",
        );
        return;
    }
    let mut select = None;
    egui::ScrollArea::vertical()
        .id_salt(("annots", id.0))
        .auto_shrink(false)
        .show(ui, |ui| {
            let mut last_page = usize::MAX;
            for a in &list {
                if a.page != last_page {
                    last_page = a.page;
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Page {}", a.page + 1)).strong());
                }
                ui.horizontal(|ui| {
                    let c = a.color.map(to_egui).unwrap_or(Color32::GRAY);
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, c);
                    let text = if a.contents.is_empty() {
                        a.kind.label().to_string()
                    } else {
                        format!(
                            "{}: {}",
                            a.kind.label(),
                            a.contents.lines().next().unwrap_or_default()
                        )
                    };
                    if ui.selectable_label(false, text).clicked() {
                        select = Some((a.page, a.index, a.rect.min));
                    }
                });
            }
        });
    if let Some((page, index, at)) = select
        && let Some(t) = app.tab_mut()
    {
        t.go_to(page, Some(at));
        t.selected = Some(Selected::Annotation { page, index });
    }
}

fn search_results(app: &mut ReaderApp, ui: &mut Ui) {
    let Some(tab) = app.tabs.get_mut(app.active) else {
        return;
    };
    if tab.search.query.is_empty() {
        ui.weak("Press Ctrl+F to search.");
        return;
    }
    ui.weak(format!(
        "{} results for “{}”{}",
        tab.search.hits.len(),
        tab.search.query,
        if tab.search.done {
            ""
        } else {
            " (searching…)"
        }
    ));
    let mut go = None;
    let current = tab.search.current;
    egui::ScrollArea::vertical()
        .id_salt(("search", tab.id.0))
        .auto_shrink(false)
        .show_rows(ui, 36.0, tab.search.hits.len(), |ui, range| {
            for i in range {
                let hit = &tab.search.hits[i];
                let r = ui.add_sized(
                    vec2(ui.available_width(), 34.0),
                    egui::Button::selectable(
                        current == Some(i),
                        RichText::new(format!("p. {}  {}", hit.page + 1, hit.context)).small(),
                    )
                    .wrap_mode(egui::TextWrapMode::Truncate),
                );
                if r.clicked() {
                    go = Some(i);
                }
            }
        });
    if let Some(i) = go {
        tab.search.current = Some(i);
        let hit = &tab.search.hits[i];
        let (page, at) = (hit.page, hit.rects.first().map(|r| r.min));
        tab.go_to(page, at);
    }
}
