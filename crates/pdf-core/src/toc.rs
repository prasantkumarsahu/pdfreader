//! Automatic table of contents: finds chapter and section headings from the
//! typography of page text lines.
//!
//! A tiny logistic-regression model scores every line on layout features
//! (size relative to body text, weight, numbering, spacing, position...).
//! When the document has a printed contents page, its entries are used
//! instead, mapped to real page indexes.

mod weights;

pub use weights::{BIAS, WEIGHTS};

use std::collections::HashMap;

use crate::geom::Size;
use crate::model::{OutlineNode, TextLine};

pub const FEATURE_COUNT: usize = 17;

/// Names of the classifier inputs, in [`weights::WEIGHTS`] order.
pub const FEATURES: [&str; FEATURE_COUNT] = [
    "larger than body text",
    "bold",
    "numbered",
    "chapter/part/section keyword",
    "all caps",
    "title case",
    "gap above",
    "gap below",
    "top of page",
    "short",
    "long",
    "ends like a sentence",
    "starts lowercase",
    "centred",
    "fills the column width",
    "starts with a bullet",
    "contact details or label: value",
];

pub type Features = [f32; FEATURE_COUNT];

const THRESHOLD: f32 = 0.5;
const MAX_TITLE_CHARS: usize = 120;
const KEYWORDS: [&str; 8] = [
    "chapter", "part", "section", "appendix", "lesson", "unit", "module", "book",
];

/// Probability that a line is a heading.
pub fn score(f: &Features) -> f32 {
    score_with(f, &weights::WEIGHTS, weights::BIAS)
}

pub fn score_with(f: &Features, w: &Features, bias: f32) -> f32 {
    let z = bias + f.iter().zip(w).map(|(a, b)| a * b).sum::<f32>();
    1.0 / (1.0 + (-z).exp())
}

/// Builds contents from the text lines of a whole document, in page order.
pub fn build_contents(lines: &[TextLine], page_sizes: &[Size]) -> Vec<OutlineNode> {
    if let Some(printed) = printed_contents(lines, page_sizes) {
        return printed;
    }
    let feats = features(lines, page_sizes);
    let mut picked: Vec<(usize, f32)> = feats
        .iter()
        .enumerate()
        .filter_map(|(i, f)| f.as_ref().map(|f| (i, score(f))))
        .filter(|(_, s)| *s >= THRESHOLD)
        .collect();
    // Guard against documents where every line looks like a heading.
    let cap = (lines.len() / 12).max(8);
    if picked.len() > cap {
        picked.sort_by(|a, b| b.1.total_cmp(&a.1));
        picked.truncate(cap);
        picked.sort_by_key(|(i, _)| *i);
    }
    let headings = merge_wrapped(lines, &picked);
    build_tree(&headings)
}

/// Classifier inputs per line; `None` for lines that can never be headings
/// (running headers and footers, page numbers, lines without letters).
pub fn features(lines: &[TextLine], page_sizes: &[Size]) -> Vec<Option<Features>> {
    let stats = Stats::new(lines, page_sizes);
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if stats.excluded(l, page_sizes) {
                return None;
            }
            let page = page_sizes
                .get(l.page)
                .copied()
                .unwrap_or(Size::new(612.0, 792.0));
            let prev = i
                .checked_sub(1)
                .map(|j| &lines[j])
                .filter(|p| p.page == l.page);
            let next = lines.get(i + 1).filter(|n| n.page == l.page);
            Some(line_features(l, prev, next, page, &stats))
        })
        .collect()
}

fn line_features(
    l: &TextLine,
    prev: Option<&TextLine>,
    next: Option<&TextLine>,
    page: Size,
    stats: &Stats,
) -> Features {
    let body = stats.body_size;
    let text = l.text.trim();
    let words = text.split_whitespace().count();
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    let all_caps = letters.len() >= 3 && letters.iter().all(|c| c.is_uppercase());
    let caps_words = text
        .split_whitespace()
        .filter(|w| w.chars().next().is_some_and(char::is_uppercase))
        .count();
    let title_case = words > 0 && caps_words * 10 >= words * 6;
    let gap_above = prev.map_or(2.0, |p| (l.rect.min.y - p.rect.max.y) / body);
    let gap_below = next.map_or(2.0, |n| (n.rect.min.y - l.rect.max.y) / body);
    let centre = (l.rect.center().x - page.w / 2.0).abs();
    let centred = centre < page.w * 0.08 && l.rect.width() < page.w * 0.6;
    let first = text.chars().next().unwrap_or(' ');
    let last = text.chars().last().unwrap_or(' ');
    let digits = text.chars().filter(char::is_ascii_digit).count();
    // "Phone: +91..." or "LinkedIn: name" is a field, not a heading.
    let label_value = !keyword_number(text)
        && text.split_once(": ").is_some_and(|(label, value)| {
            label.split_whitespace().count() <= 3 && !value.trim().is_empty()
        });
    let contact = label_value
        || text.contains('@')
        || text.contains("http")
        || text.contains("www.")
        || digits >= 7;
    let b = |v: bool| f32::from(u8::from(v));
    [
        // Smaller than body text counts against a line much faster.
        if l.font_size >= body {
            ((l.font_size / body - 1.0) / 0.5).min(2.0)
        } else {
            ((l.font_size / body - 1.0) / 0.1).max(-1.0)
        },
        b(l.bold && !stats.body_bold),
        b(numbering(text).is_some()),
        b(keyword_number(text)),
        b(all_caps),
        b(title_case),
        gap_above.clamp(0.0, 3.0),
        gap_below.clamp(0.0, 3.0),
        b(l.rect.min.y < page.h * 0.3),
        b(words <= 12),
        b(words > 20),
        b(matches!(last, '.' | ',' | ';') && !text.ends_with("..")),
        b(first.is_lowercase()),
        b(centred),
        b(l.rect.width() >= stats.column_width * 0.85),
        b(matches!(
            first,
            '●' | '•' | '▪' | '■' | '◦' | '‣' | '–' | '-' | '*' | '→' | '✓'
        )),
        b(contact),
    ]
}

/// Document-wide statistics used to normalise line features.
struct Stats {
    body_size: f32,
    body_bold: bool,
    /// Width of a full line of body text.
    column_width: f32,
    running: std::collections::HashSet<(String, i32)>,
    /// Header/footer bands (top or bottom, y bucket) used on many pages.
    margin_bands: std::collections::HashSet<(bool, i32)>,
}

impl Stats {
    fn new(lines: &[TextLine], page_sizes: &[Size]) -> Self {
        let pages = page_sizes.len();
        let mut sizes: HashMap<i32, usize> = HashMap::new();
        for l in lines {
            *sizes.entry((l.font_size * 2.0).round() as i32).or_default() += l.chars;
        }
        let body_q = sizes
            .iter()
            .max_by_key(|(s, n)| (**n, -**s))
            .map_or(20, |(s, _)| *s);
        let body_size = (body_q as f32 / 2.0).max(1.0);
        let (bold, all) = lines
            .iter()
            .filter(|l| (l.font_size * 2.0).round() as i32 == body_q)
            .fold((0, 0), |(b, a), l| {
                (b + if l.bold { l.chars } else { 0 }, a + l.chars)
            });
        let mut seen: HashMap<(String, i32), std::collections::HashSet<usize>> = HashMap::new();
        for l in lines {
            seen.entry(running_key(l)).or_default().insert(l.page);
        }
        let min_pages = (pages * 3 / 10).max(3);
        // Repeated on many pages overall, or on a run of nearby pages (side
        // tabs, section banners); headings repeat only chapters apart.
        let running = seen
            .into_iter()
            .filter(|(_, p)| p.len() >= min_pages || longest_run(p) >= 4)
            .map(|(k, _)| k)
            .collect();
        // Chapter names in running headers change through the document, so
        // also treat small text that sits in the same margin band on many
        // pages as a header or footer.
        let mut bands: HashMap<(bool, i32), std::collections::HashSet<usize>> = HashMap::new();
        for l in lines {
            if let Some(band) = margin_band(l, page_sizes, body_size) {
                bands.entry(band).or_default().insert(l.page);
            }
        }
        let margin_bands = bands
            .into_iter()
            .filter(|(_, p)| p.len() >= min_pages)
            .map(|(k, _)| k)
            .collect();
        let mut widths: Vec<f32> = lines
            .iter()
            .filter(|l| (l.font_size * 2.0).round() as i32 == body_q)
            .map(|l| l.rect.width())
            .collect();
        widths.sort_by(f32::total_cmp);
        let column_width = widths
            .get(widths.len() * 9 / 10)
            .copied()
            .unwrap_or(f32::INFINITY)
            .max(1.0);
        Self {
            body_size,
            body_bold: bold * 2 > all,
            column_width,
            running,
            margin_bands,
        }
    }

    fn excluded(&self, l: &TextLine, page_sizes: &[Size]) -> bool {
        let t = l.text.trim();
        !t.chars().any(char::is_alphabetic)
            || is_page_number(t)
            || is_caption(t)
            || self.running.contains(&running_key(l))
            || margin_band(l, page_sizes, self.body_size)
                .is_some_and(|b| self.margin_bands.contains(&b))
    }
}

/// Most pages in a row (allowing one-page gaps) that contain the same text.
fn longest_run(pages: &std::collections::HashSet<usize>) -> usize {
    let mut sorted: Vec<usize> = pages.iter().copied().collect();
    sorted.sort_unstable();
    let (mut best, mut run) = (0, 0);
    for (i, p) in sorted.iter().enumerate() {
        run = if i > 0 && p - sorted[i - 1] <= 2 {
            run + 1
        } else {
            1
        };
        best = best.max(run);
    }
    best
}

/// The top or bottom 10% of the page, for text no larger than body text.
fn margin_band(l: &TextLine, page_sizes: &[Size], body: f32) -> Option<(bool, i32)> {
    let h = page_sizes.get(l.page)?.h;
    if l.font_size > body * 1.15 {
        return None;
    }
    if l.rect.max.y < h * 0.1 {
        Some((true, (l.rect.min.y / 6.0).round() as i32))
    } else if l.rect.min.y > h * 0.9 {
        Some((false, (l.rect.min.y / 6.0).round() as i32))
    } else {
        None
    }
}

/// "Figure 3. ...", "Table 2 ...": captions are never headings.
fn is_caption(t: &str) -> bool {
    let mut words = t.split_whitespace();
    let (Some(k), Some(n)) = (words.next(), words.next()) else {
        return false;
    };
    let k = k.to_lowercase();
    [
        "figure", "fig.", "table", "listing", "example", "chart", "exhibit", "diagram", "plate",
    ]
    .contains(&k.as_str())
        && n.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && n.chars().any(|c| c.is_ascii_digit())
}

/// Words (sorted, digits normalised) plus a coarse vertical position, so
/// "Chapter 2 · page 14" on every page is recognised as a running header,
/// even when even and odd pages put the parts in a different order.
fn running_key(l: &TextLine) -> (String, i32) {
    let t: String = l
        .text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect();
    let mut words: Vec<&str> = t.split_whitespace().collect();
    words.sort_unstable();
    (words.join(" "), (l.rect.min.y / 6.0).round() as i32)
}

fn is_page_number(t: &str) -> bool {
    let lower = t.to_lowercase();
    let rest = lower
        .strip_prefix("page")
        .map(str::trim)
        .unwrap_or(lower.as_str());
    rest.split(|c: char| c.is_whitespace() || c == '/' || c == '-')
        .filter(|w| !w.is_empty() && *w != "of")
        .all(|w| w.chars().all(|c| c.is_ascii_digit()) || is_roman(w))
}

fn is_roman(w: &str) -> bool {
    !w.is_empty() && w.len() <= 6 && w.chars().all(|c| "ivxlcdm".contains(c))
}

/// Depth of a leading section number: "2" → 1, "2.3" → 2, "A.1" → 2,
/// "IV." → 1. `None` when the line does not start with one.
pub fn numbering(text: &str) -> Option<usize> {
    let first = text.split_whitespace().next()?;
    // A number alone is a page number or a list item, not a heading.
    text.split_whitespace().nth(1)?;
    let token = first.trim_end_matches(['.', ')', ':']);
    if token.is_empty() || token.len() > 12 {
        return None;
    }
    let parts: Vec<&str> = token.split('.').collect();
    let ok = parts.iter().enumerate().all(|(i, p)| {
        !p.is_empty()
            && (p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 3
                || i == 0 && p.len() == 1 && p.chars().all(|c| c.is_ascii_uppercase())
                || i == 0 && is_roman(&p.to_lowercase()) && p.chars().all(|c| c.is_uppercase()))
    });
    // "A" or "I" alone is too often an ordinary word.
    let single_letter =
        parts.len() == 1 && token.chars().all(char::is_alphabetic) && token.len() == 1;
    (ok && !(single_letter && !first.ends_with('.'))).then_some(parts.len())
}

/// "Chapter 3", "Part II", "Appendix A"...
fn keyword_number(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(k), Some(n)) = (words.next(), words.next()) else {
        return false;
    };
    let n = n.trim_end_matches(['.', ':', '—', '-']);
    KEYWORDS.contains(&k.to_lowercase().as_str())
        && !n.is_empty()
        && (n.chars().all(|c| c.is_ascii_digit())
            || is_roman(&n.to_lowercase())
            || n.len() == 1 && n.chars().all(|c| c.is_ascii_uppercase())
            || [
                "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
            ]
            .contains(&n.to_lowercase().as_str()))
}

struct Heading {
    page: usize,
    title: String,
    size: f32,
    bold: bool,
    numbered: Option<usize>,
    keyword: bool,
}

/// Joins a heading with the following line(s) when the title wraps, and
/// "Chapter 3" with a title set on the next line.
fn merge_wrapped(lines: &[TextLine], picked: &[(usize, f32)]) -> Vec<Heading> {
    let picked_set: std::collections::HashSet<usize> = picked.iter().map(|(i, _)| *i).collect();
    let mut out: Vec<Heading> = Vec::new();
    let mut consumed = std::collections::HashSet::new();
    for &(i, _) in picked {
        if consumed.contains(&i) {
            continue;
        }
        let l = &lines[i];
        let mut title = clean_title(&l.text);
        let mut last = l;
        let mut j = i + 1;
        while let Some(n) = lines.get(j) {
            let same_style = (n.font_size - l.font_size).abs() < 0.6 && n.bold == l.bold;
            let close = n.rect.min.y - last.rect.max.y < 0.8 * l.font_size;
            let label_only = numbering(&title).is_none() && is_label(&title);
            if n.page != l.page
                || !close
                // "Product Name" followed by "Product Name Settings".
                || clean_title(&n.text).starts_with(&title)
                || numbering(&n.text).is_some()
                || !(same_style || label_only && picked_set.contains(&j))
                || title.chars().count() > MAX_TITLE_CHARS
            {
                break;
            }
            let sep = if is_label(&title) && keyword_number(&title) {
                ": "
            } else {
                " "
            };
            title = format!("{title}{sep}{}", clean_title(&n.text));
            consumed.insert(j);
            last = n;
            j += 1;
            if j - i > 3 {
                break;
            }
        }
        out.push(Heading {
            page: l.page,
            numbered: numbering(&title),
            keyword: keyword_number(&title),
            title: truncate(&title),
            size: l.font_size,
            bold: l.bold,
        });
    }
    out
}

/// "Chapter 3", "2.1" or "IV" alone on a line: a label whose title follows.
fn is_label(t: &str) -> bool {
    let words = t.split_whitespace().count();
    words <= 2
        && (keyword_number(t)
            || t.split_whitespace().all(|w| {
                w.trim_end_matches('.')
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.')
            }))
}

fn clean_title(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(t: &str) -> String {
    if t.chars().count() <= MAX_TITLE_CHARS {
        return t.to_string();
    }
    let mut s: String = t.chars().take(MAX_TITLE_CHARS - 1).collect();
    s.push('…');
    s
}

/// Nests headings by level: numbering depth when present, otherwise the
/// rank of the heading's style (larger and bolder first), up to 3 levels.
fn build_tree(headings: &[Heading]) -> Vec<OutlineNode> {
    let mut styles: Vec<(i32, bool)> = headings
        .iter()
        .map(|h| ((h.size * 2.0).round() as i32, h.bold))
        .collect();
    styles.sort_by(|a, b| b.cmp(a));
    styles.dedup();
    let rank = |h: &Heading| {
        let key = ((h.size * 2.0).round() as i32, h.bold);
        styles.iter().position(|s| *s == key).unwrap_or(0).min(2) + 1
    };
    let levelled: Vec<(usize, OutlineNode)> = headings
        .iter()
        .map(|h| {
            let level = if h.keyword {
                1
            } else {
                h.numbered.map_or_else(|| rank(h), |d| d.min(3))
            };
            (
                level,
                OutlineNode {
                    title: h.title.clone(),
                    page: Some(h.page),
                    children: Vec::new(),
                },
            )
        })
        .collect();
    nest(levelled)
}

/// Turns a flat list of (level, node) into a tree.
fn nest(items: Vec<(usize, OutlineNode)>) -> Vec<OutlineNode> {
    // Stack of open nodes with their levels; closed nodes attach to the parent.
    let mut roots: Vec<OutlineNode> = Vec::new();
    let mut stack: Vec<(usize, OutlineNode)> = Vec::new();
    fn close(stack: &mut Vec<(usize, OutlineNode)>, roots: &mut Vec<OutlineNode>) {
        let (_, node) = stack.pop().expect("non-empty stack");
        match stack.last_mut() {
            Some((_, parent)) => parent.children.push(node),
            None => roots.push(node),
        }
    }
    for (level, node) in items {
        while stack.last().is_some_and(|(l, _)| *l >= level) {
            close(&mut stack, &mut roots);
        }
        stack.push((level, node));
    }
    while !stack.is_empty() {
        close(&mut stack, &mut roots);
    }
    roots
}

// ---- topics for stretches without headings ----

/// Sections spanning more pages than this without subheadings get topic titles.
const LONG_SECTION_PAGES: usize = 3;

/// Pages that would benefit from a topic title: every page when nothing
/// was detected, otherwise the pages of long sections without subheadings
/// (and a long stretch before the first heading). At most `max` pages.
pub fn topic_pages(contents: &[OutlineNode], page_count: usize, max: usize) -> Vec<usize> {
    let leaves = leaf_spans(contents, page_count);
    let mut pages: Vec<usize> = if leaves.is_empty() {
        (0..page_count).collect()
    } else {
        let first = leaves.iter().map(|(s, _)| *s).min().unwrap_or(0);
        let mut v: Vec<usize> = if first > LONG_SECTION_PAGES {
            (0..first).collect()
        } else {
            Vec::new()
        };
        for (start, end) in leaves {
            if end - start > LONG_SECTION_PAGES {
                v.extend(start..end);
            }
        }
        v
    };
    pages.sort_unstable();
    pages.dedup();
    pages.truncate(max);
    pages
}

/// (first page, end page exclusive) of every childless entry, where a
/// section ends at the next entry's page.
fn leaf_spans(contents: &[OutlineNode], page_count: usize) -> Vec<(usize, usize)> {
    let mut flat = Vec::new();
    fn walk(nodes: &[OutlineNode], out: &mut Vec<(usize, bool)>) {
        for n in nodes {
            if let Some(p) = n.page {
                out.push((p, n.children.is_empty()));
            }
            walk(&n.children, out);
        }
    }
    walk(contents, &mut flat);
    flat.iter()
        .enumerate()
        .filter(|(_, (_, leaf))| *leaf)
        .map(|(i, (page, _))| {
            let end = flat[i + 1..]
                .iter()
                .map(|(p, _)| *p)
                .find(|p| p > page)
                .unwrap_or(page_count);
            (*page, end.max(*page + 1))
        })
        .collect()
}

/// Joins consecutive pages whose titles say nearly the same thing, keeping
/// the first page and title of each run.
pub fn merge_topics(titles: &[(usize, String)]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (page, title) in titles {
        let title = title.trim();
        if title.is_empty() {
            continue;
        }
        if let Some((_, last)) = out.last()
            && similarity(last, title) >= 0.5
        {
            continue;
        }
        out.push((*page, title.to_string()));
    }
    out
}

/// Jaccard similarity of the words of two titles.
fn similarity(a: &str, b: &str) -> f32 {
    let words = |t: &str| -> std::collections::HashSet<String> {
        normalise(t)
            .split(' ')
            .filter(|w| w.len() > 2)
            .map(str::to_string)
            .collect()
    };
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(&b).count() as f32 / a.union(&b).count() as f32
}

/// Adds topic titles to detected contents: under the long sections they
/// fall in, before the first heading, or as the whole list when nothing was
/// detected. `mark` is prepended to topic titles (e.g. an icon for display).
pub fn with_topics(
    contents: &[OutlineNode],
    topics: &[(usize, String)],
    mark: &str,
) -> Vec<OutlineNode> {
    let node = |(page, title): &(usize, String)| OutlineNode {
        title: format!("{mark}{title}"),
        page: Some(*page),
        children: Vec::new(),
    };
    if contents.is_empty() {
        return topics.iter().map(node).collect();
    }
    let first = leaf_spans(contents, usize::MAX)
        .first()
        .map_or(0, |(s, _)| *s);
    let mut out: Vec<OutlineNode> = topics
        .iter()
        .filter(|(p, _)| *p < first)
        .map(node)
        .collect();
    let spans = leaf_spans(contents, usize::MAX);
    let mut leaf = 0;
    fn attach(
        nodes: &[OutlineNode],
        spans: &[(usize, usize)],
        leaf: &mut usize,
        topics: &[(usize, String)],
        node: &dyn Fn(&(usize, String)) -> OutlineNode,
    ) -> Vec<OutlineNode> {
        nodes
            .iter()
            .map(|n| {
                let mut n2 = n.clone();
                if n.page.is_some() && n.children.is_empty() {
                    let (start, end) = spans[*leaf];
                    *leaf += 1;
                    n2.children = topics
                        .iter()
                        .filter(|(p, _)| *p >= start && *p < end)
                        .map(node)
                        .collect();
                } else {
                    n2.children = attach(&n.children, spans, leaf, topics, node);
                }
                n2
            })
            .collect()
    }
    out.extend(attach(contents, &spans, &mut leaf, topics, &node));
    out
}

/// Removes the display mark added by [`with_topics`].
pub fn strip_mark(nodes: &[OutlineNode], mark: &str) -> Vec<OutlineNode> {
    nodes
        .iter()
        .map(|n| OutlineNode {
            title: n.title.strip_prefix(mark).unwrap_or(&n.title).to_string(),
            page: n.page,
            children: strip_mark(&n.children, mark),
        })
        .collect()
}

// ---- printed contents page ----

struct PrintedEntry {
    title: String,
    number: usize,
    indent: f32,
}

/// Uses a "Contents" page near the start of the document when it lists at
/// least three entries that can be matched to the pages they point at.
fn printed_contents(lines: &[TextLine], page_sizes: &[Size]) -> Option<Vec<OutlineNode>> {
    let pages = page_sizes.len();
    let search_pages = (pages / 6).clamp(4, 25);
    let start = lines.iter().position(|l| {
        l.page < search_pages && {
            let t = normalise(&l.text);
            t == "contents" || t == "table of contents"
        }
    })?;
    let toc_page = lines[start].page;
    let mut entries = Vec::new();
    let mut last_page = toc_page;
    let mut rest = &lines[start + 1..];
    for page in toc_page..pages {
        let n = rest.iter().take_while(|l| l.page == page).count();
        let (on_page, after) = rest.split_at(n);
        rest = after;
        // Headers and footers ("2/22 Doc ID ...") are not entries.
        let body: Vec<&TextLine> = on_page
            .iter()
            .filter(|l| {
                let h = page_sizes.get(page).map_or(f32::INFINITY, |s| s.h);
                l.rect.min.y > h * 0.08 && l.rect.max.y < h * 0.92
            })
            .collect();
        let mut found = Vec::new();
        let mut pending = String::new();
        for l in &body {
            match split_entry(&l.text) {
                Some((title, _)) if is_caption(&title) => {}
                Some((title, number)) => {
                    let title = if pending.is_empty() {
                        title
                    } else {
                        format!("{} {title}", std::mem::take(&mut pending))
                    };
                    found.push(PrintedEntry {
                        title,
                        number,
                        indent: l.rect.min.x,
                    });
                }
                // Titles that wrap put the page number on the second line.
                None if pending.len() < 200 => {
                    pending = clean_title(&format!("{pending} {}", l.text));
                }
                None => {}
            }
        }
        // Later pages continue the contents only while they are mostly
        // entries, and not a "List of figures" or "List of tables".
        let starts_list = body
            .iter()
            .any(|l| normalise(&l.text).starts_with("list of"));
        if page > toc_page && (starts_list || found.len() * 2 < body.len().max(1)) {
            break;
        }
        last_page = page;
        entries.extend(found);
    }
    if entries.len() < 3 {
        return None;
    }
    let offset = page_offset(lines, &entries, last_page)?;
    let mut indents: Vec<i32> = entries
        .iter()
        .map(|e| (e.indent / 6.0).round() as i32)
        .collect();
    indents.sort_unstable();
    indents.dedup();
    let items = entries
        .iter()
        .filter_map(|e| {
            let page = (e.number as i64 + offset).clamp(0, pages as i64 - 1) as usize;
            let by_indent = indents
                .iter()
                .position(|i| *i == (e.indent / 6.0).round() as i32)
                .unwrap_or(0)
                .min(2)
                + 1;
            let level = numbering(&e.title).map_or(by_indent, |d| d.min(3));
            (!e.title.is_empty()).then(|| {
                (
                    level,
                    OutlineNode {
                        title: truncate(&e.title),
                        page: Some(page),
                        children: Vec::new(),
                    },
                )
            })
        })
        .collect();
    Some(nest(items))
}

/// "Introduction ........ 12" → ("Introduction", 12).
fn split_entry(text: &str) -> Option<(String, usize)> {
    let t = text.trim();
    let digits_start = t
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit())
        .last()
        .map(|(i, _)| i)?;
    let number: usize = t[digits_start..].parse().ok()?;
    let title = t[..digits_start]
        .trim_end_matches(|c: char| c.is_whitespace() || ".·…_-–".contains(c))
        .trim();
    (title.chars().any(char::is_alphabetic) && number < 10_000)
        .then(|| (clean_title(title), number))
}

/// Difference between printed page numbers and page indexes, found by
/// locating entry titles on the pages after the contents.
fn page_offset(lines: &[TextLine], entries: &[PrintedEntry], after: usize) -> Option<i64> {
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for e in entries.iter().take(40) {
        let want = normalise(&e.title);
        if want.len() < 4 {
            continue;
        }
        if let Some(l) = lines.iter().filter(|l| l.page > after).find(|l| {
            let have = normalise(&l.text);
            have == want || have.ends_with(&want) && have.len() <= want.len() + 12
        }) {
            *votes.entry(l.page as i64 - e.number as i64).or_default() += 1;
        }
    }
    let (offset, n) = votes.into_iter().max_by_key(|(o, n)| (*n, -o.abs()))?;
    (n >= 2 || entries.len() <= 4 && n >= 1).then_some(offset)
}

fn normalise(t: &str) -> String {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;

    const A4: Size = Size { w: 595.0, h: 842.0 };

    /// Lays out lines top to bottom; each item is (text, size, bold).
    fn page(page: usize, items: &[(&str, f32, bool)]) -> Vec<TextLine> {
        let mut y = 60.0;
        let mut prev_style = None;
        items
            .iter()
            .map(|(text, size, bold)| {
                let heading = *size > 11.0 || *bold;
                let gap = if heading && prev_style != Some((*size, *bold)) {
                    14.0
                } else {
                    3.0
                };
                prev_style = Some((*size, *bold));
                y += gap;
                let rect =
                    Rect::from_xywh(72.0, y, (text.len() as f32 * size * 0.5).min(450.0), *size);
                y += size;
                TextLine {
                    page,
                    text: text.to_string(),
                    rect,
                    font_size: *size,
                    bold: *bold,
                    chars: text.chars().filter(|c| !c.is_whitespace()).count(),
                }
            })
            .collect()
    }

    const BODY: &str =
        "This sentence is ordinary body text that goes on for quite a while, as body text does.";

    fn body(n: usize) -> Vec<(&'static str, f32, bool)> {
        vec![(BODY, 10.0, false); n]
    }

    fn titles(nodes: &[OutlineNode]) -> Vec<String> {
        let mut out = Vec::new();
        fn walk(n: &[OutlineNode], depth: usize, out: &mut Vec<String>) {
            for x in n {
                out.push(format!(
                    "{}{}@{}",
                    "  ".repeat(depth),
                    x.title,
                    x.page.expect("page")
                ));
                walk(&x.children, depth + 1, out);
            }
        }
        walk(nodes, 0, &mut out);
        out
    }

    #[test]
    fn numbered_sections_nest() {
        let mut lines = Vec::new();
        let mut p0 = vec![("1 Introduction", 16.0, true)];
        p0.extend(body(10));
        p0.push(("1.1 Background", 12.0, true));
        p0.extend(body(10));
        lines.extend(page(0, &p0));
        let mut p1 = vec![("2 Methods", 16.0, true)];
        p1.extend(body(12));
        lines.extend(page(1, &p1));
        let toc = build_contents(&lines, &[A4, A4]);
        assert_eq!(
            titles(&toc),
            ["1 Introduction@0", "  1.1 Background@0", "2 Methods@1"]
        );
    }

    #[test]
    fn size_only_headings_and_levels() {
        let mut lines = Vec::new();
        for p in 0..3 {
            let mut items = vec![("Getting Started", 20.0, false)];
            items.extend(body(8));
            items.push(("Installing The Tools", 14.0, false));
            items.extend(body(8));
            lines.extend(page(p, &items));
        }
        // Make chapter titles distinct so they are not taken as running headers.
        for (i, l) in lines.iter_mut().filter(|l| l.font_size == 20.0).enumerate() {
            l.text = format!("Chapter Title Number {}", ["One", "Two", "Three"][i]);
        }
        for (i, l) in lines.iter_mut().filter(|l| l.font_size == 14.0).enumerate() {
            l.text = format!("Section Heading {}", ["Alpha", "Beta", "Gamma"][i]);
        }
        let toc = build_contents(&lines, &[A4; 3]);
        assert_eq!(toc.len(), 3);
        assert_eq!(toc[1].title, "Chapter Title Number Two");
        assert_eq!(toc[1].page, Some(1));
        assert_eq!(toc[1].children[0].title, "Section Heading Beta");
    }

    #[test]
    fn running_headers_and_page_numbers_are_ignored() {
        let mut lines = Vec::new();
        for p in 0..6 {
            let n = format!("{}", p + 1);
            let mut items: Vec<(&str, f32, bool)> = vec![("ACME ANNUAL REPORT 2026", 12.0, true)];
            items.extend(body(10));
            let mut l = page(p, &items);
            l.push(TextLine {
                page: p,
                text: n,
                rect: Rect::from_xywh(290.0, 800.0, 10.0, 10.0),
                font_size: 10.0,
                bold: false,
                chars: 1,
            });
            lines.extend(l);
        }
        assert!(build_contents(&lines, &[A4; 6]).is_empty());
    }

    #[test]
    fn plain_and_empty_documents_have_no_contents() {
        assert!(build_contents(&[], &[]).is_empty());
        let lines = page(0, &body(30));
        assert!(build_contents(&lines, &[A4]).is_empty());
    }

    #[test]
    fn wrapped_titles_and_chapter_labels_merge() {
        let mut items = vec![
            ("Chapter 3", 18.0, true),
            ("The Long Road Home", 18.0, true),
        ];
        items.extend(body(10));
        items.push(("A Very Long Section Title That", 13.0, true));
        items.push(("Continues On The Next Line", 13.0, true));
        items.extend(body(10));
        let toc = build_contents(&page(0, &items), &[A4]);
        assert_eq!(
            titles(&toc),
            [
                "Chapter 3: The Long Road Home@0",
                "  A Very Long Section Title That Continues On The Next Line@0"
            ]
        );
    }

    #[test]
    fn printed_contents_page_maps_to_real_pages() {
        let mut lines = page(
            0,
            &[
                ("Contents", 16.0, true),
                ("Introduction ........ 1", 10.0, false),
                ("Results .......... 3", 10.0, false),
                ("Discussion ........ 4", 10.0, false),
            ],
        );
        // Printed page 1 is the third page of the file (index 2).
        for (p, title) in [(2, "Introduction"), (4, "Results"), (5, "Discussion")] {
            let mut items = vec![(title, 10.0, false)];
            items.extend(body(5));
            lines.extend(page(p, &items));
        }
        let toc = build_contents(&lines, &[A4; 6]);
        assert_eq!(
            titles(&toc),
            ["Introduction@2", "Results@4", "Discussion@5"]
        );
    }

    fn leaf(title: &str, page: usize) -> OutlineNode {
        OutlineNode {
            title: title.into(),
            page: Some(page),
            children: Vec::new(),
        }
    }

    #[test]
    fn topic_pages_cover_long_sections_only() {
        assert_eq!(topic_pages(&[], 3, 10), [0, 1, 2]);
        assert_eq!(topic_pages(&[], 50, 5).len(), 5);
        // Intro is 1 page; Methods runs from page 2 to the end (10 pages).
        let toc = [leaf("Intro", 1), leaf("Methods", 2)];
        assert_eq!(topic_pages(&toc, 12, 100), (2..12).collect::<Vec<_>>());
        // A long stretch before the first heading is covered too.
        let toc = [leaf("Late", 6)];
        assert_eq!(topic_pages(&toc, 7, 100), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn similar_consecutive_topics_merge() {
        let t = |p, s: &str| (p, s.to_string());
        let merged = merge_topics(&[
            t(0, "Setting up the database"),
            t(1, "Setting up the database server"),
            t(2, "Writing the first query"),
            t(3, ""),
            t(4, "Query optimisation"),
        ]);
        assert_eq!(
            merged,
            [
                t(0, "Setting up the database"),
                t(2, "Writing the first query"),
                t(4, "Query optimisation")
            ]
        );
    }

    #[test]
    fn topics_attach_under_their_sections() {
        let toc = [leaf("Intro", 0), leaf("Body", 2)];
        let topics = [(2, "Alpha".to_string()), (5, "Beta".to_string())];
        let merged = with_topics(&toc, &topics, "* ");
        assert_eq!(
            titles(&merged),
            ["Intro@0", "Body@2", "  * Alpha@2", "  * Beta@5"]
        );
        assert_eq!(
            titles(&strip_mark(&merged, "* ")),
            ["Intro@0", "Body@2", "  Alpha@2", "  Beta@5"]
        );
        assert_eq!(
            titles(&with_topics(&[], &topics, "")),
            ["Alpha@2", "Beta@5"]
        );
    }

    #[test]
    fn numbering_patterns() {
        assert_eq!(numbering("2 Methods"), Some(1));
        assert_eq!(numbering("2.3.1 Detail"), Some(3));
        assert_eq!(numbering("A.1 Proofs"), Some(2));
        assert_eq!(numbering("IV. Results"), Some(1));
        assert_eq!(numbering("12"), None);
        assert_eq!(numbering("A quick note"), None);
        assert_eq!(numbering("In 2026 we"), None);
        assert!(keyword_number("Chapter 12"));
        assert!(keyword_number("Part II: Theory"));
        assert!(!keyword_number("Chapters are fun"));
        assert!(is_page_number("Page 3 of 10"));
        assert!(is_page_number("xii"));
        assert_eq!(split_entry("Results .... 12"), Some(("Results".into(), 12)));
    }
}
