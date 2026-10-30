//! Every user action goes through [`Command`], so menus, toolbar buttons,
//! keyboard shortcuts and the command palette share one code path.

use egui::{Key, KeyboardShortcut, Modifiers};

use crate::tools::Tool;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Command {
    NewBlank,
    CreateFromFiles,
    CreateFromClipboard,
    Open,
    OpenRecent(usize),
    Save,
    SaveAs,
    CloseTab,
    NextTab,
    PrevTab,
    Reload,
    Print,
    Properties,
    ShowContents,
    SaveContentsAsBookmarks,
    #[cfg_attr(not(feature = "local-ai"), allow(dead_code))]
    AddTopicTitles,
    #[cfg_attr(not(feature = "local-ai"), allow(dead_code))]
    LocalAiModel,
    Quit,

    Undo,
    Redo,
    Copy,
    SelectAll,
    Find,
    FindNext,
    FindPrev,
    Escape,

    NextPage,
    PrevPage,
    FirstPage,
    LastPage,
    GoToPage,
    Back,
    Forward,

    ZoomIn,
    ZoomOut,
    ActualSize,
    FitWidth,
    FitPage,
    ViewContinuous,
    ViewSingle,
    ViewTwoPage,
    RotateCw,
    RotateCcw,
    ToggleSidebar,
    ToggleFullscreen,
    Presentation,
    ReadingNormal,
    ReadingNight,
    ReadingSepia,
    ToggleTheme,

    Tool(Tool),
    DeleteSelection,

    OrganizePages,
    InsertBlankPage,
    InsertFromFile,
    DeleteCurrentPage,
    DuplicateCurrentPage,
    ExtractPages,
    SplitDocument,
    MergeFiles,
    ExportPng,
    Watermark,
    PageNumbers,
    EditMetadata,
    FlattenForms,
    ApplyRedactions,

    CommandPalette,
    Shortcuts,
    About,
}

impl Command {
    pub fn label(self) -> String {
        use Command::*;
        match self {
            Open => "Open…".into(),
            OpenRecent(i) => format!("Open recent #{}", i + 1),
            Save => "Save".into(),
            SaveAs => "Save as…".into(),
            CloseTab => "Close tab".into(),
            NextTab => "Next tab".into(),
            PrevTab => "Previous tab".into(),
            Reload => "Reload from disk".into(),
            Print => "Print…".into(),
            Properties => "Document properties".into(),
            ShowContents => "Show automatic contents".into(),
            SaveContentsAsBookmarks => "Save automatic contents as bookmarks".into(),
            AddTopicTitles => "Add topic titles with local AI".into(),
            LocalAiModel => "Local AI model…".into(),
            Quit => "Quit".into(),
            Undo => "Undo".into(),
            Redo => "Redo".into(),
            Copy => "Copy".into(),
            SelectAll => "Select all text on page".into(),
            Find => "Find…".into(),
            FindNext => "Find next".into(),
            FindPrev => "Find previous".into(),
            Escape => "Cancel".into(),
            NextPage => "Next page".into(),
            PrevPage => "Previous page".into(),
            FirstPage => "First page".into(),
            LastPage => "Last page".into(),
            GoToPage => "Go to page…".into(),
            Back => "Back".into(),
            Forward => "Forward".into(),
            ZoomIn => "Zoom in".into(),
            ZoomOut => "Zoom out".into(),
            ActualSize => "Actual size".into(),
            FitWidth => "Fit width".into(),
            FitPage => "Fit page".into(),
            ViewContinuous => "Continuous scroll".into(),
            ViewSingle => "Single page".into(),
            ViewTwoPage => "Two-page spread".into(),
            RotateCw => "Rotate clockwise".into(),
            RotateCcw => "Rotate counter-clockwise".into(),
            ToggleSidebar => "Toggle sidebar".into(),
            ToggleFullscreen => "Toggle fullscreen".into(),
            Presentation => "Presentation mode".into(),
            ReadingNormal => "Reading mode: normal".into(),
            ReadingNight => "Reading mode: night".into(),
            ReadingSepia => "Reading mode: sepia".into(),
            ToggleTheme => "Toggle light/dark theme".into(),
            Tool(t) => format!("Tool: {}", t.label()),
            DeleteSelection => "Delete selected item".into(),
            OrganizePages => "Organize pages".into(),
            InsertBlankPage => "Insert blank page".into(),
            InsertFromFile => "Insert pages from file…".into(),
            DeleteCurrentPage => "Delete current page".into(),
            DuplicateCurrentPage => "Duplicate current page".into(),
            ExtractPages => "Extract pages…".into(),
            SplitDocument => "Split document…".into(),
            MergeFiles => "Merge PDF files…".into(),
            NewBlank => "New blank document…".into(),
            CreateFromFiles => "Create PDF from files…".into(),
            CreateFromClipboard => "Create PDF from clipboard".into(),
            ExportPng => "Export page as PNG…".into(),
            Watermark => "Add watermark…".into(),
            PageNumbers => "Add page numbers…".into(),
            EditMetadata => "Edit metadata…".into(),
            FlattenForms => "Flatten annotations and forms".into(),
            ApplyRedactions => "Apply redactions".into(),
            CommandPalette => "Command palette".into(),
            Shortcuts => "Keyboard shortcuts".into(),
            About => "About".into(),
        }
    }

    pub fn shortcut(self) -> Option<KeyboardShortcut> {
        use Command::*;
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let none = Modifiers::NONE;
        let k = |m, key| Some(KeyboardShortcut::new(m, key));
        match self {
            Open => k(cmd, Key::O),
            NewBlank => k(cmd, Key::N),
            CreateFromFiles => k(cmd_shift, Key::N),
            CreateFromClipboard => k(cmd | Modifiers::ALT, Key::V),
            Save => k(cmd, Key::S),
            SaveAs => k(cmd_shift, Key::S),
            CloseTab => k(cmd, Key::W),
            NextTab => k(cmd, Key::Tab),
            PrevTab => k(cmd_shift, Key::Tab),
            Reload => k(none, Key::F5),
            Print => k(cmd, Key::P),
            Properties => k(cmd, Key::D),
            Quit => k(cmd, Key::Q),
            Undo => k(cmd, Key::Z),
            Redo => k(cmd, Key::Y),
            Copy => k(cmd, Key::C),
            SelectAll => k(cmd, Key::A),
            Find => k(cmd, Key::F),
            FindNext => k(none, Key::F3),
            FindPrev => k(Modifiers::SHIFT, Key::F3),
            Escape => k(none, Key::Escape),
            NextPage => k(none, Key::PageDown),
            PrevPage => k(none, Key::PageUp),
            FirstPage => k(none, Key::Home),
            LastPage => k(none, Key::End),
            GoToPage => k(cmd, Key::G),
            Back => k(Modifiers::ALT, Key::ArrowLeft),
            Forward => k(Modifiers::ALT, Key::ArrowRight),
            ZoomIn => k(cmd, Key::Equals),
            ZoomOut => k(cmd, Key::Minus),
            ActualSize => k(cmd, Key::Num0),
            FitWidth => k(cmd, Key::Num1),
            FitPage => k(cmd, Key::Num2),
            RotateCw => k(cmd, Key::R),
            RotateCcw => k(cmd_shift, Key::R),
            ToggleSidebar => k(none, Key::F4),
            ToggleFullscreen => k(none, Key::F11),
            Presentation => k(none, Key::F12),
            DeleteSelection => k(none, Key::Delete),
            OrganizePages => k(cmd_shift, Key::O),
            CommandPalette => k(cmd_shift, Key::P),
            Shortcuts => k(none, Key::F1),
            Tool(t) => t
                .shortcut()
                .map(|key| KeyboardShortcut::new(Modifiers::ALT, key)),
            _ => None,
        }
    }

    /// Commands listed in the palette and shortcuts dialog.
    pub fn all() -> Vec<Command> {
        use Command::*;
        let mut v = vec![
            NewBlank,
            CreateFromFiles,
            CreateFromClipboard,
            Open,
            Save,
            SaveAs,
            CloseTab,
            NextTab,
            PrevTab,
            Reload,
            Print,
            Properties,
            ShowContents,
            SaveContentsAsBookmarks,
            #[cfg(feature = "local-ai")]
            AddTopicTitles,
            #[cfg(feature = "local-ai")]
            LocalAiModel,
            Undo,
            Redo,
            Copy,
            SelectAll,
            Find,
            FindNext,
            FindPrev,
            NextPage,
            PrevPage,
            FirstPage,
            LastPage,
            GoToPage,
            Back,
            Forward,
            ZoomIn,
            ZoomOut,
            ActualSize,
            FitWidth,
            FitPage,
            ViewContinuous,
            ViewSingle,
            ViewTwoPage,
            RotateCw,
            RotateCcw,
            ToggleSidebar,
            ToggleFullscreen,
            Presentation,
            ReadingNormal,
            ReadingNight,
            ReadingSepia,
            ToggleTheme,
            DeleteSelection,
            OrganizePages,
            InsertBlankPage,
            InsertFromFile,
            DeleteCurrentPage,
            DuplicateCurrentPage,
            ExtractPages,
            SplitDocument,
            MergeFiles,
            ExportPng,
            Watermark,
            PageNumbers,
            EditMetadata,
            FlattenForms,
            ApplyRedactions,
            Shortcuts,
            About,
            Quit,
        ];
        v.extend(crate::tools::Tool::ALL.iter().map(|&t| Tool(t)));
        v
    }

    /// Whether the command needs an open document.
    pub fn needs_document(self) -> bool {
        use Command::*;
        !matches!(
            self,
            Open | OpenRecent(_)
                | NewBlank
                | CreateFromFiles
                | CreateFromClipboard
                | LocalAiModel
                | Quit
                | NextTab
                | PrevTab
                | ToggleFullscreen
                | ToggleTheme
                | ReadingNormal
                | ReadingNight
                | ReadingSepia
                | ToggleSidebar
                | MergeFiles
                | CommandPalette
                | Shortcuts
                | About
                | Escape
        )
    }

    /// Single-key shortcuts that must not fire while typing in a text field.
    pub fn is_plain_key(self) -> bool {
        self.shortcut()
            .is_some_and(|s| s.modifiers.is_none() || s.modifiers == Modifiers::SHIFT)
            && !matches!(self, Command::Escape)
    }
}

pub fn shortcut_text(ctx: &egui::Context, c: Command) -> String {
    c.shortcut()
        .map(|s| ctx.format_shortcut(&s))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn shortcuts_are_unique() {
        let mut seen = HashSet::new();
        for c in Command::all() {
            if let Some(s) = c.shortcut() {
                assert!(
                    seen.insert((format!("{:?}", s.modifiers), s.logical_key)),
                    "duplicate shortcut for {c:?}"
                );
            }
        }
    }
}
