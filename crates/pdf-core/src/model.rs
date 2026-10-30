//! Engine-agnostic document data passed from the engine to the UI.

use serde::{Deserialize, Serialize};

use crate::geom::{Color, Rect, Size};

/// Stable identifier of an open document for the lifetime of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DocId(pub u64);

#[derive(Debug, Clone, Default)]
pub struct DocInfo {
    pub page_sizes: Vec<Size>,
    pub page_labels: Vec<Option<String>>,
    pub outline: Vec<OutlineNode>,
    pub metadata: Vec<(String, String)>,
    pub pdf_version: String,
    pub has_form: bool,
    pub file_size: u64,
}

impl DocInfo {
    pub fn page_count(&self) -> usize {
        self.page_sizes.len()
    }

    pub fn title(&self) -> Option<&str> {
        self.metadata
            .iter()
            .find(|(k, v)| k == "Title" && !v.trim().is_empty())
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineNode {
    pub title: String,
    pub page: Option<usize>,
    pub children: Vec<OutlineNode>,
}

/// One line of page text with the typography needed to spot headings.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub page: usize,
    pub text: String,
    /// Box in view space (points, y down).
    pub rect: Rect,
    /// Most common font size on the line, in points.
    pub font_size: f32,
    /// Most of the line's characters are set in a bold font.
    pub bold: bool,
    /// Visible characters on the line.
    pub chars: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    Page(usize),
    Uri(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub target: LinkTarget,
}

/// One character of page text with its box in view space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub ch: char,
    pub rect: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct PageText {
    pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub page: usize,
    pub rects: Vec<Rect>,
    /// A short excerpt around the match for the results list.
    pub context: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnnotKind {
    Highlight,
    Underline,
    StrikeOut,
    Squiggly,
    Note,
    FreeText,
    Ink,
    Square,
    Circle,
    Line,
    Stamp,
    Link,
    Widget,
    Popup,
    Other,
}

impl AnnotKind {
    pub fn label(self) -> &'static str {
        match self {
            AnnotKind::Highlight => "Highlight",
            AnnotKind::Underline => "Underline",
            AnnotKind::StrikeOut => "Strikeout",
            AnnotKind::Squiggly => "Squiggly",
            AnnotKind::Note => "Note",
            AnnotKind::FreeText => "Text box",
            AnnotKind::Ink => "Ink",
            AnnotKind::Square => "Rectangle",
            AnnotKind::Circle => "Ellipse",
            AnnotKind::Line => "Line",
            AnnotKind::Stamp => "Stamp",
            AnnotKind::Link => "Link",
            AnnotKind::Widget => "Form field",
            AnnotKind::Popup => "Popup",
            AnnotKind::Other => "Annotation",
        }
    }

    /// Kinds the user manages in the annotations panel.
    pub fn is_user_markup(self) -> bool {
        !matches!(self, AnnotKind::Link | AnnotKind::Widget | AnnotKind::Popup)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationInfo {
    pub page: usize,
    pub index: usize,
    pub kind: AnnotKind,
    pub rect: Rect,
    pub contents: String,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Text,
    Image,
    Path,
    Other,
}

/// A content-stream object on a page (for content editing).
#[derive(Debug, Clone, PartialEq)]
pub struct PageObjectInfo {
    pub index: usize,
    pub kind: ObjectKind,
    pub rect: Rect,
    pub text: Option<String>,
    pub font_size: Option<f32>,
    pub font_name: Option<String>,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Checkbox,
    Radio,
    ComboBox,
    ListBox,
    PushButton,
    Signature,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormFieldInfo {
    pub page: usize,
    /// Annotation index of the widget on its page.
    pub annot_index: usize,
    pub name: String,
    pub kind: FieldKind,
    pub rect: Rect,
    pub value: String,
    pub checked: bool,
    pub options: Vec<String>,
}

/// Everything the UI needs to draw overlays for one page.
#[derive(Debug, Clone, Default)]
pub struct PageDetail {
    pub text: PageText,
    pub links: Vec<Link>,
    pub annotations: Vec<AnnotationInfo>,
    pub objects: Vec<PageObjectInfo>,
    pub fields: Vec<FormFieldInfo>,
}
