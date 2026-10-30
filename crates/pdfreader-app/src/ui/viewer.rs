//! The document canvas: page layout, rendering, overlays and tool input.

use egui::{
    Color32, CursorIcon, Pos2, Rect as ERect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use pdf_core::layout::{self, Spacing, ViewMode, ZoomMode};
use pdf_core::{
    AnnotKind, EditOp, FieldKind, LinkTarget, MarkupKind, ObjectKind, Point, Rect, Size, text,
};
use pdf_engine_pdfium::Request;

use crate::app::ReaderApp;
use crate::document::{DocTab, Gesture, Selected, TextSelection};
use crate::tools::Tool;
use crate::ui::dialogs::Dialog;
use crate::ui::style::{ACCENT, HIT, HIT_CURRENT, SELECTION};

const PREFETCH: f32 = 600.0;

/// Converts a page view-space rect to screen space.
fn to_screen(tab: &DocTab, origin: Pos2, page: usize, r: Rect) -> Option<ERect> {
    tab.layout.page_to_layout(page, r).map(|l| {
        ERect::from_min_max(
            origin + vec2(l.min.x, l.min.y),
            origin + vec2(l.max.x, l.max.y),
        )
    })
}

fn pt(p: Point) -> Pos2 {
    pos2(p.x, p.y)
}

pub fn viewer(app: &mut ReaderApp, ui: &mut Ui) {
    let ppp = ui.ctx().pixels_per_point();
    let max_side = ui.input(|i| i.max_texture_side) as f32;
    let mode = app.reading_mode();
    let presenting = app.presentation.is_some();
    let tool = if presenting { Tool::Hand } else { app.tool };
    let tools = app.settings.tools.clone();
    let author = app.settings.author_name.clone();
    let signature = app.signature.clone();
    let typed_signature = app.typed_signature.clone();
    let mut requests: Vec<Request> = Vec::new();
    let mut ops: Vec<EditOp> = Vec::new();
    let mut dialog: Option<Dialog> = None;
    let mut open_url: Option<String> = None;
    let mut toast: Option<String> = None;

    let Some(tab) = app.tabs.get_mut(app.active) else {
        return;
    };
    let Some(info) = tab.info.clone() else { return };
    let sizes = &info.page_sizes;
    if sizes.is_empty() {
        ui.centered_and_justified(|ui| ui.label("This document has no pages."));
        return;
    }
    let spacing = if presenting {
        Spacing {
            margin: 0.0,
            gap: 0.0,
        }
    } else {
        Spacing::default()
    };
    let avail = ui.available_rect_before_wrap();
    let viewport_size = Size::new(avail.width(), avail.height());

    // ---- zoom with Ctrl+wheel / pinch, anchored at the pointer ----
    let zoom_delta = if ui.rect_contains_pointer(avail) {
        ui.input(|i| i.zoom_delta())
    } else {
        1.0
    };
    let old_zoom = tab.layout.zoom;
    if (zoom_delta - 1.0).abs() > f32::EPSILON && old_zoom > 0.0 {
        let new_zoom = layout::clamp_zoom(old_zoom * zoom_delta);
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            let screen_off = p - avail.min;
            let lp = Point::new(tab.scroll.x + screen_off.x, tab.scroll.y + screen_off.y);
            if let Some((page, local)) = tab.layout.hit_test(lp) {
                tab.zoom_anchor = Some((page, local, screen_off));
            }
        }
        tab.zoom = ZoomMode::Custom(new_zoom);
    }

    let reference = sizes[tab.current_page.min(sizes.len() - 1)];
    let zoom = layout::resolve_zoom(tab.zoom, tab.view, reference, viewport_size, spacing);

    // Keep the view centred on the same content when zoom changes without an anchor.
    if old_zoom > 0.0
        && (zoom - old_zoom).abs() > 1e-4
        && tab.zoom_anchor.is_none()
        && tab.pending_page.is_none()
    {
        let center = vec2(avail.width() * 0.5, avail.height() * 0.5);
        let lp = Point::new(tab.scroll.x + center.x, tab.scroll.y + center.y);
        if let Some((page, local)) = tab.layout.hit_test(lp) {
            tab.zoom_anchor = Some((page, local, center));
        }
    }

    tab.layout = layout::compute_layout(
        sizes,
        tab.view,
        zoom,
        avail.width(),
        tab.current_page,
        spacing,
    );

    // ---- resolve pending scroll targets ----
    let mut scroll_to: Option<Vec2> = tab.pending_scroll.take();
    if let Some((page, local, screen_off)) = tab.zoom_anchor.take()
        && let Some(slot) = tab.layout.slot(page)
    {
        let x = slot.rect.min.x + local.x * zoom - screen_off.x;
        let y = slot.rect.min.y + local.y * zoom - screen_off.y;
        scroll_to = Some(vec2(x.max(0.0), y.max(0.0)));
    }
    if let Some((page, at)) = tab.pending_page.take() {
        if tab.view == ViewMode::SinglePage {
            tab.layout =
                layout::compute_layout(sizes, tab.view, zoom, avail.width(), page, spacing);
        }
        if let Some(slot) = tab.layout.slot(page) {
            let (x, y) = match at {
                Some(p) => (
                    (slot.rect.min.x + p.x * zoom - avail.width() * 0.3).max(0.0),
                    slot.rect.min.y + p.y * zoom - avail.height() * 0.3,
                ),
                None => (tab.scroll.x, slot.rect.min.y - spacing.margin * 0.5),
            };
            scroll_to = Some(vec2(x, y.max(0.0)));
        }
    }

    let hand_drag = tool == Tool::Hand || ui.input(|i| i.pointer.middle_down());
    let mut area = egui::ScrollArea::both()
        .id_salt(("viewer", tab.id.0))
        .auto_shrink(false)
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: egui::scroll_area::DragScroll::Never,
            ..Default::default()
        });
    if let Some(off) = scroll_to {
        area = area.scroll_offset(off);
    }

    let total = tab.layout.total;
    let canvas_salt = ("viewer-canvas", tab.id.0);
    let output = area.show_viewport(ui, |ui, viewport| {
        let (canvas, _) = ui.allocate_exact_size(vec2(total.w, total.h), Sense::hover());
        // The side panels' resize handles reach a few points into this area;
        // keep the canvas out of that strip so dragging a panel edge resizes
        // the panel instead of panning or selecting text.
        let grab = ui.style().interaction.resize_grab_radius_side;
        let clip = ui.clip_rect();
        let hit = canvas.intersect(ERect::from_x_y_ranges(
            clip.min.x + grab..=clip.max.x - grab,
            clip.y_range(),
        ));
        let resp = ui.interact(
            hit,
            ui.make_persistent_id(canvas_salt),
            Sense::click_and_drag(),
        );
        let origin = canvas.min;
        let painter = ui.painter_at(ui.clip_rect());
        let visible_top = viewport.min.y;
        let visible_bottom = viewport.max.y;

        let slots: Vec<_> = tab
            .layout
            .visible(visible_top - PREFETCH, visible_bottom + PREFETCH)
            .copied()
            .collect();
        for slot in &slots {
            let page = slot.page;
            let r = ERect::from_min_max(
                origin + vec2(slot.rect.min.x, slot.rect.min.y),
                origin + vec2(slot.rect.max.x, slot.rect.max.y),
            );
            let on_screen = slot.rect.max.y >= visible_top && slot.rect.min.y <= visible_bottom;

            // Page background + shadow.
            if !presenting {
                painter.rect_filled(
                    r.translate(vec2(1.5, 2.5)),
                    2.0,
                    Color32::from_black_alpha(50),
                );
            }
            let paper = match app_reading_bg(mode) {
                Some(c) => c,
                None => Color32::WHITE,
            };
            painter.rect_filled(r, 0.0, paper);

            // Texture (possibly stale or low-res while a fresh render is in flight).
            let size = sizes[page];
            let mut desired = zoom * ppp;
            let max_dim = size.w.max(size.h);
            if max_dim * desired > max_side {
                desired = max_side / max_dim;
            }
            let uv = ERect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let needs_render = match tab.textures.get(&page) {
                Some(t) => {
                    painter.image(t.texture.id(), r, uv, Color32::WHITE);
                    t.revision != tab.revision
                        || t.mode != mode
                        || ((t.scale - desired).abs() / desired) > 0.08
                }
                None => {
                    if let Some((thumb, _)) = tab.thumbnails.get(&page) {
                        painter.image(thumb.id(), r, uv, Color32::WHITE);
                    }
                    true
                }
            };
            let pending = tab.pending_render.get(&page).is_some_and(|&(rev, s, m)| {
                rev == tab.revision && m == mode && ((s - desired).abs() / desired) < 0.08
            });
            if needs_render
                && !pending
                && (on_screen || slot.rect.min.y <= visible_bottom + PREFETCH * 0.5)
            {
                tab.pending_render
                    .insert(page, (tab.revision, desired, mode));
                requests.push(Request::Render {
                    id: tab.id,
                    page,
                    scale: desired,
                    mode,
                    revision: tab.revision,
                });
            }
            if needs_render
                && !tab.textures.contains_key(&page)
                && on_screen
                && !tab.thumbnails.contains_key(&page)
            {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "Loading…",
                    egui::FontId::proportional(14.0),
                    Color32::GRAY,
                );
            }

            // Page detail (text, links, annotations) for overlays and interaction.
            let detail_fresh = tab
                .details
                .get(&page)
                .is_some_and(|(rev, _)| *rev == tab.revision);
            if !detail_fresh && on_screen && tab.pending_detail.get(&page) != Some(&tab.revision) {
                tab.pending_detail.insert(page, tab.revision);
                requests.push(Request::Detail {
                    id: tab.id,
                    page,
                    revision: tab.revision,
                });
            }
        }

        draw_overlays(tab, &painter, origin, &slots, tool, &info.has_form);
        field_editor(tab, ui, origin, &mut ops);
        let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos());

        // ---- hover feedback ----
        if let Some(p) = resp.hover_pos() {
            let lp = Point::new(p.x - origin.x, p.y - origin.y);
            let mut cursor = tool.cursor();
            if let Some((page, local)) = tab.layout.hit_test(lp) {
                if let Some(d) = tab.detail(page) {
                    if tool == Tool::Select {
                        if d.links.iter().any(|l| l.rect.contains(local))
                            || d.fields.iter().any(|f| f.rect.contains(local))
                        {
                            cursor = CursorIcon::PointingHand;
                        } else if !d
                            .text
                            .glyphs
                            .iter()
                            .any(|g| g.rect.expand(2.0).contains(local))
                        {
                            cursor = CursorIcon::Default;
                        }
                        if let Some(l) = d.links.iter().find(|l| l.rect.contains(local))
                            && let LinkTarget::Uri(u) = &l.target
                        {
                            resp.clone().on_hover_text_at_pointer(u.clone());
                        }
                    }
                    if tool == Tool::EditContent && object_at(d, local).is_some() {
                        cursor = CursorIcon::Move;
                    }
                }
            } else if tool != Tool::Hand {
                cursor = CursorIcon::Default;
            }
            if hand_drag && resp.dragged() {
                cursor = CursorIcon::Grabbing;
            }
            ui.ctx().set_cursor_icon(cursor);
        }

        // ---- input ----
        if hand_drag {
            if resp.dragged() {
                let d = resp.drag_delta();
                tab.pending_scroll = Some(vec2(
                    (tab.scroll.x - d.x).max(0.0),
                    (tab.scroll.y - d.y).max(0.0),
                ));
            }
            if presenting && resp.clicked() {
                let next = (tab.current_page + 1).min(tab.page_count().saturating_sub(1));
                tab.scroll_to_page(next);
            }
            if presenting && resp.secondary_clicked() {
                let prev = tab.current_page.saturating_sub(1);
                tab.scroll_to_page(prev);
            }
        } else if let Some(p) = pointer {
            let lp = Point::new(p.x - origin.x, p.y - origin.y);
            let hit = tab.layout.hit_test(lp);
            handle_tool(
                tab,
                tool,
                &resp,
                hit,
                lp,
                &tools,
                &author,
                signature.as_deref(),
                typed_signature.as_deref(),
                &mut ops,
                &mut dialog,
                &mut open_url,
                &mut toast,
                ui,
            );
        }

        // Context menu.
        resp.context_menu(|ui| {
            let has_sel = tab.selection.is_some();
            if ui.add_enabled(has_sel, egui::Button::new("Copy")).clicked() {
                if let Some(t) = tab.selected_text() {
                    ui.ctx().copy_text(t);
                }
                ui.close();
            }
            if has_sel {
                for (label, kind) in [
                    ("Highlight", MarkupKind::Highlight),
                    ("Underline", MarkupKind::Underline),
                    ("Strikethrough", MarkupKind::StrikeOut),
                ] {
                    if ui.button(label).clicked() {
                        if let Some(op) = markup_from_selection(tab, kind, tools.highlight) {
                            ops.push(op);
                        }
                        tab.selection = None;
                        ui.close();
                    }
                }
            }
            if let Some(Selected::Annotation { page, index } | Selected::Object { page, index }) =
                tab.selected
                && ui.button("Delete selected").clicked()
            {
                ops.push(match tab.selected {
                    Some(Selected::Object { .. }) => EditOp::DeleteObject { page, index },
                    _ => EditOp::DeleteAnnotation { page, index },
                });
                tab.selected = None;
                ui.close();
            }
            ui.separator();
            if ui.button("Rotate page clockwise").clicked() {
                ops.push(EditOp::RotatePages {
                    pages: vec![tab.current_page],
                    rotation: pdf_core::Rotation::R90,
                });
                ui.close();
            }
        });
    });

    tab.scroll = output.state.clamped_offset();
    tab.viewport = output.inner_rect;
    if scroll_to.is_none() && tab.pending_page.is_none() {
        let top = tab.scroll.y;
        if let Some(p) = tab
            .layout
            .current_page(top, top + output.inner_rect.height())
        {
            tab.current_page = p;
        }
    }

    // Evict textures far from the viewport to bound GPU memory.
    let keep: Vec<usize> = tab
        .layout
        .visible(
            tab.scroll.y - PREFETCH * 3.0,
            tab.scroll.y + output.inner_rect.height() + PREFETCH * 3.0,
        )
        .map(|s| s.page)
        .collect();
    tab.textures.retain(|p, _| keep.contains(p));
    if tab.details.len() > 40 {
        let cur = tab.current_page;
        tab.details.retain(|p, _| p.abs_diff(cur) < 15);
    }

    for r in requests {
        app.send(r);
    }
    for op in ops {
        app.edit(op);
    }
    if let Some(d) = dialog {
        app.dialog = Some(d);
    }
    if let Some(u) = open_url {
        ui.ctx().open_url(egui::OpenUrl::new_tab(u));
    }
    if let Some(t) = toast {
        app.toast(t);
    }
}

/// Inline editor for the form field being filled.
fn field_editor(tab: &mut DocTab, ui: &mut Ui, origin: Pos2, ops: &mut Vec<EditOp>) {
    let Some((page, annot, mut value)) = tab.editing_field.take() else {
        return;
    };
    let Some(field) = tab
        .detail(page)
        .and_then(|d| d.fields.iter().find(|f| f.annot_index == annot))
        .cloned()
    else {
        return;
    };
    let Some(sr) = to_screen(tab, origin, page, field.rect) else {
        return;
    };
    let mut keep = true;
    match field.kind {
        FieldKind::ComboBox | FieldKind::ListBox if !field.options.is_empty() => {
            let mut chosen = None;
            ui.put(sr, |ui: &mut Ui| {
                egui::ComboBox::from_id_salt(("field", page, annot))
                    .selected_text(value.clone())
                    .width(sr.width())
                    .show_ui(ui, |ui| {
                        for o in &field.options {
                            if ui.selectable_label(*o == value, o).clicked() {
                                chosen = Some(o.clone());
                            }
                        }
                    })
                    .response
            });
            if let Some(c) = chosen {
                ops.push(EditOp::SetFieldText {
                    page,
                    annot_index: annot,
                    value: c,
                });
                keep = false;
            }
        }
        _ => {
            let r = ui.put(
                sr,
                egui::TextEdit::singleline(&mut value).font(egui::FontId::proportional(
                    (sr.height() * 0.6).clamp(9.0, 20.0),
                )),
            );
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if r.lost_focus() {
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && value != field.value {
                    ops.push(EditOp::SetFieldText {
                        page,
                        annot_index: annot,
                        value: value.clone(),
                    });
                }
                keep = false;
            }
        }
    }
    if keep {
        tab.editing_field = Some((page, annot, value));
    }
}

fn app_reading_bg(mode: pdf_engine_pdfium::RenderMode) -> Option<Color32> {
    match mode {
        pdf_engine_pdfium::RenderMode::Night => Some(Color32::from_gray(24)),
        pdf_engine_pdfium::RenderMode::Sepia => Some(Color32::from_rgb(244, 236, 216)),
        pdf_engine_pdfium::RenderMode::Normal => None,
    }
}

fn object_at(d: &pdf_core::PageDetail, p: Point) -> Option<usize> {
    d.objects
        .iter()
        .filter(|o| o.rect.expand(1.5).contains(p))
        .min_by(|a, b| {
            let rank =
                |o: &pdf_core::PageObjectInfo| if o.kind == ObjectKind::Text { 0 } else { 1 };
            rank(a).cmp(&rank(b)).then(
                (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height())),
            )
        })
        .map(|o| o.index)
}

fn annotation_at(d: &pdf_core::PageDetail, p: Point) -> Option<usize> {
    d.annotations
        .iter()
        .filter(|a| a.kind.is_user_markup() && a.rect.expand(2.0).contains(p))
        .min_by(|a, b| {
            (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height()))
        })
        .map(|a| a.index)
}

fn markup_from_selection(tab: &DocTab, kind: MarkupKind, color: pdf_core::Color) -> Option<EditOp> {
    let sel = tab.selection?;
    let d = tab.detail(sel.page)?;
    let rects = text::line_rects(&d.text.glyphs, sel.range);
    let note = text::text_of(&d.text.glyphs, sel.range);
    (!rects.is_empty()).then(|| EditOp::AddMarkup {
        page: sel.page,
        kind,
        rects,
        color,
        note: note.chars().take(500).collect(),
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_tool(
    tab: &mut DocTab,
    tool: Tool,
    resp: &egui::Response,
    hit: Option<(usize, Point)>,
    lp: Point,
    tools: &crate::settings::ToolDefaults,
    author: &str,
    signature: Option<&[Vec<Point>]>,
    typed_signature: Option<&str>,
    ops: &mut Vec<EditOp>,
    dialog: &mut Option<Dialog>,
    open_url: &mut Option<String>,
    toast: &mut Option<String>,
    ui: &Ui,
) {
    let _ = author;
    // Page-local point for the gesture's page even when the pointer leaves it.
    let local_on = |tab: &DocTab, page: usize| -> Option<Point> {
        tab.layout.slot(page).map(|s| {
            let z = tab.layout.zoom;
            let x = ((lp.x - s.rect.min.x) / z).clamp(0.0, s.rect.width() / z);
            let y = ((lp.y - s.rect.min.y) / z).clamp(0.0, s.rect.height() / z);
            Point::new(x, y)
        })
    };

    // ---- drag start ----
    if resp.drag_started()
        && let Some((page, local)) = hit
    {
        tab.gesture = if tool.selects_text() {
            tab.selection = None;
            Some(Gesture::Text {
                page,
                anchor: local,
            })
        } else if tool == Tool::Ink {
            Some(Gesture::Ink {
                page,
                points: vec![local],
            })
        } else if tool.drags_rect() {
            Some(Gesture::Rect {
                page,
                from: local,
                to: local,
            })
        } else if tool == Tool::EditContent {
            tab.detail(page)
                .and_then(|d| object_at(d, local))
                .map(|index| {
                    tab.selected = Some(Selected::Object { page, index });
                    Gesture::MoveObject {
                        page,
                        index,
                        start: local,
                        delta: Point::default(),
                    }
                })
        } else {
            None
        };
    }

    // ---- drag update ----
    if resp.dragged() {
        let gpage = match &tab.gesture {
            Some(
                Gesture::Text { page, .. }
                | Gesture::Ink { page, .. }
                | Gesture::Rect { page, .. }
                | Gesture::MoveObject { page, .. },
            ) => Some(*page),
            _ => None,
        };
        if let Some(page) = gpage
            && let Some(cur) = local_on(tab, page)
        {
            let mut text_anchor = None;
            match &mut tab.gesture {
                Some(Gesture::Text { anchor, .. }) => text_anchor = Some(*anchor),
                Some(Gesture::Ink { points, .. }) => {
                    if points
                        .last()
                        .is_none_or(|l| (l.x - cur.x).abs() + (l.y - cur.y).abs() > 0.8)
                    {
                        points.push(cur);
                    }
                }
                Some(Gesture::Rect { to, .. }) => *to = cur,
                Some(Gesture::MoveObject { start, delta, .. }) => {
                    *delta = Point::new(cur.x - start.x, cur.y - start.y)
                }
                _ => {}
            }
            if let Some(anchor) = text_anchor {
                tab.selection = tab
                    .detail(page)
                    .and_then(|d| text::selection_range(&d.text.glyphs, anchor, cur))
                    .map(|range| TextSelection { page, range });
            }
        }
    }

    // ---- drag end ----
    if resp.drag_stopped() {
        match tab.gesture.take() {
            Some(Gesture::Text { page, .. }) => {
                if let Some(kind) = tool.markup() {
                    match markup_from_selection(tab, kind, tools.highlight) {
                        Some(op) => ops.push(op),
                        None => *toast = Some("Drag across text to mark it up".into()),
                    }
                    tab.selection = None;
                }
                let _ = page;
            }
            Some(Gesture::Ink { page, points }) => {
                if points.len() > 1 {
                    ops.push(EditOp::AddInk {
                        page,
                        strokes: vec![points],
                        color: tools.ink,
                        width: tools.ink_width,
                    });
                }
            }
            Some(Gesture::Rect { page, from, to }) => {
                let r = Rect::from_points(from, to);
                let tiny = r.width() < 4.0 && r.height() < 4.0;
                match tool {
                    t if t.shape().is_some() && !tiny => ops.push(EditOp::AddShape {
                        page,
                        shape: t.shape().expect("shape tool"),
                        from,
                        to,
                        stroke: tools.shape_stroke,
                        width: tools.shape_width,
                        fill: tools.shape_fill,
                    }),
                    Tool::TextBox => {
                        let r = if tiny {
                            Rect::from_xywh(from.x, from.y, 200.0, 60.0)
                        } else {
                            r
                        };
                        *dialog = Some(Dialog::TextBox {
                            page,
                            rect: r,
                            text: String::new(),
                            style: tools.text.clone(),
                        });
                    }
                    Tool::Whiteout if !tiny => ops.push(EditOp::Whiteout { page, rect: r }),
                    Tool::Redact if !tiny => tab.redactions.push((page, r)),
                    Tool::Image if !tiny => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg"])
                            .pick_file()
                        {
                            match std::fs::read(&path) {
                                Ok(bytes) => {
                                    let rect = fit_image(&bytes, r);
                                    ops.push(EditOp::AddImage {
                                        page,
                                        rect,
                                        image: bytes,
                                    });
                                }
                                Err(e) => *toast = Some(format!("Could not read image: {e}")),
                            }
                        }
                    }
                    Tool::Signature if !tiny => match signature {
                        Some(strokes) => {
                            let rect = fit_aspect(r, crate::ui::dialogs::SIGNATURE_ASPECT);
                            ops.push(EditOp::AddSignature {
                                page,
                                rect,
                                strokes: strokes.to_vec(),
                                color: tools.ink,
                                width: tools.ink_width.max(1.0),
                            });
                        }
                        None => match typed_signature {
                            Some(name) => {
                                let size = (r.height() * 0.7).clamp(8.0, 72.0);
                                let style = pdf_core::TextStyle {
                                    font: pdf_core::StdFont::TimesItalic,
                                    size,
                                    color: tools.ink,
                                };
                                ops.push(EditOp::AddText {
                                    page,
                                    at: r.min,
                                    text: name.to_string(),
                                    style,
                                });
                            }
                            None => *dialog = Some(Dialog::signature(None)),
                        },
                    },
                    _ => {}
                }
            }
            Some(Gesture::MoveObject {
                page, index, delta, ..
            }) if delta.x.abs() > 0.5 || delta.y.abs() > 0.5 => {
                ops.push(EditOp::MoveObject {
                    page,
                    index,
                    dx: delta.x,
                    dy: delta.y,
                });
            }
            Some(Gesture::MoveObject { .. }) | None => {}
        }
    }

    // ---- clicks ----
    if resp.double_clicked() {
        if let Some((page, local)) = hit {
            match tool {
                Tool::Select => {
                    if let Some(d) = tab.detail(page)
                        && let Some(i) = text::glyph_at(&d.text.glyphs, local, 4.0)
                    {
                        tab.selection = Some(TextSelection {
                            page,
                            range: text::word_at(&d.text.glyphs, i),
                        });
                    }
                }
                Tool::EditContent => {
                    if let Some(d) = tab.detail(page)
                        && let Some(o) = object_at(d, local)
                            .and_then(|i| d.objects.iter().find(|o| o.index == i))
                        && o.kind == ObjectKind::Text
                    {
                        *dialog = Some(Dialog::EditText {
                            page,
                            index: o.index,
                            text: o.text.clone().unwrap_or_default(),
                            size: o.font_size.unwrap_or(12.0),
                            color: o.color.unwrap_or(pdf_core::Color::BLACK),
                            font: o.font_name.clone().unwrap_or_default(),
                        });
                    }
                }
                _ => {}
            }
        }
    } else if resp.clicked() {
        let Some((page, local)) = hit else {
            tab.selection = None;
            tab.selected = None;
            return;
        };
        match tool {
            Tool::Select => {
                tab.selection = None;
                tab.selected = None;
                let Some(d) = tab.detail(page).cloned() else {
                    return;
                };
                if let Some(f) = d.fields.iter().find(|f| f.rect.contains(local)) {
                    match f.kind {
                        FieldKind::Checkbox => ops.push(EditOp::SetFieldChecked {
                            page,
                            annot_index: f.annot_index,
                            checked: !f.checked,
                        }),
                        FieldKind::Radio => ops.push(EditOp::SetFieldChecked {
                            page,
                            annot_index: f.annot_index,
                            checked: true,
                        }),
                        FieldKind::Text | FieldKind::ComboBox | FieldKind::ListBox => {
                            tab.editing_field = Some((page, f.annot_index, f.value.clone()));
                        }
                        FieldKind::Signature => {
                            *toast = Some("Use the Signature tool to sign this field".into())
                        }
                        _ => {}
                    }
                    return;
                }
                if let Some(l) = d.links.iter().find(|l| l.rect.contains(local)) {
                    match &l.target {
                        LinkTarget::Page(p) => tab.go_to(*p, None),
                        LinkTarget::Uri(u) => *open_url = Some(u.clone()),
                    }
                    return;
                }
                if let Some(index) = annotation_at(&d, local) {
                    tab.selected = Some(Selected::Annotation { page, index });
                }
            }
            Tool::EditContent => {
                tab.selected = tab
                    .detail(page)
                    .and_then(|d| object_at(d, local))
                    .map(|index| Selected::Object { page, index });
            }
            Tool::Note => {
                *dialog = Some(Dialog::Note {
                    page,
                    at: local,
                    text: String::new(),
                    color: tools.note,
                });
            }
            Tool::AddText => {
                *dialog = Some(Dialog::AddText {
                    page,
                    at: local,
                    text: String::new(),
                    style: tools.text.clone(),
                });
            }
            Tool::TextBox => {
                let r = Rect::from_xywh(local.x, local.y, 200.0, 60.0);
                *dialog = Some(Dialog::TextBox {
                    page,
                    rect: r,
                    text: String::new(),
                    style: tools.text.clone(),
                });
            }
            _ => {}
        }
    }
    let _ = ui;
}

/// Largest rect with the given aspect (w/h) centred inside `r`.
fn fit_aspect(r: Rect, aspect: f32) -> Rect {
    let (w, h) = (r.width(), r.height());
    let (fw, fh) = if w / h > aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    let c = r.center();
    Rect::from_xywh(c.x - fw * 0.5, c.y - fh * 0.5, fw, fh)
}

fn fit_image(bytes: &[u8], r: Rect) -> Rect {
    match image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|i| i.into_dimensions().ok())
    {
        Some((w, h)) if w > 0 && h > 0 => fit_aspect(r, w as f32 / h as f32),
        _ => r,
    }
}

fn draw_overlays(
    tab: &mut DocTab,
    painter: &egui::Painter,
    origin: Pos2,
    slots: &[pdf_core::layout::PageSlot],
    tool: Tool,
    has_form: &bool,
) {
    let visible: Vec<usize> = slots.iter().map(|s| s.page).collect();

    // Search hits.
    for (i, hit) in tab.search.hits.iter().enumerate() {
        if !visible.contains(&hit.page) {
            continue;
        }
        let color = if tab.search.current == Some(i) {
            HIT_CURRENT
        } else {
            HIT
        };
        for r in &hit.rects {
            if let Some(sr) = to_screen(tab, origin, hit.page, *r) {
                painter.rect_filled(sr.expand(1.0), 2.0, color);
            }
        }
    }

    // Text selection.
    if let Some(sel) = tab.selection
        && let Some(d) = tab.detail(sel.page)
    {
        for r in text::line_rects(&d.text.glyphs, sel.range) {
            if let Some(sr) = to_screen(tab, origin, sel.page, r) {
                painter.rect_filled(sr, 1.0, SELECTION);
            }
        }
    }

    // Form fields.
    if *has_form && tool == Tool::Select {
        for &page in &visible {
            let Some(d) = tab.detail(page) else { continue };
            for f in &d.fields {
                if let Some(sr) = to_screen(tab, origin, page, f.rect) {
                    painter.rect_filled(sr, 2.0, Color32::from_rgba_unmultiplied(80, 140, 255, 28));
                    painter.rect_stroke(
                        sr,
                        2.0,
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(80, 140, 255, 120)),
                        StrokeKind::Inside,
                    );
                }
            }
        }
    }

    // Pending redactions.
    for (page, r) in &tab.redactions {
        if let Some(sr) = to_screen(tab, origin, *page, *r) {
            painter.rect_filled(sr, 0.0, Color32::from_rgba_unmultiplied(220, 38, 38, 50));
            painter.rect_stroke(
                sr,
                0.0,
                Stroke::new(1.5, Color32::from_rgb(220, 38, 38)),
                StrokeKind::Inside,
            );
        }
    }

    // Selected annotation / object.
    match tab.selected {
        Some(Selected::Annotation { page, index }) => {
            if let Some(a) = tab
                .detail(page)
                .and_then(|d| d.annotations.iter().find(|a| a.index == index))
                && let Some(sr) = to_screen(tab, origin, page, a.rect)
            {
                painter.rect_stroke(
                    sr.expand(2.0),
                    2.0,
                    Stroke::new(1.5, ACCENT),
                    StrokeKind::Outside,
                );
            }
        }
        Some(Selected::Object { page, index }) => {
            if let Some(o) = tab
                .detail(page)
                .and_then(|d| d.objects.iter().find(|o| o.index == index))
            {
                let mut r = o.rect;
                if let Some(Gesture::MoveObject {
                    delta, index: gi, ..
                }) = &tab.gesture
                    && *gi == index
                {
                    r = r.translate(delta.x, delta.y);
                }
                if let Some(sr) = to_screen(tab, origin, page, r) {
                    painter.rect_stroke(
                        sr.expand(1.0),
                        0.0,
                        Stroke::new(1.5, ACCENT),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        None => {}
    }

    // Hover outlines for edit tool.
    if tool == Tool::EditContent {
        for &page in &visible {
            let Some(d) = tab.detail(page) else { continue };
            for o in d.objects.iter().filter(|o| o.kind != ObjectKind::Other) {
                if let Some(sr) = to_screen(tab, origin, page, o.rect) {
                    painter.rect_stroke(
                        sr,
                        0.0,
                        Stroke::new(0.5, Color32::from_rgba_unmultiplied(37, 99, 235, 90)),
                        StrokeKind::Outside,
                    );
                }
            }
        }
    }

    // Notes are drawn by PDFium; give them a visible hit target outline when selected tool.
    if tool == Tool::Select {
        for &page in &visible {
            let Some(d) = tab.detail(page) else { continue };
            for a in d.annotations.iter().filter(|a| a.kind == AnnotKind::Note) {
                if let Some(sr) = to_screen(tab, origin, page, a.rect) {
                    painter.rect_stroke(
                        sr,
                        2.0,
                        Stroke::new(0.5, Color32::from_black_alpha(60)),
                        StrokeKind::Outside,
                    );
                }
            }
        }
    }

    // Gesture preview.
    match &tab.gesture {
        Some(Gesture::Ink { page, points }) => {
            let pts: Vec<Pos2> = points
                .iter()
                .filter_map(|p| {
                    to_screen(tab, origin, *page, Rect::from_min_max(*p, *p)).map(|r| r.min)
                })
                .collect();
            if pts.len() > 1 {
                painter.add(Shape::line(pts, Stroke::new(2.0, ACCENT)));
            }
        }
        Some(Gesture::Rect { page, from, to }) => {
            if let Some(sr) = to_screen(tab, origin, *page, Rect::from_points(*from, *to)) {
                match tool {
                    Tool::Ellipse => {
                        let c = sr.center();
                        let n = 48;
                        let pts: Vec<Pos2> = (0..=n)
                            .map(|i| {
                                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                                pos2(
                                    c.x + sr.width() * 0.5 * a.cos(),
                                    c.y + sr.height() * 0.5 * a.sin(),
                                )
                            })
                            .collect();
                        painter.add(Shape::line(pts, Stroke::new(1.5, ACCENT)));
                    }
                    Tool::Line | Tool::Arrow => {
                        let a = to_screen(tab, origin, *page, Rect::from_min_max(*from, *from))
                            .map(|r| r.min);
                        let b = to_screen(tab, origin, *page, Rect::from_min_max(*to, *to))
                            .map(|r| r.min);
                        if let (Some(a), Some(b)) = (a, b) {
                            if tool == Tool::Arrow {
                                painter.arrow(a, b - a, Stroke::new(1.5, ACCENT));
                            } else {
                                painter.line_segment([a, b], Stroke::new(1.5, ACCENT));
                            }
                        }
                    }
                    Tool::Whiteout => {
                        painter.rect_filled(sr, 0.0, Color32::WHITE);
                        painter.rect_stroke(sr, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Outside);
                    }
                    Tool::Redact => {
                        painter.rect_filled(sr, 0.0, Color32::from_black_alpha(160));
                    }
                    _ => {
                        painter.rect_stroke(sr, 0.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
                    }
                }
            }
        }
        _ => {}
    }

    let _ = pt;
}
