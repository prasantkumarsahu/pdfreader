//! Specification for creating new documents (blank, from images, text,
//! clipboard or other PDFs) and the pure layout helpers it needs.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::geom::{Point, Rect, Size};

/// Points per CSS/screen pixel (96 dpi), used when a page matches an image.
pub const PT_PER_PX: f32 = 0.75;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PaperSize {
    A3,
    #[default]
    A4,
    A5,
    Letter,
    Legal,
    Tabloid,
    Custom(Size),
}

impl PaperSize {
    pub const PRESETS: [PaperSize; 6] = [
        PaperSize::A4,
        PaperSize::A3,
        PaperSize::A5,
        PaperSize::Letter,
        PaperSize::Legal,
        PaperSize::Tabloid,
    ];

    /// Portrait size in points.
    pub fn size_pt(self) -> Size {
        match self {
            PaperSize::A3 => Size::new(842.0, 1191.0),
            PaperSize::A4 => Size::new(595.0, 842.0),
            PaperSize::A5 => Size::new(420.0, 595.0),
            PaperSize::Letter => Size::new(612.0, 792.0),
            PaperSize::Legal => Size::new(612.0, 1008.0),
            PaperSize::Tabloid => Size::new(792.0, 1224.0),
            PaperSize::Custom(s) => Size::new(s.w.clamp(72.0, 14_400.0), s.h.clamp(72.0, 14_400.0)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PaperSize::A3 => "A3",
            PaperSize::A4 => "A4",
            PaperSize::A5 => "A5",
            PaperSize::Letter => "Letter",
            PaperSize::Legal => "Legal",
            PaperSize::Tabloid => "Tabloid",
            PaperSize::Custom(_) => "Custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSetup {
    pub paper: PaperSize,
    pub landscape: bool,
    /// Margin on every side, in points.
    pub margin: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            landscape: false,
            margin: 36.0,
        }
    }
}

impl PageSetup {
    pub fn page_size(&self) -> Size {
        let s = self.paper.size_pt();
        if self.landscape {
            Size::new(s.h, s.w)
        } else {
            s
        }
    }

    /// Area inside the margins, in view space (top-left origin).
    pub fn content_rect(&self) -> Rect {
        let s = self.page_size();
        let m = self.margin.clamp(0.0, s.w.min(s.h) * 0.4);
        Rect::from_xywh(m, m, s.w - 2.0 * m, s.h - 2.0 * m)
    }
}

/// Ruling printed on blank pages.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PaperStyle {
    #[default]
    Plain,
    Lined {
        spacing: f32,
    },
    Grid {
        spacing: f32,
    },
    Dots {
        spacing: f32,
    },
}

impl PaperStyle {
    pub fn label(self) -> &'static str {
        match self {
            PaperStyle::Plain => "Plain",
            PaperStyle::Lined { .. } => "Lined",
            PaperStyle::Grid { .. } => "Grid",
            PaperStyle::Dots { .. } => "Dot grid",
        }
    }

    pub fn spacing(self) -> Option<f32> {
        match self {
            PaperStyle::Plain => None,
            PaperStyle::Lined { spacing }
            | PaperStyle::Grid { spacing }
            | PaperStyle::Dots { spacing } => Some(spacing.max(4.0)),
        }
    }

    pub fn with_spacing(self, spacing: f32) -> Self {
        match self {
            PaperStyle::Plain => PaperStyle::Plain,
            PaperStyle::Lined { .. } => PaperStyle::Lined { spacing },
            PaperStyle::Grid { .. } => PaperStyle::Grid { spacing },
            PaperStyle::Dots { .. } => PaperStyle::Dots { spacing },
        }
    }
}

/// How an image is placed on its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ImageFit {
    /// Page uses the page setup; the image is scaled to fit inside the margins.
    #[default]
    FitToPage,
    /// Page uses the page setup; the image covers the whole page (cropped).
    FillPage,
    /// Page is sized to the image (1 px = 0.75 pt) with no margins.
    PageMatchesImage,
}

impl ImageFit {
    pub const ALL: [ImageFit; 3] = [
        ImageFit::FitToPage,
        ImageFit::FillPage,
        ImageFit::PageMatchesImage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ImageFit::FitToPage => "Fit inside margins",
            ImageFit::FillPage => "Fill page",
            ImageFit::PageMatchesImage => "Page matches image",
        }
    }
}

/// One input of a new document; sources are appended in order.
#[derive(Debug, Clone)]
pub enum CreateSource {
    Blank {
        count: usize,
        style: PaperStyle,
    },
    Image {
        name: String,
        bytes: Arc<Vec<u8>>,
    },
    Text {
        name: String,
        text: Arc<String>,
    },
    Pdf {
        path: PathBuf,
        password: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct CreateSpec {
    pub title: String,
    pub setup: PageSetup,
    pub image_fit: ImageFit,
    /// Font size for text sources, in points.
    pub text_size: f32,
    pub sources: Vec<CreateSource>,
}

/// Where an image of `img` (any unit) goes inside `area` for the given fit.
/// For [`ImageFit::FillPage`] the result may extend beyond `area`.
pub fn fit_rect(img: Size, area: Rect, fit: ImageFit) -> Rect {
    if img.w <= 0.0 || img.h <= 0.0 {
        return area;
    }
    let sx = area.width() / img.w;
    let sy = area.height() / img.h;
    let s = match fit {
        ImageFit::FitToPage => sx.min(sy),
        ImageFit::FillPage => sx.max(sy),
        ImageFit::PageMatchesImage => return area,
    };
    let (w, h) = (img.w * s, img.h * s);
    let c = area.center();
    Rect::from_min_max(
        Point::new(c.x - w / 2.0, c.y - h / 2.0),
        Point::new(c.x + w / 2.0, c.y + h / 2.0),
    )
}

/// Wraps one line (no newlines) to at most `cols` characters, breaking at
/// spaces where possible and hard-breaking longer words. Tabs become 4 spaces.
pub fn wrap_line(line: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let line = line.replace('\t', "    ");
    let chars: Vec<char> = line.trim_end().chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while chars.len() - start > cols {
        let window = &chars[start..start + cols + 1];
        // Break after the last space inside the window, if any (not at the start).
        let brk = window.iter().rposition(|c| *c == ' ').filter(|&i| i > 0);
        let end = match brk {
            Some(i) => start + i,
            None => start + cols,
        };
        out.push(
            chars[start..end]
                .iter()
                .collect::<String>()
                .trim_end()
                .to_string(),
        );
        start = end;
        while start < chars.len() && chars[start] == ' ' && brk.is_some() {
            start += 1;
        }
    }
    if start < chars.len() {
        out.push(chars[start..].iter().collect());
    }
    out
}

/// Lays text out into pages of at most `rows` lines of `cols` characters.
/// A form feed (`\x0c`) starts a new page. Always returns at least one page.
pub fn paginate_text(text: &str, cols: usize, rows: usize) -> Vec<Vec<String>> {
    let rows = rows.max(1);
    let mut pages: Vec<Vec<String>> = Vec::new();
    for (i, chunk) in text.split('\x0c').enumerate() {
        let chunk = if i == 0 {
            chunk
        } else {
            chunk.strip_prefix(['\r', '\n']).unwrap_or(chunk)
        };
        let mut lines: Vec<String> = Vec::new();
        for line in chunk.lines() {
            lines.extend(wrap_line(line, cols));
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.is_empty() {
            pages.push(Vec::new());
            continue;
        }
        pages.extend(lines.chunks(rows).map(<[String]>::to_vec));
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_at_spaces_and_hard_breaks_long_words() {
        assert_eq!(wrap_line("hello world foo", 11), vec!["hello world", "foo"]);
        assert_eq!(wrap_line("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap_line("", 10), vec![""]);
        assert_eq!(wrap_line("\tx", 10), vec!["    x"]);
    }

    #[test]
    fn paginates_and_honours_form_feed() {
        let text = (0..25)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let pages = paginate_text(&text, 80, 10);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[2].len(), 5);
        let pages = paginate_text("a\n\x0c\nb", 80, 10);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1], vec!["b"]);
        assert_eq!(paginate_text("", 80, 10).len(), 1);
    }

    #[test]
    fn fit_rect_keeps_aspect() {
        let area = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
        let r = fit_rect(Size::new(200.0, 100.0), area, ImageFit::FitToPage);
        assert_eq!((r.width(), r.height()), (100.0, 50.0));
        assert_eq!(r.min.y, 25.0);
        let r = fit_rect(Size::new(200.0, 100.0), area, ImageFit::FillPage);
        assert_eq!((r.width(), r.height()), (200.0, 100.0));
    }

    #[test]
    fn landscape_swaps_dimensions() {
        let s = PageSetup {
            landscape: true,
            ..PageSetup::default()
        };
        assert_eq!(s.page_size(), Size::new(842.0, 595.0));
    }
}
