//! Page layout and zoom math, independent of any GUI toolkit.

use serde::{Deserialize, Serialize};

use crate::geom::{Point, Rect, Size};

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;

/// Preset zoom steps used by zoom in / zoom out.
pub const ZOOM_STEPS: &[f32] = &[
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0,
    8.0, 10.0, 12.0, 16.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ViewMode {
    /// All pages stacked vertically.
    #[default]
    Continuous,
    /// One page at a time.
    SinglePage,
    /// Pages side by side in pairs, scrolling vertically.
    TwoPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum ZoomMode {
    #[default]
    FitWidth,
    FitPage,
    Custom(f32),
}

/// Spacing around pages in layout units (screen points).
#[derive(Debug, Clone, Copy)]
pub struct Spacing {
    pub margin: f32,
    pub gap: f32,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            margin: 16.0,
            gap: 12.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSlot {
    pub page: usize,
    /// Rectangle of the page in layout space (already multiplied by zoom).
    pub rect: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub slots: Vec<PageSlot>,
    pub total: Size,
    pub zoom: f32,
}

pub fn clamp_zoom(z: f32) -> f32 {
    if z.is_finite() {
        z.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// Next preset zoom level above (`up`) or below the current zoom.
pub fn step_zoom(current: f32, up: bool) -> f32 {
    let eps = 0.001;
    let next = if up {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|&z| z > current + eps)
            .unwrap_or(MAX_ZOOM)
    } else {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&z| z < current - eps)
            .unwrap_or(MIN_ZOOM)
    };
    clamp_zoom(next)
}

/// Resolves a zoom mode into a concrete scale factor for the given viewport.
///
/// `reference` is the size (in points) of the page the fit is computed for,
/// usually the current page.
pub fn resolve_zoom(
    mode: ZoomMode,
    view: ViewMode,
    reference: Size,
    viewport: Size,
    spacing: Spacing,
) -> f32 {
    if reference.w <= 0.0 || reference.h <= 0.0 {
        return 1.0;
    }
    let content_w = match view {
        ViewMode::TwoPage => reference.w * 2.0 + spacing.gap,
        _ => reference.w,
    };
    let avail_w = (viewport.w - spacing.margin * 2.0).max(50.0);
    let avail_h = (viewport.h - spacing.margin * 2.0).max(50.0);
    let fit_w = avail_w / content_w;
    let z = match mode {
        ZoomMode::Custom(z) => z,
        ZoomMode::FitWidth => fit_w,
        ZoomMode::FitPage => fit_w.min(avail_h / reference.h),
    };
    clamp_zoom(z)
}

/// Lays out pages for display.
///
/// In [`ViewMode::SinglePage`] only `current` is laid out.
pub fn compute_layout(
    sizes: &[Size],
    view: ViewMode,
    zoom: f32,
    viewport_w: f32,
    current: usize,
    spacing: Spacing,
) -> Layout {
    let zoom = clamp_zoom(zoom);
    let mut slots = Vec::with_capacity(sizes.len());
    let Spacing { margin, gap } = spacing;

    match view {
        ViewMode::Continuous | ViewMode::SinglePage => {
            let pages: Vec<usize> = if view == ViewMode::SinglePage {
                if sizes.is_empty() {
                    vec![]
                } else {
                    vec![current.min(sizes.len() - 1)]
                }
            } else {
                (0..sizes.len()).collect()
            };
            let max_w = pages.iter().map(|&i| sizes[i].w * zoom).fold(0.0, f32::max);
            let total_w = (max_w + margin * 2.0).max(viewport_w);
            let mut y = margin;
            for i in pages {
                let s = sizes[i].scaled(zoom);
                let x = (total_w - s.w) * 0.5;
                slots.push(PageSlot {
                    page: i,
                    rect: Rect::from_xywh(x, y, s.w, s.h),
                });
                y += s.h + gap;
            }
            let total_h = if slots.is_empty() {
                margin * 2.0
            } else {
                y - gap + margin
            };
            Layout {
                slots,
                total: Size::new(total_w, total_h),
                zoom,
            }
        }
        ViewMode::TwoPage => {
            let rows: Vec<(usize, Option<usize>)> = (0..sizes.len())
                .step_by(2)
                .map(|i| (i, (i + 1 < sizes.len()).then_some(i + 1)))
                .collect();
            let row_w = |(l, r): (usize, Option<usize>)| {
                sizes[l].w * zoom + r.map_or(0.0, |r| gap + sizes[r].w * zoom)
            };
            let max_w = rows.iter().map(|&r| row_w(r)).fold(0.0, f32::max);
            let total_w = (max_w + margin * 2.0).max(viewport_w);
            let mut y = margin;
            for &(l, r) in &rows {
                let w = row_w((l, r));
                let h = sizes[l].h.max(r.map_or(0.0, |r| sizes[r].h)) * zoom;
                let mut x = (total_w - w) * 0.5;
                for p in std::iter::once(l).chain(r) {
                    let s = sizes[p].scaled(zoom);
                    let py = y + (h - s.h) * 0.5;
                    slots.push(PageSlot {
                        page: p,
                        rect: Rect::from_xywh(x, py, s.w, s.h),
                    });
                    x += s.w + gap;
                }
                y += h + gap;
            }
            let total_h = if slots.is_empty() {
                margin * 2.0
            } else {
                y - gap + margin
            };
            Layout {
                slots,
                total: Size::new(total_w, total_h),
                zoom,
            }
        }
    }
}

impl Layout {
    /// Slots that intersect the vertical band `[top, bottom]`.
    pub fn visible(&self, top: f32, bottom: f32) -> impl Iterator<Item = &PageSlot> {
        // Slots are ordered by y, so start the scan with a binary search.
        let start = self.slots.partition_point(|s| s.rect.max.y < top);
        self.slots[start..]
            .iter()
            .take_while(move |s| s.rect.min.y <= bottom)
    }

    pub fn slot(&self, page: usize) -> Option<&PageSlot> {
        self.slots.iter().find(|s| s.page == page)
    }

    /// The page considered "current" for a viewport spanning `[top, bottom]`:
    /// the one covering most of the viewport.
    pub fn current_page(&self, top: f32, bottom: f32) -> Option<usize> {
        self.visible(top, bottom)
            .max_by(|a, b| {
                let cover = |s: &PageSlot| s.rect.max.y.min(bottom) - s.rect.min.y.max(top);
                cover(a).total_cmp(&cover(b)).then(b.page.cmp(&a.page))
            })
            .map(|s| s.page)
    }

    /// Page under a point in layout space, with the point converted to page
    /// view space (points, unzoomed).
    pub fn hit_test(&self, p: Point) -> Option<(usize, Point)> {
        self.slots.iter().find(|s| s.rect.contains(p)).map(|s| {
            let local = Point::new(
                (p.x - s.rect.min.x) / self.zoom,
                (p.y - s.rect.min.y) / self.zoom,
            );
            (s.page, local)
        })
    }

    /// Converts a page view-space rectangle to layout space.
    pub fn page_to_layout(&self, page: usize, r: Rect) -> Option<Rect> {
        self.slot(page)
            .map(|s| r.scale(self.zoom).translate(s.rect.min.x, s.rect.min.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter() -> Size {
        Size::new(612.0, 792.0)
    }

    #[test]
    fn fit_width_uses_available_width() {
        let z = resolve_zoom(
            ZoomMode::FitWidth,
            ViewMode::Continuous,
            letter(),
            Size::new(644.0, 500.0),
            Spacing::default(),
        );
        assert!((z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn fit_page_respects_height() {
        let z = resolve_zoom(
            ZoomMode::FitPage,
            ViewMode::Continuous,
            letter(),
            Size::new(2000.0, 824.0),
            Spacing::default(),
        );
        assert!((z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn zoom_steps_and_clamp() {
        assert_eq!(step_zoom(1.0, true), 1.1);
        assert_eq!(step_zoom(1.0, false), 0.9);
        assert_eq!(step_zoom(16.0, true), MAX_ZOOM);
        assert_eq!(step_zoom(0.1, false), MIN_ZOOM);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
    }

    #[test]
    fn continuous_layout_stacks_pages() {
        let sizes = vec![letter(); 3];
        let l = compute_layout(
            &sizes,
            ViewMode::Continuous,
            1.0,
            100.0,
            0,
            Spacing::default(),
        );
        assert_eq!(l.slots.len(), 3);
        assert_eq!(l.slots[1].rect.min.y, 16.0 + 792.0 + 12.0);
        assert_eq!(l.total.h, 16.0 * 2.0 + 792.0 * 3.0 + 12.0 * 2.0);
        let vis: Vec<_> = l.visible(800.0, 900.0).map(|s| s.page).collect();
        assert_eq!(vis, vec![0, 1]);
        assert_eq!(l.current_page(820.0, 1600.0), Some(1));
    }

    #[test]
    fn two_page_layout_pairs_pages() {
        let sizes = vec![letter(); 3];
        let l = compute_layout(&sizes, ViewMode::TwoPage, 1.0, 100.0, 0, Spacing::default());
        assert_eq!(l.slots.len(), 3);
        assert_eq!(l.slots[0].rect.min.y, l.slots[1].rect.min.y);
        assert!(l.slots[1].rect.min.x > l.slots[0].rect.max.x);
        assert!(l.slots[2].rect.min.y > l.slots[0].rect.max.y);
    }

    #[test]
    fn single_page_layout_has_one_slot() {
        let sizes = vec![letter(); 5];
        let l = compute_layout(
            &sizes,
            ViewMode::SinglePage,
            1.0,
            100.0,
            3,
            Spacing::default(),
        );
        assert_eq!(l.slots.len(), 1);
        assert_eq!(l.slots[0].page, 3);
    }

    #[test]
    fn hit_test_maps_to_page_space() {
        let sizes = vec![letter(); 2];
        let l = compute_layout(
            &sizes,
            ViewMode::Continuous,
            2.0,
            100.0,
            0,
            Spacing::default(),
        );
        let s = l.slots[0].rect;
        let (page, p) = l
            .hit_test(Point::new(s.min.x + 20.0, s.min.y + 40.0))
            .expect("hit");
        assert_eq!(page, 0);
        assert_eq!(p, Point::new(10.0, 20.0));
    }
}
