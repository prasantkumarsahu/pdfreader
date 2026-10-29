//! Read-only extraction of document and page data.

use pdf_core::*;
use pdfium_render::prelude::*;

use crate::convert::from_color;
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
    for b in first.iter_siblings() {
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

/// User-visible annotations across the document (links, widgets and popups excluded).
pub fn all_annotations(doc: &PdfDocument<'_>) -> Vec<AnnotationInfo> {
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
                color: a.stroke_color().ok().map(from_color),
            });
        }
        if out.len() > 50_000 {
            break;
        }
    }
    out
}

pub fn page_detail(doc: &PdfDocument<'_>, index: usize) -> Result<PageDetail, PdfError> {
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
            color: a.stroke_color().ok().map(from_color),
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

#[cfg(test)]
mod tests {
    use super::tidy_context;

    #[test]
    fn context_is_trimmed_around_match() {
        let line = format!("{} needle {}", "a ".repeat(50), "b ".repeat(50));
        let c = tidy_context(&line, "needle");
        assert!(c.contains("needle"));
        assert!(c.starts_with('…') && c.ends_with('…'));
        assert!(c.chars().count() < 100);
    }
}
