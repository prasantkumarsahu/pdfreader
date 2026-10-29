//! Small helpers shared by the UI.

use pdf_core::Color;

/// Parses page ranges like `"1-3, 5, 8-"` (1-based, inclusive) into sorted
/// zero-based page indices. Open-ended ranges run to `count`.
pub fn parse_page_ranges(input: &str, count: usize) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    for part in input
        .split([',', ';'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (part, part),
        };
        let parse = |s: &str, default: usize| -> Result<usize, String> {
            if s.is_empty() {
                Ok(default)
            } else {
                s.parse::<usize>()
                    .map_err(|_| format!("'{s}' is not a page number"))
            }
        };
        let start = parse(a, 1)?;
        let end = parse(b, count)?;
        if start == 0 || end == 0 || start > count || end > count {
            return Err(format!("pages must be between 1 and {count}"));
        }
        let (lo, hi) = (start.min(end), start.max(end));
        out.extend((lo - 1)..hi);
    }
    if out.is_empty() {
        return Err("enter at least one page".into());
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Splits sorted page indices into contiguous inclusive ranges.
pub fn contiguous_ranges(pages: &[usize]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &p in pages {
        match out.last_mut() {
            Some((_, end)) if *end + 1 == p => *end = p,
            _ => out.push((p, p)),
        }
    }
    out
}

pub fn to_egui(c: Color) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

pub fn from_egui(c: egui::Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_page_ranges("1-3, 5", 10), Ok(vec![0, 1, 2, 4]));
        assert_eq!(parse_page_ranges("8-", 10), Ok(vec![7, 8, 9]));
        assert_eq!(parse_page_ranges("3-1", 10), Ok(vec![0, 1, 2]));
        assert!(parse_page_ranges("0", 10).is_err());
        assert!(parse_page_ranges("11", 10).is_err());
        assert!(parse_page_ranges("x", 10).is_err());
        assert!(parse_page_ranges("", 10).is_err());
    }

    #[test]
    fn groups_contiguous_pages() {
        assert_eq!(
            contiguous_ranges(&[0, 1, 2, 5, 7, 8]),
            vec![(0, 2), (5, 5), (7, 8)]
        );
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KB");
    }
}
