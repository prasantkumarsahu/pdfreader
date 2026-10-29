//! Text selection over extracted glyphs.

use crate::geom::{Point, Rect};
use crate::model::Glyph;

/// Index of the glyph closest to `p` (within `tolerance` points), if any.
pub fn glyph_at(glyphs: &[Glyph], p: Point, tolerance: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, g) in glyphs.iter().enumerate() {
        if g.ch.is_control() && g.ch != '\n' {
            continue;
        }
        let r = g.rect;
        let dx = (r.min.x - p.x).max(0.0).max(p.x - r.max.x);
        let dy = (r.min.y - p.y).max(0.0).max(p.y - r.max.y);
        let d = dx * dx + dy * dy * 4.0; // prefer the same line
        if d <= tolerance * tolerance && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// Inclusive glyph range selected by dragging from `a` to `b`.
pub fn selection_range(glyphs: &[Glyph], a: Point, b: Point) -> Option<(usize, usize)> {
    let tol = 24.0;
    let i = glyph_at(glyphs, a, tol)?;
    let j = glyph_at(glyphs, b, tol)?;
    Some((i.min(j), i.max(j)))
}

/// Text for an inclusive glyph range.
pub fn text_of(glyphs: &[Glyph], range: (usize, usize)) -> String {
    let (s, e) = range;
    let mut out = String::new();
    for g in glyphs.iter().take(e + 1).skip(s) {
        match g.ch {
            '\r' => {}
            '\u{2}' => {} // PDFium soft-hyphen marker
            c => out.push(c),
        }
    }
    out
}

/// Merges per-glyph rectangles into one rectangle per line for drawing.
pub fn line_rects(glyphs: &[Glyph], range: (usize, usize)) -> Vec<Rect> {
    let (s, e) = range;
    let mut out: Vec<Rect> = Vec::new();
    for g in glyphs.iter().take(e + 1).skip(s) {
        if g.ch.is_whitespace() && g.rect.width() <= 0.01 {
            continue;
        }
        if g.rect.width() <= 0.0 || g.rect.height() <= 0.0 {
            continue;
        }
        match out.last_mut() {
            Some(last) if same_line(last, &g.rect) => *last = last.union(&g.rect),
            _ => out.push(g.rect),
        }
    }
    out
}

fn same_line(a: &Rect, b: &Rect) -> bool {
    let overlap = a.max.y.min(b.max.y) - a.min.y.max(b.min.y);
    overlap > 0.5 * a.height().min(b.height()) && b.min.x >= a.min.x - 2.0
}

/// Word boundaries around glyph `i` (inclusive range), for double-click.
pub fn word_at(glyphs: &[Glyph], i: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'' || c == '-';
    if !glyphs.get(i).is_some_and(|g| is_word(g.ch)) {
        return (i, i);
    }
    let mut s = i;
    while s > 0 && is_word(glyphs[s - 1].ch) {
        s -= 1;
    }
    let mut e = i;
    while e + 1 < glyphs.len() && is_word(glyphs[e + 1].ch) {
        e += 1;
    }
    (s, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, y: f32) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, ch)| Glyph {
                ch,
                rect: Rect::from_xywh(i as f32 * 6.0, y, 6.0, 10.0),
            })
            .collect()
    }

    #[test]
    fn selects_and_extracts_text() {
        let mut g = line("Hello world", 0.0);
        g.push(Glyph {
            ch: '\n',
            rect: Rect::default(),
        });
        g.extend(line("Second", 20.0));
        let r = selection_range(&g, Point::new(1.0, 5.0), Point::new(13.0, 25.0)).expect("range");
        assert_eq!(text_of(&g, r), "Hello world\nSec");
        assert_eq!(line_rects(&g, r).len(), 2);
    }

    #[test]
    fn word_boundaries() {
        let g = line("foo bar-baz qux", 0.0);
        assert_eq!(text_of(&g, word_at(&g, 5)), "bar-baz");
        assert_eq!(word_at(&g, 3), (3, 3));
    }
}
