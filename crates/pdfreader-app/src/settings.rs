//! Persisted user settings and session state.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use pdf_core::layout::{ViewMode, ZoomMode};
use pdf_core::{Color, ImageFit, PageSetup, PaperStyle, TextStyle};
use serde::{Deserialize, Serialize};

pub const STORAGE_KEY: &str = "pdfreader.settings.v1";
const MAX_RECENT: usize = 15;
const MAX_REMEMBERED: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReadingMode {
    #[default]
    Normal,
    Night,
    Sepia,
}

impl ReadingMode {
    pub fn engine(self) -> pdf_engine_pdfium::RenderMode {
        match self {
            ReadingMode::Normal => pdf_engine_pdfium::RenderMode::Normal,
            ReadingMode::Night => pdf_engine_pdfium::RenderMode::Night,
            ReadingMode::Sepia => pdf_engine_pdfium::RenderMode::Sepia,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SidebarTab {
    #[default]
    Thumbnails,
    Outline,
    /// Chapters and topics detected automatically.
    Contents,
    Annotations,
    Search,
}

/// Where the user left off in a document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocMemory {
    pub path: PathBuf,
    pub page: usize,
    pub zoom: ZoomMode,
    pub view: ViewMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefaults {
    pub highlight: Color,
    pub ink: Color,
    pub ink_width: f32,
    pub shape_stroke: Color,
    pub shape_width: f32,
    pub shape_fill: Option<Color>,
    pub text: TextStyle,
    pub note: Color,
}

impl Default for ToolDefaults {
    fn default() -> Self {
        Self {
            highlight: Color::rgb(255, 226, 0),
            ink: Color::BLUE,
            ink_width: 2.0,
            shape_stroke: Color::RED,
            shape_width: 2.0,
            shape_fill: None,
            text: TextStyle::default(),
            note: Color::rgb(255, 196, 0),
        }
    }
}

/// Last choices in the Create PDF dialog.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateDefaults {
    pub setup: PageSetup,
    pub image_fit: ImageFit,
    pub style: PaperStyle,
    pub text_size: f32,
}

impl Default for CreateDefaults {
    fn default() -> Self {
        Self {
            setup: PageSetup::default(),
            image_fit: ImageFit::FitToPage,
            style: PaperStyle::Plain,
            text_size: 10.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub reading_mode: ReadingMode,
    pub show_sidebar: bool,
    pub sidebar_tab: SidebarTab,
    pub default_zoom: ZoomMode,
    pub default_view: ViewMode,
    pub restore_session: bool,
    pub smooth_zoom: bool,
    pub recent: VecDeque<PathBuf>,
    pub remembered: VecDeque<DocMemory>,
    pub session: Vec<PathBuf>,
    pub session_active: usize,
    pub tools: ToolDefaults,
    pub author_name: String,
    pub create: CreateDefaults,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            reading_mode: ReadingMode::Normal,
            show_sidebar: true,
            sidebar_tab: SidebarTab::Thumbnails,
            default_zoom: ZoomMode::FitWidth,
            default_view: ViewMode::Continuous,
            restore_session: true,
            smooth_zoom: true,
            recent: VecDeque::new(),
            remembered: VecDeque::new(),
            session: Vec::new(),
            session_active: 0,
            tools: ToolDefaults::default(),
            author_name: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_default(),
            create: CreateDefaults::default(),
        }
    }
}

impl Settings {
    pub fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.push_front(path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    pub fn remember(&mut self, mem: DocMemory) {
        self.remembered.retain(|m| m.path != mem.path);
        self.remembered.push_front(mem);
        self.remembered.truncate(MAX_REMEMBERED);
    }

    pub fn memory_for(&self, path: &Path) -> Option<&DocMemory> {
        self.remembered.iter().find(|m| m.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_are_unique_and_capped() {
        let mut s = Settings::default();
        for i in 0..20 {
            s.add_recent(Path::new(&format!("{i}.pdf")));
        }
        s.add_recent(Path::new("5.pdf"));
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], PathBuf::from("5.pdf"));
        assert_eq!(
            s.recent
                .iter()
                .filter(|p| p.as_path() == std::path::Path::new("5.pdf"))
                .count(),
            1
        );
    }
}
