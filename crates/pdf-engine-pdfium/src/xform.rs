//! Conversion between PDF user space and page view space.
//!
//! PDFium's device-coordinate functions honour the page's `/Rotate` entry but
//! return integer pixels. We sample them at a large scale to derive an exact
//! affine transform once per page, then convert in floating point.

use pdf_core::{Point, Rect};
use pdfium_render::prelude::*;

const SAMPLE_SCALE: f32 = 16.0;
const SAMPLE_SPAN: f32 = 1000.0;

#[derive(Debug, Clone, Copy)]
#[allow(clippy::wrong_self_convention)]
pub struct PageXform {
    // view = o + x * a + y * b   (x, y in PDF user space)
    o: (f32, f32),
    a: (f32, f32),
    b: (f32, f32),
}

#[allow(clippy::wrong_self_convention)]
impl PageXform {
    pub fn for_page(page: &PdfPage<'_>) -> Self {
        let cfg = PdfRenderConfig::new().scale_page_by_factor(SAMPLE_SCALE);
        let map = |x: f32, y: f32| -> (f32, f32) {
            page.points_to_pixels(PdfPoints::new(x), PdfPoints::new(y), &cfg)
                .map(|(px, py)| (px as f32 / SAMPLE_SCALE, py as f32 / SAMPLE_SCALE))
                .unwrap_or((x, -y))
        };
        let o = map(0.0, 0.0);
        let px = map(SAMPLE_SPAN, 0.0);
        let py = map(0.0, SAMPLE_SPAN);
        Self {
            o,
            a: ((px.0 - o.0) / SAMPLE_SPAN, (px.1 - o.1) / SAMPLE_SPAN),
            b: ((py.0 - o.0) / SAMPLE_SPAN, (py.1 - o.1) / SAMPLE_SPAN),
        }
    }

    pub fn to_view(&self, x: f32, y: f32) -> Point {
        Point::new(
            self.o.0 + x * self.a.0 + y * self.b.0,
            self.o.1 + x * self.a.1 + y * self.b.1,
        )
    }

    pub fn to_pdf(&self, p: Point) -> (f32, f32) {
        let (dx, dy) = (p.x - self.o.0, p.y - self.o.1);
        let det = self.a.0 * self.b.1 - self.b.0 * self.a.1;
        if det.abs() < f32::EPSILON {
            return (p.x, -p.y);
        }
        (
            (dx * self.b.1 - dy * self.b.0) / det,
            (self.a.0 * dy - self.a.1 * dx) / det,
        )
    }

    pub fn rect_to_view(&self, r: &PdfRect) -> Rect {
        let a = self.to_view(r.left().value, r.top().value);
        let b = self.to_view(r.right().value, r.bottom().value);
        Rect::from_points(a, b)
    }

    pub fn rect_to_pdf(&self, r: &Rect) -> PdfRect {
        let (x0, y0) = self.to_pdf(r.min);
        let (x1, y1) = self.to_pdf(r.max);
        PdfRect::new_from_values(y0.min(y1), x0.min(x1), y0.max(y1), x0.max(x1))
    }

    pub fn point_to_pdf(&self, p: Point) -> (PdfPoints, PdfPoints) {
        let (x, y) = self.to_pdf(p);
        (PdfPoints::new(x), PdfPoints::new(y))
    }

    /// Clockwise rotation (degrees) of the page as displayed, derived from the
    /// transform, used to keep newly added text upright.
    pub fn display_rotation_deg(&self) -> f32 {
        // a = direction of +x in view space. Unrotated pages map +x to (1, 0).
        self.a.1.atan2(self.a.0).to_degrees()
    }
}
