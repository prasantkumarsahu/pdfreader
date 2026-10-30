//! Per-tab document state held by the UI.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use egui::{TextureHandle, Vec2};
use pdf_core::layout::{Layout, ViewMode, ZoomMode};
use pdf_core::{
    DocId, DocInfo, OutlineNode, PageDetail, Point, Rect, SearchHit, SearchOptions, TextLine,
};
use pdf_engine_pdfium::{EditState, RenderMode};

pub struct PageTexture {
    pub texture: TextureHandle,
    pub scale: f32,
    pub revision: u64,
    pub mode: RenderMode,
}

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub options: SearchOptions,
    pub generation: u64,
    pub hits: Vec<SearchHit>,
    pub current: Option<usize>,
    pub searched: usize,
    pub total: usize,
    pub done: bool,
    pub visible: bool,
    pub focus_request: bool,
}

/// Automatic contents: text lines collected in the background, then
/// turned into chapters and sections.
#[derive(Default)]
pub struct ContentsState {
    pub generation: u64,
    /// Document revision the lines belong to; `None` until first analyzed.
    pub revision: Option<u64>,
    pub lines: Vec<TextLine>,
    pub analyzed: usize,
    pub total: usize,
    pub done: bool,
    /// Headings found by the layout model.
    pub result: Vec<OutlineNode>,
    /// Topic titles from the local AI, (page, title) in page order.
    pub topics: Vec<(usize, String)>,
    /// What the Contents tab shows: headings plus merged topics.
    pub view: Vec<OutlineNode>,
}

/// Prefix that marks AI-written topics in the Contents tab.
pub const TOPIC_MARK: &str = concat!("\u{E6A2}", " ");

impl ContentsState {
    pub fn refresh_view(&mut self) {
        self.view = if self.topics.is_empty() {
            self.result.clone()
        } else {
            let merged = pdf_core::toc::merge_topics(&self.topics);
            pdf_core::toc::with_topics(&self.result, &merged, TOPIC_MARK)
        };
    }

    /// The displayed contents without topic marks, for saving as bookmarks.
    pub fn outline(&self) -> Vec<OutlineNode> {
        pdf_core::toc::strip_mark(&self.view, TOPIC_MARK)
    }
}

/// Text selection on a single page (inclusive glyph range).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSelection {
    pub page: usize,
    pub range: (usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Selected {
    Annotation { page: usize, index: usize },
    Object { page: usize, index: usize },
}

/// An in-progress pointer gesture on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Gesture {
    Text {
        page: usize,
        anchor: Point,
    },
    Rect {
        page: usize,
        from: Point,
        to: Point,
    },
    Ink {
        page: usize,
        points: Vec<Point>,
    },
    MoveObject {
        page: usize,
        index: usize,
        start: Point,
        delta: Point,
    },
}

pub struct DocTab {
    pub id: DocId,
    /// `None` until a newly created document is saved.
    pub path: Option<PathBuf>,
    pub title: String,
    pub info: Option<DocInfo>,
    pub load_error: Option<String>,
    pub revision: u64,
    pub edit: EditState,
    pub modified_on_disk: Option<SystemTime>,

    // view
    pub zoom: ZoomMode,
    pub view: ViewMode,
    pub current_page: usize,
    pub scroll: Vec2,
    pub pending_scroll: Option<Vec2>,
    pub pending_page: Option<(usize, Option<Point>)>,
    pub zoom_anchor: Option<(usize, Point, Vec2)>,
    pub layout: Layout,
    pub viewport: egui::Rect,
    pub history: Vec<usize>,
    pub future: Vec<usize>,
    pub organize: bool,
    pub organize_selected: HashSet<usize>,

    // caches
    pub textures: HashMap<usize, PageTexture>,
    pub thumbnails: HashMap<usize, (TextureHandle, u64)>,
    pub details: HashMap<usize, (u64, Arc<PageDetail>)>,
    pub pending_render: HashMap<usize, (u64, f32, RenderMode)>,
    pub pending_thumb: HashSet<usize>,
    pub pending_detail: HashMap<usize, u64>,

    // interaction
    pub search: SearchState,
    pub contents: ContentsState,
    pub selection: Option<TextSelection>,
    pub selected: Option<Selected>,
    pub gesture: Option<Gesture>,
    pub redactions: Vec<(usize, Rect)>,
    pub editing_field: Option<(usize, usize, String)>,
}

impl DocTab {
    pub fn new(id: DocId, path: PathBuf, zoom: ZoomMode, view: ViewMode) -> Self {
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        let mut tab = Self::new_untitled(id, title, zoom, view);
        tab.modified_on_disk = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        tab.path = Some(path);
        tab
    }

    /// A document created in memory that has not been saved yet.
    pub fn new_untitled(id: DocId, title: String, zoom: ZoomMode, view: ViewMode) -> Self {
        Self {
            id,
            path: None,
            title,
            info: None,
            load_error: None,
            revision: 0,
            edit: EditState::default(),
            modified_on_disk: None,
            zoom,
            view,
            current_page: 0,
            scroll: Vec2::ZERO,
            pending_scroll: None,
            pending_page: None,
            zoom_anchor: None,
            layout: Layout::default(),
            viewport: egui::Rect::NOTHING,
            history: Vec::new(),
            future: Vec::new(),
            organize: false,
            organize_selected: HashSet::new(),
            textures: HashMap::new(),
            thumbnails: HashMap::new(),
            details: HashMap::new(),
            pending_render: HashMap::new(),
            pending_thumb: HashSet::new(),
            pending_detail: HashMap::new(),
            search: SearchState::default(),
            contents: ContentsState::default(),
            selection: None,
            selected: None,
            gesture: None,
            redactions: Vec::new(),
            editing_field: None,
        }
    }

    pub fn page_count(&self) -> usize {
        self.info.as_ref().map_or(0, DocInfo::page_count)
    }

    pub fn is_loaded(&self) -> bool {
        self.info.is_some()
    }

    pub fn detail(&self, page: usize) -> Option<&Arc<PageDetail>> {
        self.details.get(&page).map(|(_, d)| d)
    }

    /// Jump to a page, recording navigation history.
    pub fn go_to(&mut self, page: usize, at: Option<Point>) {
        let n = self.page_count();
        if n == 0 {
            return;
        }
        let page = page.min(n - 1);
        if page != self.current_page {
            self.history.push(self.current_page);
            if self.history.len() > 100 {
                self.history.remove(0);
            }
            self.future.clear();
        }
        self.pending_page = Some((page, at));
        self.current_page = page;
    }

    /// Scroll to a page without touching history (page up/down etc.).
    pub fn scroll_to_page(&mut self, page: usize) {
        let n = self.page_count();
        if n > 0 {
            self.current_page = page.min(n - 1);
            self.pending_page = Some((self.current_page, None));
        }
    }

    pub fn back(&mut self) {
        if let Some(p) = self.history.pop() {
            self.future.push(self.current_page);
            self.scroll_to_page(p);
        }
    }

    pub fn forward(&mut self) {
        if let Some(p) = self.future.pop() {
            self.history.push(self.current_page);
            self.scroll_to_page(p);
        }
    }

    /// Drops all cached renderings (after an edit or reading mode change).
    pub fn invalidate(&mut self, structure_changed: bool) {
        self.pending_render.clear();
        self.pending_detail.clear();
        self.pending_thumb.clear();
        if structure_changed {
            self.textures.clear();
            self.thumbnails.clear();
            self.details.clear();
            self.selection = None;
            self.selected = None;
        }
    }

    /// Full path for tooltips and properties, or a note for unsaved documents.
    pub fn location(&self) -> String {
        match &self.path {
            Some(p) => p.display().to_string(),
            None => "Not saved yet".into(),
        }
    }

    /// File name without extension, used to name exported files.
    pub fn stem(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => self.title.trim_end_matches(".pdf").to_string(),
        }
    }

    pub fn display_title(&self) -> String {
        if self.edit.dirty {
            format!("• {}", self.title)
        } else {
            self.title.clone()
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let detail = self.detail(sel.page)?;
        Some(pdf_core::text::text_of(&detail.text.glyphs, sel.range))
    }
}
