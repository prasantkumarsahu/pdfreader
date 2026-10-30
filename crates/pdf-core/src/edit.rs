//! Edit operations and undo/redo history.
//!
//! Every modification of a document is expressed as an [`EditOp`]. The engine
//! applies ops; the history stores opaque snapshots taken *before* each op, so
//! undo restores the exact previous state regardless of how complex the op was.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::geom::{Color, Point, Rect, Rotation, Size};
use crate::model::OutlineNode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MarkupKind {
    Highlight,
    Underline,
    StrikeOut,
    Squiggly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Line,
    Arrow,
}

/// The 14 standard PDF fonts that need no embedding (subset offered in UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StdFont {
    #[default]
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    TimesRoman,
    TimesBold,
    TimesItalic,
    Courier,
    CourierBold,
}

impl StdFont {
    pub const ALL: [StdFont; 8] = [
        StdFont::Helvetica,
        StdFont::HelveticaBold,
        StdFont::HelveticaOblique,
        StdFont::TimesRoman,
        StdFont::TimesBold,
        StdFont::TimesItalic,
        StdFont::Courier,
        StdFont::CourierBold,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StdFont::Helvetica => "Helvetica",
            StdFont::HelveticaBold => "Helvetica Bold",
            StdFont::HelveticaOblique => "Helvetica Oblique",
            StdFont::TimesRoman => "Times Roman",
            StdFont::TimesBold => "Times Bold",
            StdFont::TimesItalic => "Times Italic",
            StdFont::Courier => "Courier",
            StdFont::CourierBold => "Courier Bold",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font: StdFont,
    pub size: f32,
    pub color: Color,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font: StdFont::Helvetica,
            size: 12.0,
            color: Color::BLACK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StampPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

/// All coordinates are page view space (see [`crate::geom`]).
#[derive(Debug, Clone, PartialEq)]
pub enum EditOp {
    // ---- annotations ----
    AddMarkup {
        page: usize,
        kind: MarkupKind,
        rects: Vec<Rect>,
        color: Color,
        note: String,
    },
    AddNote {
        page: usize,
        at: Point,
        text: String,
        color: Color,
    },
    AddFreeText {
        page: usize,
        rect: Rect,
        text: String,
        style: TextStyle,
    },
    AddInk {
        page: usize,
        strokes: Vec<Vec<Point>>,
        color: Color,
        width: f32,
    },
    AddShape {
        page: usize,
        shape: ShapeKind,
        from: Point,
        to: Point,
        stroke: Color,
        width: f32,
        fill: Option<Color>,
    },
    UpdateAnnotation {
        page: usize,
        index: usize,
        contents: Option<String>,
        color: Option<Color>,
        rect: Option<Rect>,
    },
    DeleteAnnotation {
        page: usize,
        index: usize,
    },

    // ---- page content ----
    AddText {
        page: usize,
        at: Point,
        text: String,
        style: TextStyle,
    },
    EditTextObject {
        page: usize,
        index: usize,
        text: String,
        style: Option<TextStyle>,
    },
    AddImage {
        page: usize,
        rect: Rect,
        image: Vec<u8>,
    },
    MoveObject {
        page: usize,
        index: usize,
        dx: f32,
        dy: f32,
    },
    DeleteObject {
        page: usize,
        index: usize,
    },
    Whiteout {
        page: usize,
        rect: Rect,
    },
    /// A drawn signature, strokes normalized to `0..=1` inside `rect`.
    AddSignature {
        page: usize,
        rect: Rect,
        strokes: Vec<Vec<Point>>,
        color: Color,
        width: f32,
    },

    // ---- pages ----
    RotatePages {
        pages: Vec<usize>,
        rotation: Rotation,
    },
    DeletePages {
        pages: Vec<usize>,
    },
    InsertBlankPage {
        at: usize,
        size: Size,
    },
    InsertFromFile {
        at: usize,
        path: PathBuf,
        password: Option<String>,
    },
    DuplicatePage {
        page: usize,
    },
    MovePage {
        from: usize,
        to: usize,
    },

    // ---- forms ----
    SetFieldText {
        page: usize,
        annot_index: usize,
        value: String,
    },
    SetFieldChecked {
        page: usize,
        annot_index: usize,
        checked: bool,
    },
    FlattenAll,

    // ---- document tools ----
    Watermark {
        text: String,
        size: f32,
        color: Color,
        angle_deg: f32,
    },
    PageNumbers {
        format: String,
        position: StampPosition,
        size: f32,
        color: Color,
    },
    Redact {
        page: usize,
        rects: Vec<Rect>,
    },
    SetMetadata {
        entries: Vec<(String, String)>,
    },
    /// Replaces the document outline (bookmarks); empty removes it.
    SetOutline {
        outline: Vec<OutlineNode>,
    },
}

impl EditOp {
    /// Short human-readable description for undo/redo menus.
    pub fn label(&self) -> &'static str {
        match self {
            EditOp::AddMarkup {
                kind: MarkupKind::Highlight,
                ..
            } => "Highlight",
            EditOp::AddMarkup {
                kind: MarkupKind::Underline,
                ..
            } => "Underline",
            EditOp::AddMarkup {
                kind: MarkupKind::StrikeOut,
                ..
            } => "Strikeout",
            EditOp::AddMarkup {
                kind: MarkupKind::Squiggly,
                ..
            } => "Squiggly underline",
            EditOp::AddNote { .. } => "Add note",
            EditOp::AddFreeText { .. } => "Add text box",
            EditOp::AddInk { .. } => "Draw",
            EditOp::AddShape { .. } => "Add shape",
            EditOp::UpdateAnnotation { .. } => "Edit annotation",
            EditOp::DeleteAnnotation { .. } => "Delete annotation",
            EditOp::AddText { .. } => "Add text",
            EditOp::EditTextObject { .. } => "Edit text",
            EditOp::AddImage { .. } => "Add image",
            EditOp::MoveObject { .. } => "Move object",
            EditOp::DeleteObject { .. } => "Delete object",
            EditOp::Whiteout { .. } => "Whiteout",
            EditOp::AddSignature { .. } => "Add signature",
            EditOp::RotatePages { .. } => "Rotate pages",
            EditOp::DeletePages { .. } => "Delete pages",
            EditOp::InsertBlankPage { .. } => "Insert blank page",
            EditOp::InsertFromFile { .. } => "Insert pages",
            EditOp::DuplicatePage { .. } => "Duplicate page",
            EditOp::MovePage { .. } => "Move page",
            EditOp::SetFieldText { .. } | EditOp::SetFieldChecked { .. } => "Fill form field",
            EditOp::FlattenAll => "Flatten",
            EditOp::Watermark { .. } => "Watermark",
            EditOp::PageNumbers { .. } => "Page numbers",
            EditOp::Redact { .. } => "Redact",
            EditOp::SetMetadata { .. } => "Edit properties",
            EditOp::SetOutline { .. } => "Set bookmarks",
        }
    }

    /// Whether the op can change page count, order or sizes (UI must reload layout).
    pub fn changes_structure(&self) -> bool {
        matches!(
            self,
            EditOp::RotatePages { .. }
                | EditOp::DeletePages { .. }
                | EditOp::InsertBlankPage { .. }
                | EditOp::InsertFromFile { .. }
                | EditOp::DuplicatePage { .. }
                | EditOp::MovePage { .. }
        )
    }

    /// Pages whose rendering changes, `None` meaning potentially all pages.
    pub fn affected_pages(&self) -> Option<Vec<usize>> {
        use EditOp::*;
        match self {
            AddMarkup { page, .. }
            | AddNote { page, .. }
            | AddFreeText { page, .. }
            | AddInk { page, .. }
            | AddShape { page, .. }
            | UpdateAnnotation { page, .. }
            | DeleteAnnotation { page, .. }
            | AddText { page, .. }
            | EditTextObject { page, .. }
            | AddImage { page, .. }
            | MoveObject { page, .. }
            | DeleteObject { page, .. }
            | Whiteout { page, .. }
            | AddSignature { page, .. }
            | SetFieldText { page, .. }
            | SetFieldChecked { page, .. }
            | Redact { page, .. } => Some(vec![*page]),
            SetMetadata { .. } | SetOutline { .. } => Some(vec![]),
            _ => None,
        }
    }
}

/// Undo/redo stacks of snapshots taken before each edit.
#[derive(Debug, Clone)]
pub struct History<S> {
    undo: Vec<(S, &'static str)>,
    redo: Vec<(S, &'static str)>,
    limit: usize,
}

impl<S> History<S> {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// Records the state *before* an edit labelled `label`. Clears redo.
    pub fn record(&mut self, before: S, label: &'static str) {
        self.redo.clear();
        self.undo.push((before, label));
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    /// Pops the state to restore for undo, pushing `current` on the redo stack.
    pub fn undo(&mut self, current: S) -> Option<S> {
        let (prev, label) = self.undo.pop()?;
        self.redo.push((current, label));
        Some(prev)
    }

    pub fn redo(&mut self, current: S) -> Option<S> {
        let (next, label) = self.redo.pop()?;
        self.undo.push((current, label));
        Some(next)
    }

    /// Drops the most recent record (e.g. when the edit it guarded failed) and
    /// returns its snapshot.
    pub fn take_last(&mut self) -> Option<S> {
        self.undo.pop().map(|(s, _)| s)
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(|(_, l)| *l)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|(_, l)| *l)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::new(10);
        let mut state = 0;
        for label in ["a", "b", "c"] {
            h.record(state, label);
            state += 1;
        }
        assert_eq!(state, 3);
        state = h.undo(state).expect("undo");
        assert_eq!(state, 2);
        assert_eq!(h.redo_label(), Some("c"));
        state = h.undo(state).expect("undo");
        assert_eq!(state, 1);
        state = h.redo(state).expect("redo");
        assert_eq!(state, 2);
        h.record(state, "d");
        assert!(!h.can_redo());
        assert_eq!(h.undo_label(), Some("d"));
    }

    #[test]
    fn history_respects_limit() {
        let mut h = History::new(2);
        h.record(1, "a");
        h.record(2, "b");
        h.record(3, "c");
        assert_eq!(h.undo(4), Some(3));
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), None);
    }

    #[test]
    fn structural_ops_are_flagged() {
        assert!(EditOp::DeletePages { pages: vec![0] }.changes_structure());
        assert!(!EditOp::DeleteAnnotation { page: 0, index: 0 }.changes_structure());
        assert_eq!(
            EditOp::Whiteout {
                page: 2,
                rect: Rect::default()
            }
            .affected_pages(),
            Some(vec![2])
        );
    }
}
