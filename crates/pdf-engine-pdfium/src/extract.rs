//! Read-only extraction of document and page data.

use pdf_core::*;
use pdfium_render::prelude::*;

use crate::convert::from_color;
use crate::lopdf_ops::AnnotColors;
use crate::xform::PageXform;

const MAX_OUTLINE_NODES: usize = 20_000;

pub fn doc_info(doc: &PdfDocument<'_>) -> DocInfo {
    let page_sizes = doc
        .pages()
        .page_sizes()
        .unwrap_or_default()
        .iter()
        .map(|r| Size::new(r.width().value.abs(), r.height().value.abs()))
        .collect::<Vec<_>>();
    let metadata = doc
        .metadata()
        .iter()
        .filter(|t| !t.value().trim().is_empty())
        .map(|t| (format!("{:?}", t.tag_type()), t.value().to_string()))
        .collect();
    let mut budget = MAX_OUTLINE_NODES;
    let outline = doc
        .bookmarks()
        .root()
        .map(|b| outline_level(&b, &mut budget, 0))
        .unwrap_or_default();
    DocInfo {
        page_labels: vec![None; page_sizes.len()],
        page_sizes,
        outline,
        metadata,
        pdf_version: format!("{:?}", doc.version()),
        has_form: doc.form().is_some(),
        file_size: 0,
    }
}

fn outline_level(first: &PdfBookmark<'_>, budget: &mut usize, depth: usize) -> Vec<OutlineNode> {
    let mut out = Vec::new();
    if depth > 32 {
        return out;
    }
    // `iter_siblings` leaves out the bookmark it is called on.
    for b in std::iter::once(first.clone()).chain(first.iter_siblings()) {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let page = b
            .destination()
            .and_then(|d| d.page_index().ok())
            .or_else(|| {
                b.action()
                    .as_ref()
                    .and_then(|a| a.as_local_destination_action())
                    .and_then(|a| a.destination().ok())
                    .and_then(|d| d.page_index().ok())
            })
            .map(|p| p as usize);
        let children = b
            .first_child()
            .map(|c| outline_level(&c, budget, depth + 1))
            .unwrap_or_default();
        out.push(OutlineNode {
            title: b.title().unwrap_or_default().trim().to_string(),
            page,
            children,
        });
    }
    out
}

fn annot_kind(t: PdfPageAnnotationType) -> AnnotKind {
    use PdfPageAnnotationType as T;
    match t {
        T::Highlight => AnnotKind::Highlight,
        T::Underline => AnnotKind::Underline,
        T::Strikeout => AnnotKind::StrikeOut,
        T::Squiggly => AnnotKind::Squiggly,
        T::Text => AnnotKind::Note,
        T::FreeText => AnnotKind::FreeText,
        T::Ink => AnnotKind::Ink,
        T::Square => AnnotKind::Square,
        T::Circle => AnnotKind::Circle,
        T::Line => AnnotKind::Line,
        T::Stamp => AnnotKind::Stamp,
        T::Link => AnnotKind::Link,
        T::Widget | T::XfaWidget => AnnotKind::Widget,
        T::Popup => AnnotKind::Popup,
        _ => AnnotKind::Other,
    }
}

/// Whether `page` (or any page, for `None`) has user markup annotations,
/// the ones whose colour is shown.
pub fn has_markup(doc: &PdfDocument<'_>, page: Option<usize>) -> bool {
    let pages = doc.pages();
    let indices = match page {
        Some(p) => p..p + 1,
        None => 0..pages.len() as usize,
    };
    indices.into_iter().any(|i| {
        pages.get(i as PdfPageIndex).is_ok_and(|p| {
            p.annotations()
                .iter()
                .any(|a| annot_kind(a.annotation_type()).is_user_markup())
        })
    })
}

/// User-visible annotations across the document (links, widgets and popups
/// excluded). `colors` comes from [`crate::lopdf_ops::annotation_colors`].
pub fn all_annotations(doc: &PdfDocument<'_>, colors: &AnnotColors) -> Vec<AnnotationInfo> {
    let mut out = Vec::new();
    for (index, page) in doc.pages().iter().enumerate() {
        let xf = PageXform::for_page(&page);
        for (i, a) in page.annotations().iter().enumerate() {
            let kind = annot_kind(a.annotation_type());
            if !kind.is_user_markup() {
                continue;
            }
            out.push(AnnotationInfo {
                page: index,
                index: i,
                kind,
                rect: a.bounds().map(|r| xf.rect_to_view(&r)).unwrap_or_default(),
                contents: a.contents().unwrap_or_default(),
                color: colors.get(&(index, i)).copied(),
            });
        }
        if out.len() > 50_000 {
            break;
        }
    }
    out
}

/// Text, links, annotations, form fields and objects of one page. `colors`
/// comes from [`crate::lopdf_ops::annotation_colors`].
pub fn page_detail(
    doc: &PdfDocument<'_>,
    index: usize,
    colors: &AnnotColors,
) -> Result<PageDetail, PdfError> {
    let page = doc
        .pages()
        .get(index as PdfPageIndex)
        .map_err(crate::convert::map_err)?;
    let xf = PageXform::for_page(&page);
    let mut detail = PageDetail::default();

    if let Ok(text) = page.text() {
        for ch in text.chars().iter() {
            let Some(c) = ch.unicode_char() else { continue };
            let rect = ch
                .loose_bounds()
                .map(|r| xf.rect_to_view(&r))
                .unwrap_or_default();
            detail.text.glyphs.push(Glyph { ch: c, rect });
        }
    }

    for link in page.links().iter() {
        let Ok(r) = link.rect() else { continue };
        let target = if let Some(p) = link.destination().and_then(|d| d.page_index().ok()) {
            Some(LinkTarget::Page(p as usize))
        } else {
            link.action().and_then(|a| match &a {
                PdfAction::Uri(u) => u.uri().ok().map(LinkTarget::Uri),
                PdfAction::LocalDestination(d) => d
                    .destination()
                    .ok()
                    .and_then(|d| d.page_index().ok())
                    .map(|p| LinkTarget::Page(p as usize)),
                _ => None,
            })
        };
        if let Some(target) = target {
            detail.links.push(Link {
                rect: xf.rect_to_view(&r),
                target,
            });
        }
    }

    for (i, a) in page.annotations().iter().enumerate() {
        let kind = annot_kind(a.annotation_type());
        let rect = a.bounds().map(|r| xf.rect_to_view(&r)).unwrap_or_default();
        if let Some(field) = a.as_form_field() {
            detail.fields.push(form_field(field, index, i, rect));
        }
        detail.annotations.push(AnnotationInfo {
            page: index,
            index: i,
            kind,
            rect,
            contents: a.contents().unwrap_or_default(),
            color: colors.get(&(index, i)).copied(),
        });
    }

    for (i, o) in page.objects().iter().enumerate() {
        let rect = o
            .bounds()
            .map(|q| xf.rect_to_view(&q.to_rect()))
            .unwrap_or_default();
        let mut info = PageObjectInfo {
            index: i,
            kind: ObjectKind::Other,
            rect,
            text: None,
            font_size: None,
            font_name: None,
            color: o.fill_color().ok().map(from_color),
        };
        match &o {
            PdfPageObject::Text(t) => {
                info.kind = ObjectKind::Text;
                info.text = Some(t.text());
                info.font_size = Some(t.scaled_font_size().value);
                info.font_name = Some(t.font().family());
            }
            PdfPageObject::Image(_) => info.kind = ObjectKind::Image,
            PdfPageObject::Path(_) => info.kind = ObjectKind::Path,
            _ => {}
        }
        detail.objects.push(info);
    }

    Ok(detail)
}

fn form_field(
    field: &PdfFormField<'_>,
    page: usize,
    annot_index: usize,
    rect: Rect,
) -> FormFieldInfo {
    let mut info = FormFieldInfo {
        page,
        annot_index,
        name: field.name().unwrap_or_default(),
        kind: FieldKind::Unknown,
        rect,
        value: String::new(),
        checked: false,
        options: Vec::new(),
    };
    match field {
        PdfFormField::Text(f) => {
            info.kind = FieldKind::Text;
            info.value = f.value().unwrap_or_default();
        }
        PdfFormField::Checkbox(f) => {
            info.kind = FieldKind::Checkbox;
            info.checked = f.is_checked().unwrap_or(false);
        }
        PdfFormField::RadioButton(f) => {
            info.kind = FieldKind::Radio;
            info.checked = f.is_checked().unwrap_or(false);
        }
        PdfFormField::ComboBox(f) => {
            info.kind = FieldKind::ComboBox;
            info.value = f.value().unwrap_or_default();
            info.options = f
                .options()
                .iter()
                .filter_map(|o| o.label().cloned())
                .collect();
        }
        PdfFormField::ListBox(f) => {
            info.kind = FieldKind::ListBox;
            info.value = f.value().unwrap_or_default();
            info.options = f
                .options()
                .iter()
                .filter_map(|o| o.label().cloned())
                .collect();
        }
        PdfFormField::PushButton(_) => info.kind = FieldKind::PushButton,
        PdfFormField::Signature(_) => info.kind = FieldKind::Signature,
        PdfFormField::Unknown(_) => {}
    }
    info
}

pub fn search_page(
    doc: &PdfDocument<'_>,
    index: usize,
    query: &str,
    opts: SearchOptions,
) -> Vec<SearchHit> {
    let Ok(page) = doc.pages().get(index as PdfPageIndex) else {
        return Vec::new();
    };
    let Ok(text) = page.text() else {
        return Vec::new();
    };
    let Ok(search) = text.search(
        query,
        &PdfSearchOptions::new()
            .match_case(opts.match_case)
            .match_whole_word(opts.whole_word),
    ) else {
        return Vec::new();
    };
    let xf = PageXform::for_page(&page);
    let page_w = page.width().value;
    let mut hits = Vec::new();
    for segments in search.iter(PdfSearchDirection::SearchForward) {
        let mut rects = Vec::new();
        let mut context = String::new();
        for seg in segments.iter() {
            let b = seg.bounds();
            rects.push(xf.rect_to_view(&b));
            if context.is_empty() {
                let line = PdfRect::new_from_values(b.bottom().value, 0.0, b.top().value, page_w);
                context = text.inside_rect(line);
            }
        }
        if rects.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            page: index,
            rects,
            context: tidy_context(&context, query),
        });
        if hits.len() >= 5_000 {
            break;
        }
    }
    hits
}

fn tidy_context(line: &str, query: &str) -> String {
    let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = line.to_lowercase();
    let pos = lower.find(&query.to_lowercase()).unwrap_or(0);
    let chars: Vec<char> = line.chars().collect();
    let char_pos = lower
        .get(..pos)
        .map_or(0, |s| s.chars().count())
        .min(chars.len());
    let start = char_pos.saturating_sub(40);
    let end = (char_pos + query.chars().count() + 40).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// Longest line text kept for contents analysis.
const MAX_LINE_CHARS: usize = 240;
/// Hard cap while collecting a line, before dot leaders are collapsed.
const MAX_RAW_LINE_CHARS: usize = 4_000;

/// The page's text as lines, with the font size and weight of each line.
pub fn page_lines(doc: &PdfDocument<'_>, index: usize) -> Vec<TextLine> {
    let Ok(page) = doc.pages().get(index as PdfPageIndex) else {
        return Vec::new();
    };
    let Ok(text) = page.text() else {
        return Vec::new();
    };
    let xf = PageXform::for_page(&page);
    let mut lines = Vec::new();
    let mut cur = LineBuilder::default();
    for ch in text.chars().iter() {
        let Some(c) = ch.unicode_char() else { continue };
        if c == '\r' || c == '\n' {
            cur.flush(index, &mut lines);
            continue;
        }
        // Spaces (often generated by PDFium) have unreliable boxes.
        if c.is_whitespace() {
            cur.push_space();
            continue;
        }
        let Ok(bounds) = ch.loose_bounds() else {
            continue;
        };
        let rect = xf.rect_to_view(&bounds);
        if cur.breaks_before(&rect) {
            cur.flush(index, &mut lines);
        }
        let mut size = ch.scaled_font_size().value;
        if size < 2.0 {
            // Some producers scale text with the matrix and use size 1.
            size = rect.height() / 1.15;
        }
        // PDFium's font weight is derived from stem widths and unreliable for
        // embedded fonts, so use the name ("ABCDEF+Arial-BoldMT") instead.
        let bold = ch.font_is_bold_reenforced() || {
            let name = ch.font_name().to_ascii_lowercase();
            ["bold", "black", "heavy", "semibold", "demi"]
                .iter()
                .any(|k| name.contains(k))
        };
        cur.push(c, rect, size, bold);
    }
    cur.flush(index, &mut lines);
    lines
}

#[derive(Default)]
struct LineBuilder {
    text: String,
    rect: Option<Rect>,
    last: Option<Rect>,
    /// (size in quarter points, characters)
    sizes: Vec<(i32, usize)>,
    bold: usize,
    chars: usize,
}

impl LineBuilder {
    /// A character that starts below the line, or jumps back to the left,
    /// begins a new line even when PDFium did not insert a line break.
    fn breaks_before(&self, r: &Rect) -> bool {
        let Some(last) = self.last else { return false };
        let overlap = last.max.y.min(r.max.y) - last.min.y.max(r.min.y);
        overlap < 0.3 * last.height().min(r.height()).max(1.0)
    }

    fn push_space(&mut self) {
        if self.chars > 0 && !self.text.ends_with(' ') {
            self.text.push(' ');
        }
    }

    fn push(&mut self, c: char, r: Rect, size: f32, bold: bool) {
        if let Some(last) = self.last
            && r.min.x - last.max.x > 0.25 * size
            && !self.text.ends_with(' ')
        {
            self.text.push(' ');
        }
        if self.text.len() < MAX_RAW_LINE_CHARS {
            self.text.push(c);
        }
        self.rect = Some(self.rect.map_or(r, |a| a.union(&r)));
        self.last = Some(r);
        let q = (size * 4.0).round() as i32;
        match self.sizes.iter_mut().find(|(s, _)| *s == q) {
            Some(e) => e.1 += 1,
            None => self.sizes.push((q, 1)),
        }
        self.bold += usize::from(bold);
        self.chars += 1;
    }

    fn flush(&mut self, page: usize, out: &mut Vec<TextLine>) {
        let b = std::mem::take(self);
        let (Some(rect), true) = (b.rect, b.chars > 0) else {
            return;
        };
        let size = b
            .sizes
            .iter()
            .max_by_key(|(s, n)| (*n, *s))
            .map_or(0.0, |(s, _)| *s as f32 / 4.0);
        out.push(TextLine {
            page,
            text: shorten(&collapse_leaders(b.text.trim())),
            rect,
            font_size: size,
            bold: b.bold * 5 >= b.chars * 3,
            chars: b.chars,
        });
    }
}

/// "Introduction . . . . . . 12" becomes "Introduction … 12", so
/// contents-page entries keep their page numbers after truncation.
fn collapse_leaders(s: &str) -> String {
    let is_leader = |c: char| matches!(c, '.' | '·' | '…' | '_' | '•');
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        let mut leaders = 0;
        while j < chars.len() && (is_leader(chars[j]) || chars[j] == ' ') {
            leaders += usize::from(is_leader(chars[j]));
            j += 1;
        }
        if leaders >= 4 {
            out.push_str(" … ");
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.trim().to_string()
}

/// Keeps the start and the end (where a page number would be) of long lines.
fn shorten(s: &str) -> String {
    let n = s.chars().count();
    if n <= MAX_LINE_CHARS {
        return s.to_string();
    }
    let head: String = s.chars().take(MAX_LINE_CHARS - 40).collect();
    let tail: String = s.chars().skip(n - 36).collect();
    format!("{head} … {tail}")
}

#[cfg(test)]
mod tests {
    use super::{MAX_LINE_CHARS, collapse_leaders, shorten, tidy_context};

    #[test]
    fn leaders_collapse_and_long_lines_keep_their_end() {
        assert_eq!(collapse_leaders("1 Intro . . . . . . . 5"), "1 Intro … 5");
        assert_eq!(collapse_leaders("Results.........12"), "Results … 12");
        assert_eq!(collapse_leaders("e.g. a.b"), "e.g. a.b");
        let long = format!("{} 42", "word ".repeat(100));
        assert!(shorten(&long).ends_with(" 42"));
        assert!(shorten(&long).chars().count() <= MAX_LINE_CHARS);
    }

    #[test]
    fn context_is_trimmed_around_match() {
        let line = format!("{} needle {}", "a ".repeat(50), "b ".repeat(50));
        let c = tidy_context(&line, "needle");
        assert!(c.contains("needle"));
        assert!(c.starts_with('…') && c.ends_with('…'));
        assert!(c.chars().count() < 100);
    }
}
