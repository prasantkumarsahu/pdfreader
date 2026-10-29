//! Interactive tools for viewing, annotating and editing.

use crate::ui::icons;
use egui::Key;
use pdf_core::{MarkupKind, ShapeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tool {
    /// Select text, follow links, fill forms, select annotations.
    #[default]
    Select,
    /// Drag to pan.
    Hand,
    Highlight,
    Underline,
    StrikeOut,
    Squiggly,
    Note,
    TextBox,
    Ink,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    /// Add new text to the page content.
    AddText,
    /// Select, move, delete and edit existing page objects.
    EditContent,
    Image,
    Whiteout,
    Redact,
    Signature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolGroup {
    Navigate,
    Annotate,
    Edit,
}

impl Tool {
    pub const ALL: [Tool; 19] = [
        Tool::Select,
        Tool::Hand,
        Tool::Highlight,
        Tool::Underline,
        Tool::StrikeOut,
        Tool::Squiggly,
        Tool::Note,
        Tool::TextBox,
        Tool::Ink,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::AddText,
        Tool::EditContent,
        Tool::Image,
        Tool::Whiteout,
        Tool::Redact,
        Tool::Signature,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Hand => "Hand",
            Tool::Highlight => "Highlight",
            Tool::Underline => "Underline",
            Tool::StrikeOut => "Strikethrough",
            Tool::Squiggly => "Squiggly",
            Tool::Note => "Sticky note",
            Tool::TextBox => "Text box",
            Tool::Ink => "Draw",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::AddText => "Add text",
            Tool::EditContent => "Edit content",
            Tool::Image => "Add image",
            Tool::Whiteout => "Whiteout",
            Tool::Redact => "Redact",
            Tool::Signature => "Signature",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Select => icons::CURSOR,
            Tool::Hand => icons::HAND,
            Tool::Highlight => icons::HIGHLIGHTER,
            Tool::Underline => icons::TEXT_UNDERLINE,
            Tool::StrikeOut => icons::TEXT_STRIKETHROUGH,
            Tool::Squiggly => icons::WAVE_SINE,
            Tool::Note => icons::CHAT_TEXT,
            Tool::TextBox => icons::TEXTBOX,
            Tool::Ink => icons::PENCIL_SIMPLE,
            Tool::Rectangle => icons::RECTANGLE,
            Tool::Ellipse => icons::CIRCLE,
            Tool::Line => icons::LINE_SEGMENT,
            Tool::Arrow => icons::ARROW_UP_RIGHT,
            Tool::AddText => icons::TEXT_T,
            Tool::EditContent => icons::TEXT_AA,
            Tool::Image => icons::IMAGE,
            Tool::Whiteout => icons::ERASER,
            Tool::Redact => icons::EYE_SLASH,
            Tool::Signature => icons::SIGNATURE,
        }
    }

    pub fn group(self) -> ToolGroup {
        match self {
            Tool::Select | Tool::Hand => ToolGroup::Navigate,
            Tool::Highlight
            | Tool::Underline
            | Tool::StrikeOut
            | Tool::Squiggly
            | Tool::Note
            | Tool::TextBox
            | Tool::Ink
            | Tool::Rectangle
            | Tool::Ellipse
            | Tool::Line
            | Tool::Arrow => ToolGroup::Annotate,
            _ => ToolGroup::Edit,
        }
    }

    pub fn shortcut(self) -> Option<Key> {
        Some(match self {
            Tool::Select => Key::V,
            Tool::Hand => Key::H,
            Tool::Highlight => Key::L,
            Tool::Underline => Key::U,
            Tool::StrikeOut => Key::K,
            Tool::Note => Key::N,
            Tool::TextBox => Key::X,
            Tool::Ink => Key::P,
            Tool::Rectangle => Key::B,
            Tool::Ellipse => Key::E,
            Tool::Arrow => Key::A,
            Tool::AddText => Key::T,
            Tool::EditContent => Key::C,
            Tool::Image => Key::I,
            Tool::Whiteout => Key::W,
            Tool::Redact => Key::R,
            Tool::Signature => Key::S,
            Tool::Squiggly | Tool::Line => return None,
        })
    }

    pub fn markup(self) -> Option<MarkupKind> {
        match self {
            Tool::Highlight => Some(MarkupKind::Highlight),
            Tool::Underline => Some(MarkupKind::Underline),
            Tool::StrikeOut => Some(MarkupKind::StrikeOut),
            Tool::Squiggly => Some(MarkupKind::Squiggly),
            _ => None,
        }
    }

    pub fn shape(self) -> Option<ShapeKind> {
        match self {
            Tool::Rectangle => Some(ShapeKind::Rectangle),
            Tool::Ellipse => Some(ShapeKind::Ellipse),
            Tool::Line => Some(ShapeKind::Line),
            Tool::Arrow => Some(ShapeKind::Arrow),
            _ => None,
        }
    }

    /// Tools that select text by dragging.
    pub fn selects_text(self) -> bool {
        self == Tool::Select || self.markup().is_some()
    }

    /// Tools that define a rectangle by dragging.
    pub fn drags_rect(self) -> bool {
        matches!(
            self,
            Tool::TextBox | Tool::Image | Tool::Whiteout | Tool::Redact | Tool::Signature
        ) || self.shape().is_some()
    }

    pub fn cursor(self) -> egui::CursorIcon {
        match self {
            Tool::Select => egui::CursorIcon::Text,
            Tool::Hand => egui::CursorIcon::Grab,
            Tool::EditContent => egui::CursorIcon::Default,
            Tool::Note | Tool::AddText => egui::CursorIcon::Cell,
            t if t.markup().is_some() => egui::CursorIcon::Text,
            _ => egui::CursorIcon::Crosshair,
        }
    }
}
