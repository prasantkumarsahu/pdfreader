//! Builds new documents from a [`CreateSpec`].

use std::io::Cursor;

use image::ImageDecoder;
use pdf_core::create::{PT_PER_PX, fit_rect, paginate_text};
use pdf_core::{CreateSource, CreateSpec, ImageFit, PaperStyle, PdfError, Rect, Size};
use pdfium_render::prelude::*;

use crate::convert::map_err;

type Doc = PdfDocument<'static>;

/// Monospace advance of Hack, as a fraction of the font size.
const MONO_ADVANCE: f32 = 0.602;
const LINE_HEIGHT: f32 = 1.2;
const RULE_COLOR: PdfColor = PdfColor::new(176, 190, 210, 255);
const FOOTER_COLOR: PdfColor = PdfColor::new(120, 120, 120, 255);

fn pts(v: f32) -> PdfPoints {
    PdfPoints::new(v)
}

fn other(msg: impl Into<String>) -> PdfError {
    PdfError::Other(msg.into())
}

/// A freshly created, unrotated page: converts view space (top-left origin)
/// to PDF space (bottom-left origin).
struct NewPage {
    page: PdfPage<'static>,
    height: f32,
}

impl NewPage {
    fn add(doc: &mut Doc, size: Size) -> Result<Self, PdfError> {
        let mut page = doc
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::Custom(pts(size.w), pts(size.h)))
            .map_err(map_err)?;
        page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
        Ok(Self {
            page,
            height: size.h,
        })
    }

    fn y(&self, view_y: f32) -> PdfPoints {
        pts(self.height - view_y)
    }

    fn finish(mut self) -> Result<(), PdfError> {
        self.page.regenerate_content().map_err(map_err)
    }
}

/// Builds the whole document. `load` opens PDF sources (with password).
pub fn build(
    pdfium: &'static Pdfium,
    spec: &CreateSpec,
    load: impl Fn(&std::path::Path, Option<&str>) -> Result<Doc, PdfError>,
) -> Result<Doc, PdfError> {
    if spec.sources.is_empty() {
        return Err(other("nothing to create: add at least one page source"));
    }
    let mut doc = pdfium.create_new_pdf().map_err(map_err)?;
    let mut mono: Option<PdfFontToken> = None;
    for source in &spec.sources {
        match source {
            CreateSource::Blank { count, style } => {
                for _ in 0..(*count).clamp(1, 10_000) {
                    blank_page(&mut doc, spec, *style)?;
                }
            }
            CreateSource::Image { name, bytes } => {
                image_page(&mut doc, spec, bytes).map_err(|e| other(format!("{name}: {e}")))?;
            }
            CreateSource::Text { name, text } => {
                let font = match mono {
                    Some(f) => f,
                    None => {
                        let f = doc
                            .fonts_mut()
                            .load_true_type_from_bytes(epaint_default_fonts::HACK_REGULAR, true)
                            .map_err(map_err)?;
                        mono = Some(f);
                        f
                    }
                };
                text_pages(&mut doc, spec, name, text, font)?;
            }
            CreateSource::Pdf { path, password } => {
                let src = load(path, password.as_deref())?;
                doc.pages_mut().append(&src).map_err(map_err)?;
            }
        }
    }
    if doc.pages().is_empty() {
        return Err(other("the new document has no pages"));
    }
    Ok(doc)
}

fn blank_page(doc: &mut Doc, spec: &CreateSpec, style: PaperStyle) -> Result<(), PdfError> {
    let size = spec.setup.page_size();
    let mut np = NewPage::add(doc, size)?;
    let Some(step) = style.spacing() else {
        return np.finish();
    };
    let area = spec.setup.content_rect();
    let width = pts(0.5);
    let steps = |from: f32, to: f32| {
        let n = ((to - from) / step).floor() as usize;
        (0..=n).map(move |i| from + i as f32 * step)
    };
    match style {
        PaperStyle::Plain => {}
        PaperStyle::Lined { .. } => {
            // Leave a header band one line high, as on ruled paper.
            for y in steps(area.min.y + step, area.max.y) {
                let obj = PdfPagePathObject::new_line(
                    doc,
                    pts(area.min.x),
                    np.y(y),
                    pts(area.max.x),
                    np.y(y),
                    RULE_COLOR,
                    width,
                )
                .map_err(map_err)?;
                np.page
                    .objects_mut()
                    .add_path_object(obj)
                    .map_err(map_err)?;
            }
        }
        PaperStyle::Grid { .. } => {
            let bottom = area.min.y + ((area.height() / step).floor() * step);
            let right = area.min.x + ((area.width() / step).floor() * step);
            for y in steps(area.min.y, area.max.y) {
                let obj = PdfPagePathObject::new_line(
                    doc,
                    pts(area.min.x),
                    np.y(y),
                    pts(right),
                    np.y(y),
                    RULE_COLOR,
                    width,
                )
                .map_err(map_err)?;
                np.page
                    .objects_mut()
                    .add_path_object(obj)
                    .map_err(map_err)?;
            }
            for x in steps(area.min.x, area.max.x) {
                let obj = PdfPagePathObject::new_line(
                    doc,
                    pts(x),
                    np.y(area.min.y),
                    pts(x),
                    np.y(bottom),
                    RULE_COLOR,
                    width,
                )
                .map_err(map_err)?;
                np.page
                    .objects_mut()
                    .add_path_object(obj)
                    .map_err(map_err)?;
            }
        }
        PaperStyle::Dots { .. } => {
            for y in steps(area.min.y, area.max.y) {
                for x in steps(area.min.x, area.max.x) {
                    let obj = PdfPagePathObject::new_circle_at(
                        doc,
                        pts(x),
                        np.y(y),
                        pts(0.8),
                        None,
                        None,
                        Some(RULE_COLOR),
                    )
                    .map_err(map_err)?;
                    np.page
                        .objects_mut()
                        .add_path_object(obj)
                        .map_err(map_err)?;
                }
            }
        }
    }
    np.finish()
}

fn image_page(doc: &mut Doc, spec: &CreateSpec, bytes: &[u8]) -> Result<(), PdfError> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| other(e.to_string()))?;
    let format = reader.format();
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| other(format!("unsupported image: {e}")))?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let (w, h) = decoder.dimensions();
    let upright = orientation == image::metadata::Orientation::NoTransforms;

    // JPEGs that need no rotation are embedded as-is (no re-encoding, small files).
    let mut obj = if format == Some(image::ImageFormat::Jpeg) && upright {
        PdfPageImageObject::new_from_jpeg_reader(doc, Cursor::new(bytes.to_vec()))
            .map_err(map_err)?
    } else {
        let mut img = image::DynamicImage::from_decoder(decoder)
            .map_err(|e| other(format!("could not decode image: {e}")))?;
        img.apply_orientation(orientation);
        PdfPageImageObject::new(doc, &img).map_err(map_err)?
    };
    let (w, h) = if upright || !swaps_axes(orientation) {
        (w, h)
    } else {
        (h, w)
    };
    let img_size = Size::new(w as f32, h as f32);

    let (page_size, rect) = match spec.image_fit {
        ImageFit::PageMatchesImage => {
            let s = img_size.scaled(PT_PER_PX);
            (s, Rect::from_xywh(0.0, 0.0, s.w, s.h))
        }
        ImageFit::FitToPage => {
            let area = spec.setup.content_rect();
            (
                spec.setup.page_size(),
                fit_rect(img_size, area, ImageFit::FitToPage),
            )
        }
        ImageFit::FillPage => {
            let s = spec.setup.page_size();
            let area = Rect::from_xywh(0.0, 0.0, s.w, s.h);
            (s, fit_rect(img_size, area, ImageFit::FillPage))
        }
    };
    let mut np = NewPage::add(doc, page_size)?;
    obj.scale(rect.width(), rect.height()).map_err(map_err)?;
    obj.translate(pts(rect.min.x), np.y(rect.max.y))
        .map_err(map_err)?;
    np.page
        .objects_mut()
        .add_image_object(obj)
        .map_err(map_err)?;
    np.finish()
}

fn swaps_axes(o: image::metadata::Orientation) -> bool {
    use image::metadata::Orientation::*;
    matches!(o, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)
}

fn text_pages(
    doc: &mut Doc,
    spec: &CreateSpec,
    name: &str,
    text: &str,
    font: PdfFontToken,
) -> Result<(), PdfError> {
    let size = spec.text_size.clamp(4.0, 72.0);
    let area = spec.setup.content_rect();
    let line_h = size * LINE_HEIGHT;
    let cols = (area.width() / (size * MONO_ADVANCE)).floor().max(10.0) as usize;
    let rows = (area.height() / line_h).floor().max(1.0) as usize;
    let pages = paginate_text(text, cols, rows);
    let total = pages.len();
    let footer_size = 8.0;
    for (n, lines) in pages.iter().enumerate() {
        let mut np = NewPage::add(doc, spec.setup.page_size())?;
        for (i, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let baseline = area.min.y + size * 0.85 + i as f32 * line_h;
            let mut obj = PdfPageTextObject::new(doc, line, font, pts(size)).map_err(map_err)?;
            obj.set_fill_color(PdfColor::new(0, 0, 0, 255))
                .map_err(map_err)?;
            obj.translate(pts(area.min.x), np.y(baseline))
                .map_err(map_err)?;
            np.page
                .objects_mut()
                .add_text_object(obj)
                .map_err(map_err)?;
        }
        // Footer: "name · n/N", centred in the bottom margin.
        let label = format!("{name} · {}/{total}", n + 1);
        let width = label.chars().count() as f32 * footer_size * MONO_ADVANCE;
        let page = spec.setup.page_size();
        let y = (area.max.y + (page.h - area.max.y) * 0.5 + footer_size * 0.35).min(page.h - 2.0);
        let mut obj =
            PdfPageTextObject::new(doc, &label, font, pts(footer_size)).map_err(map_err)?;
        obj.set_fill_color(FOOTER_COLOR).map_err(map_err)?;
        obj.translate(pts((page.w - width) * 0.5), np.y(y))
            .map_err(map_err)?;
        np.page
            .objects_mut()
            .add_text_object(obj)
            .map_err(map_err)?;
        np.finish()?;
    }
    Ok(())
}
