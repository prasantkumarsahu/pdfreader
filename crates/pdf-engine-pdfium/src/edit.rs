//! Applies [`EditOp`]s to a PDFium document.

use pdf_core::edit::{MarkupKind, ShapeKind, StampPosition};
use pdf_core::*;
use pdfium_render::prelude::*;

use crate::convert::{self, map_err};
use crate::lopdf_ops;
use crate::xform::PageXform;

type Doc = PdfDocument<'static>;

/// Result of applying an op: most ops mutate in place; some rebuild the
/// document from bytes and hand back a replacement.
pub enum Outcome {
    InPlace,
    Replace(Box<Doc>),
}

pub struct Ctx<'p> {
    pub pdfium: &'static Pdfium,
    pub password: Option<&'p str>,
}

fn pts(v: f32) -> PdfPoints {
    PdfPoints::new(v)
}

fn other(msg: impl Into<String>) -> PdfError {
    PdfError::Other(msg.into())
}

/// A page whose content stream is regenerated once when the guard drops, so
/// every kind of modification (including object transforms) is committed.
struct PageGuard(PdfPage<'static>);

impl std::ops::Deref for PageGuard {
    type Target = PdfPage<'static>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for PageGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for PageGuard {
    fn drop(&mut self) {
        if let Err(e) = self.0.regenerate_content() {
            tracing::error!(%e, "failed to regenerate page content");
        }
    }
}

fn page_of(doc: &Doc, index: usize) -> Result<PageGuard, PdfError> {
    let mut page = doc.pages().get(index as PdfPageIndex).map_err(map_err)?;
    page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
    Ok(PageGuard(page))
}

pub fn apply(ctx: &Ctx<'_>, doc: &mut Doc, op: &EditOp) -> Result<Outcome, PdfError> {
    use EditOp::*;
    match op {
        AddMarkup {
            page,
            kind,
            rects,
            color,
            note,
        } => add_markup(doc, *page, *kind, rects, *color, note),
        AddNote {
            page,
            at,
            text,
            color,
        } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let r = xf.rect_to_pdf(&Rect::from_xywh(at.x, at.y, 22.0, 22.0));
            let mut a = p
                .annotations_mut()
                .create_text_annotation(text)
                .map_err(map_err)?;
            a.set_bounds(r).map_err(map_err)?;
            a.set_stroke_color(convert::color(*color))
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        AddFreeText {
            page,
            rect,
            text,
            style,
        } => {
            let font = convert::font_token(doc, style.font);
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let mut a = p
                .annotations_mut()
                .create_stamp_annotation()
                .map_err(map_err)?;
            a.set_contents(text).map_err(map_err)?;
            for obj in text_lines(doc, &xf, rect.min, text, font, style)? {
                a.objects_mut().add_text_object(obj).map_err(map_err)?;
            }
            a.set_bounds(xf.rect_to_pdf(rect)).map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        AddInk {
            page,
            strokes,
            color,
            width,
        } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let mut a = p
                .annotations_mut()
                .create_ink_annotation()
                .map_err(map_err)?;
            let mut bounds: Option<Rect> = None;
            for stroke in strokes.iter().filter(|s| !s.is_empty()) {
                a.objects_mut()
                    .add_path_object(polyline(doc, &xf, stroke, *color, *width)?)
                    .map_err(map_err)?;
                for pt in stroke {
                    let r = Rect::from_min_max(*pt, *pt);
                    bounds = Some(bounds.map_or(r, |b| b.union(&r)));
                }
            }
            let b = bounds
                .ok_or_else(|| other("nothing to draw"))?
                .expand(*width + 1.0);
            a.set_bounds(xf.rect_to_pdf(&b)).map_err(map_err)?;
            a.set_stroke_color(convert::color(*color))
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        AddShape {
            page,
            shape,
            from,
            to,
            stroke,
            width,
            fill,
        } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let rect = Rect::from_points(*from, *to);
            let pdf_rect = xf.rect_to_pdf(&rect);
            let sc = Some(convert::color(*stroke));
            let sw = Some(pts(*width));
            let fc = fill.map(convert::color);
            let mut a = p
                .annotations_mut()
                .create_ink_annotation()
                .map_err(map_err)?;
            match shape {
                ShapeKind::Rectangle => {
                    let path =
                        PdfPagePathObject::new_rect(doc, pdf_rect, sc, sw, fc).map_err(map_err)?;
                    a.objects_mut().add_path_object(path).map_err(map_err)?;
                }
                ShapeKind::Ellipse => {
                    let path = PdfPagePathObject::new_ellipse(doc, pdf_rect, sc, sw, fc)
                        .map_err(map_err)?;
                    a.objects_mut().add_path_object(path).map_err(map_err)?;
                }
                ShapeKind::Line => {
                    a.objects_mut()
                        .add_path_object(polyline(doc, &xf, &[*from, *to], *stroke, *width)?)
                        .map_err(map_err)?;
                }
                ShapeKind::Arrow => {
                    a.objects_mut()
                        .add_path_object(polyline(doc, &xf, &[*from, *to], *stroke, *width)?)
                        .map_err(map_err)?;
                    let (l, r) = arrow_head(*from, *to, (*width * 4.0).max(10.0));
                    a.objects_mut()
                        .add_path_object(polyline(doc, &xf, &[l, *to, r], *stroke, *width)?)
                        .map_err(map_err)?;
                }
            }
            a.set_bounds(xf.rect_to_pdf(&rect.expand(*width * 4.0 + 10.0)))
                .map_err(map_err)?;
            a.set_stroke_color(convert::color(*stroke))
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        UpdateAnnotation {
            page,
            index,
            contents,
            color,
            rect,
        } => {
            let p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            if let Some(c) = color {
                // Not `set_stroke_color()`: it crashes PDFium on annotations
                // that already have an appearance stream (see lopdf_ops).
                let rect = rect.map(|r| {
                    let r = xf.rect_to_pdf(&r);
                    [
                        r.left().value,
                        r.bottom().value,
                        r.right().value,
                        r.top().value,
                    ]
                });
                drop(p);
                let bytes = doc.save_to_bytes().map_err(map_err)?;
                let updated = lopdf_ops::update_annotation(
                    &bytes,
                    *page,
                    *index,
                    *c,
                    contents.as_deref(),
                    rect,
                )?;
                return Ok(Outcome::Replace(Box::new(
                    ctx.pdfium
                        .load_pdf_from_byte_vec(updated, ctx.password)
                        .map_err(map_err)?,
                )));
            }
            let mut a = p.annotations().get(*index).map_err(map_err)?;
            if let Some(c) = contents {
                a.set_contents(c).map_err(map_err)?;
            }
            if let Some(r) = rect {
                a.set_bounds(xf.rect_to_pdf(r)).map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        DeleteAnnotation { page, index } => {
            let mut p = page_of(doc, *page)?;
            let annots = p.annotations_mut();
            let a = annots.get(*index).map_err(map_err)?;
            annots.delete_annotation(a).map_err(map_err)?;
            Ok(Outcome::InPlace)
        }

        AddText {
            page,
            at,
            text,
            style,
        } => {
            let font = convert::font_token(doc, style.font);
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            for obj in text_lines(doc, &xf, *at, text, font, style)? {
                p.objects_mut().add_text_object(obj).map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        EditTextObject {
            page,
            index,
            text,
            style,
        } => {
            let p = page_of(doc, *page)?;
            let obj = p.objects().get(*index).map_err(map_err)?;
            let PdfPageObject::Text(mut t) = obj else {
                return Err(other("the selected object is not text"));
            };
            t.set_text(text).map_err(map_err)?;
            if let Some(s) = style {
                let scale = t.scaled_font_size().value / t.unscaled_font_size().value.max(0.01);
                t.set_unscaled_font_size(pts(s.size / scale.max(0.01)))
                    .map_err(map_err)?;
                t.set_fill_color(convert::color(s.color)).map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        AddImage { page, rect, image } => {
            let img = image::load_from_memory(image)
                .map_err(|e| other(format!("unsupported image: {e}")))?;
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let mut obj = PdfPageImageObject::new(doc, &img).map_err(map_err)?;
            let anchor = xf.point_to_pdf(Point::new(rect.min.x, rect.max.y));
            obj.scale(rect.width(), rect.height()).map_err(map_err)?;
            obj.rotate_counter_clockwise_degrees(xf.display_rotation_deg())
                .map_err(map_err)?;
            obj.translate(anchor.0, anchor.1).map_err(map_err)?;
            p.objects_mut().add_image_object(obj).map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        MoveObject {
            page,
            index,
            dx,
            dy,
        } => {
            let p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let (x0, y0) = xf.to_pdf(Point::new(0.0, 0.0));
            let (x1, y1) = xf.to_pdf(Point::new(*dx, *dy));
            let mut obj = p.objects().get(*index).map_err(map_err)?;
            obj.translate(pts(x1 - x0), pts(y1 - y0)).map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        DeleteObject { page, index } => {
            let mut p = page_of(doc, *page)?;
            p.objects_mut()
                .remove_object_at_index(*index)
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        Whiteout { page, rect } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            p.objects_mut()
                .create_path_object_rect(xf.rect_to_pdf(rect), None, None, Some(PdfColor::WHITE))
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        AddSignature {
            page,
            rect,
            strokes,
            color,
            width,
        } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            for stroke in strokes.iter().filter(|s| s.len() > 1) {
                let pts_view: Vec<Point> = stroke
                    .iter()
                    .map(|q| {
                        Point::new(
                            rect.min.x + q.x * rect.width(),
                            rect.min.y + q.y * rect.height(),
                        )
                    })
                    .collect();
                p.objects_mut()
                    .add_path_object(polyline(doc, &xf, &pts_view, *color, *width)?)
                    .map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }

        RotatePages { pages, rotation } => {
            for &i in pages {
                let mut p = doc.pages().get(i as PdfPageIndex).map_err(map_err)?;
                let cur = p.rotation().map(convert::from_rotation).unwrap_or_default();
                let next = Rotation::from_degrees((cur.degrees() + rotation.degrees()) as i32);
                p.set_rotation(convert::rotation(next));
            }
            Ok(Outcome::InPlace)
        }
        DeletePages { pages } => {
            let mut sorted = pages.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if sorted.len() >= doc.pages().len() as usize {
                return Err(other("a document must keep at least one page"));
            }
            for &i in sorted.iter().rev() {
                doc.pages()
                    .get(i as PdfPageIndex)
                    .map_err(map_err)?
                    .delete()
                    .map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        InsertBlankPage { at, size } => {
            let at = (*at).min(doc.pages().len() as usize);
            doc.pages_mut()
                .create_page_at_index(
                    PdfPagePaperSize::Custom(pts(size.w), pts(size.h)),
                    at as PdfPageIndex,
                )
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        InsertFromFile { at, path, password } => {
            let bytes = std::fs::read(path).map_err(|e| PdfError::Io(e.to_string()))?;
            let src = ctx
                .pdfium
                .load_pdf_from_byte_vec(bytes, password.as_deref())
                .map_err(map_err)?;
            let n = src.pages().len();
            if n == 0 {
                return Err(other("the selected file has no pages"));
            }
            let at = (*at).min(doc.pages().len() as usize);
            doc.pages_mut()
                .copy_page_range_from_document(&src, 0..=n - 1, at as PdfPageIndex)
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        DuplicatePage { page } => {
            let bytes = doc.save_to_bytes().map_err(map_err)?;
            let tmp = ctx
                .pdfium
                .load_pdf_from_byte_vec(bytes, ctx.password)
                .map_err(map_err)?;
            let i = *page as PdfPageIndex;
            doc.pages_mut()
                .copy_page_range_from_document(&tmp, i..=i, i + 1)
                .map_err(map_err)?;
            Ok(Outcome::InPlace)
        }
        MovePage { from, to } => {
            let bytes = doc.save_to_bytes().map_err(map_err)?;
            let moved = lopdf_ops::move_page(&bytes, *from, *to)?;
            Ok(Outcome::Replace(Box::new(
                ctx.pdfium
                    .load_pdf_from_byte_vec(moved, ctx.password)
                    .map_err(map_err)?,
            )))
        }

        SetFieldText {
            page,
            annot_index,
            value,
        } => {
            let p = page_of(doc, *page)?;
            let mut a = p.annotations().get(*annot_index).map_err(map_err)?;
            match a.as_form_field_mut() {
                Some(PdfFormField::Text(f)) => f.set_value(value).map_err(map_err)?,
                _ => return Err(other("not a text field")),
            }
            Ok(Outcome::InPlace)
        }
        SetFieldChecked {
            page,
            annot_index,
            checked,
        } => {
            let p = page_of(doc, *page)?;
            let mut a = p.annotations().get(*annot_index).map_err(map_err)?;
            match a.as_form_field_mut() {
                Some(PdfFormField::Checkbox(f)) => f.set_checked(*checked).map_err(map_err)?,
                Some(PdfFormField::RadioButton(f)) if *checked => {
                    f.set_checked().map_err(map_err)?
                }
                Some(PdfFormField::RadioButton(_)) => {}
                _ => return Err(other("not a checkbox or radio button")),
            }
            Ok(Outcome::InPlace)
        }
        FlattenAll => {
            for i in 0..doc.pages().len() {
                let mut p = doc.pages().get(i).map_err(map_err)?;
                p.flatten().map_err(map_err)?;
            }
            // Flattening invalidates PDFium's page caches; reload for a clean state.
            let bytes = doc.save_to_bytes().map_err(map_err)?;
            Ok(Outcome::Replace(Box::new(
                ctx.pdfium
                    .load_pdf_from_byte_vec(bytes, ctx.password)
                    .map_err(map_err)?,
            )))
        }

        Watermark {
            text,
            size,
            color,
            angle_deg,
        } => {
            let font = doc.fonts_mut().helvetica_bold();
            for i in 0..doc.pages().len() as usize {
                let mut p = page_of(doc, i)?;
                let xf = PageXform::for_page(&p);
                let view_center = Point::new(p.width().value * 0.5, p.height().value * 0.5);
                let (cx, cy) = xf.point_to_pdf(view_center);
                let mut obj =
                    PdfPageTextObject::new(doc, text, font, pts(*size)).map_err(map_err)?;
                obj.set_fill_color(convert::color(*color))
                    .map_err(map_err)?;
                let w = approx_text_width(text, *size);
                obj.translate(pts(-w * 0.5), pts(-*size * 0.35))
                    .map_err(map_err)?;
                obj.rotate_counter_clockwise_degrees(*angle_deg + xf.display_rotation_deg())
                    .map_err(map_err)?;
                obj.translate(cx, cy).map_err(map_err)?;
                p.objects_mut().add_text_object(obj).map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        PageNumbers {
            format,
            position,
            size,
            color,
        } => {
            let font = doc.fonts_mut().helvetica();
            let total = doc.pages().len() as usize;
            let style = TextStyle {
                font: StdFont::Helvetica,
                size: *size,
                color: *color,
            };
            for i in 0..total {
                let label = format
                    .replace("{n}", &(i + 1).to_string())
                    .replace("{total}", &total.to_string());
                let mut p = page_of(doc, i)?;
                let xf = PageXform::for_page(&p);
                let (w, h) = (p.width().value, p.height().value);
                let tw = approx_text_width(&label, *size);
                let margin = 24.0;
                use StampPosition::*;
                let x = match position {
                    TopLeft | BottomLeft => margin,
                    TopCenter | BottomCenter => (w - tw) * 0.5,
                    TopRight | BottomRight => w - margin - tw,
                };
                let y = match position {
                    TopLeft | TopCenter | TopRight => margin,
                    _ => h - margin - *size,
                };
                for obj in text_lines(doc, &xf, Point::new(x, y), &label, font, &style)? {
                    p.objects_mut().add_text_object(obj).map_err(map_err)?;
                }
            }
            Ok(Outcome::InPlace)
        }
        Redact { page, rects } => {
            let mut p = page_of(doc, *page)?;
            let xf = PageXform::for_page(&p);
            let areas: Vec<PdfRect> = rects.iter().map(|r| xf.rect_to_pdf(r)).collect();
            let overlaps = |b: &PdfRect| areas.iter().any(|a| a.does_overlap(b));
            // Remove every content object touching a redaction area, so no text
            // or image data survives underneath the black box.
            let doomed: Vec<usize> = p
                .objects()
                .iter()
                .enumerate()
                .filter(|(_, o)| o.bounds().map(|q| overlaps(&q.to_rect())).unwrap_or(false))
                .map(|(i, _)| i)
                .collect();
            for &i in doomed.iter().rev() {
                p.objects_mut().remove_object_at_index(i).map_err(map_err)?;
            }
            let doomed_annots: Vec<usize> = p
                .annotations()
                .iter()
                .enumerate()
                .filter(|(_, a)| a.bounds().map(|b| overlaps(&b)).unwrap_or(false))
                .map(|(i, _)| i)
                .collect();
            for &i in doomed_annots.iter().rev() {
                let annots = p.annotations_mut();
                let a = annots.get(i).map_err(map_err)?;
                annots.delete_annotation(a).map_err(map_err)?;
            }
            for a in areas {
                p.objects_mut()
                    .create_path_object_rect(a, None, None, Some(PdfColor::BLACK))
                    .map_err(map_err)?;
            }
            Ok(Outcome::InPlace)
        }
        SetMetadata { entries } => {
            let bytes = doc.save_to_bytes().map_err(map_err)?;
            let updated = lopdf_ops::set_metadata(&bytes, entries)?;
            Ok(Outcome::Replace(Box::new(
                ctx.pdfium
                    .load_pdf_from_byte_vec(updated, ctx.password)
                    .map_err(map_err)?,
            )))
        }
        SetOutline { outline } => {
            let bytes = doc.save_to_bytes().map_err(map_err)?;
            let updated = lopdf_ops::set_outline(&bytes, outline)?;
            Ok(Outcome::Replace(Box::new(
                ctx.pdfium
                    .load_pdf_from_byte_vec(updated, ctx.password)
                    .map_err(map_err)?,
            )))
        }
    }
}

fn add_markup(
    doc: &mut Doc,
    page: usize,
    kind: MarkupKind,
    rects: &[Rect],
    color: Color,
    note: &str,
) -> Result<Outcome, PdfError> {
    if rects.is_empty() {
        return Err(other("nothing selected"));
    }
    let mut p = page_of(doc, page)?;
    let xf = PageXform::for_page(&p);
    let quads: Vec<PdfQuadPoints> = rects
        .iter()
        .map(|r| PdfQuadPoints::from_rect(&xf.rect_to_pdf(r)))
        .collect();
    let bounds = rects.iter().skip(1).fold(rects[0], |acc, r| acc.union(r));
    let annots = p.annotations_mut();
    macro_rules! fill {
        ($a:expr) => {{
            let mut a = $a.map_err(map_err)?;
            for q in &quads {
                a.attachment_points_mut()
                    .create_attachment_point_at_end(*q)
                    .map_err(map_err)?;
            }
            a.set_bounds(xf.rect_to_pdf(&bounds)).map_err(map_err)?;
            a.set_stroke_color(convert::color(color.with_alpha(255)))
                .map_err(map_err)?;
            if !note.is_empty() {
                a.set_contents(note).map_err(map_err)?;
            }
        }};
    }
    match kind {
        MarkupKind::Highlight => fill!(annots.create_highlight_annotation()),
        MarkupKind::Underline => fill!(annots.create_underline_annotation()),
        MarkupKind::StrikeOut => fill!(annots.create_strikeout_annotation()),
        MarkupKind::Squiggly => fill!(annots.create_squiggly_annotation()),
    }
    Ok(Outcome::InPlace)
}

/// Builds upright text objects, one per line, with the first line's top-left
/// at `top_left` (view space).
fn text_lines(
    doc: &Doc,
    xf: &PageXform,
    top_left: Point,
    text: &str,
    font: PdfFontToken,
    style: &TextStyle,
) -> Result<Vec<PdfPageTextObject<'static>>, PdfError> {
    let mut out = Vec::new();
    let line_h = style.size * 1.2;
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let baseline = Point::new(
            top_left.x,
            top_left.y + style.size * 0.85 + i as f32 * line_h,
        );
        let (x, y) = xf.point_to_pdf(baseline);
        let mut obj = PdfPageTextObject::new(doc, line, font, pts(style.size)).map_err(map_err)?;
        obj.set_fill_color(convert::color(style.color))
            .map_err(map_err)?;
        obj.rotate_counter_clockwise_degrees(xf.display_rotation_deg())
            .map_err(map_err)?;
        obj.translate(x, y).map_err(map_err)?;
        out.push(obj);
    }
    Ok(out)
}

fn polyline(
    doc: &Doc,
    xf: &PageXform,
    points: &[Point],
    color: Color,
    width: f32,
) -> Result<PdfPagePathObject<'static>, PdfError> {
    let first = points.first().ok_or_else(|| other("empty stroke"))?;
    let (x, y) = xf.point_to_pdf(*first);
    let mut path = PdfPagePathObject::new(
        doc,
        x,
        y,
        Some(convert::color(color)),
        Some(pts(width)),
        None,
    )
    .map_err(map_err)?;
    if points.len() == 1 {
        // A single click still leaves a visible dot.
        path.line_to(x + pts(0.1), y).map_err(map_err)?;
    }
    for p in &points[1..] {
        let (x, y) = xf.point_to_pdf(*p);
        path.line_to(x, y).map_err(map_err)?;
    }
    path.set_line_cap(PdfPageObjectLineCap::Round)
        .map_err(map_err)?;
    path.set_line_join(PdfPageObjectLineJoin::Round)
        .map_err(map_err)?;
    Ok(path)
}

fn arrow_head(from: Point, to: Point, len: f32) -> (Point, Point) {
    let ang = (to.y - from.y).atan2(to.x - from.x);
    let spread = 0.45;
    let l = Point::new(
        to.x - len * (ang - spread).cos(),
        to.y - len * (ang - spread).sin(),
    );
    let r = Point::new(
        to.x - len * (ang + spread).cos(),
        to.y - len * (ang + spread).sin(),
    );
    (l, r)
}

/// Rough width estimate for standard fonts (average glyph ≈ 0.52 em).
fn approx_text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 0.52
}
