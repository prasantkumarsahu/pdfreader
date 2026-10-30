//! Icon glyphs from the bundled Phosphor icon font (MIT, phosphoricons.com).
//!
//! The font is registered as a fallback after the text font, so these
//! private-use codepoints can be mixed into ordinary labels.

pub const FONT: &[u8] = include_bytes!("../../../../assets/fonts/Phosphor.ttf");

pub fn add_to_fonts(fonts: &mut egui::FontDefinitions) {
    fonts
        .font_data
        .insert("phosphor".into(), egui::FontData::from_static(FONT).into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(keys) = fonts.families.get_mut(&family) {
            let at = keys.len().min(1);
            keys.insert(at, "phosphor".into());
        }
    }
}

pub const ARROW_CLOCKWISE: &str = "\u{E036}";
pub const ARROW_COUNTER_CLOCKWISE: &str = "\u{E038}";
pub const ARROW_DOWN: &str = "\u{E03E}";
pub const ARROW_LEFT: &str = "\u{E058}";
pub const ARROW_RIGHT: &str = "\u{E06C}";
pub const ARROW_UP: &str = "\u{E08E}";
pub const ARROW_UP_RIGHT: &str = "\u{E092}";
pub const ARROW_U_UP_LEFT: &str = "\u{E08A}";
pub const ARROW_U_UP_RIGHT: &str = "\u{E08C}";
pub const BOOKMARK_SIMPLE: &str = "\u{E0EA}";
pub const CARET_DOWN: &str = "\u{E136}";
pub const CARET_LEFT: &str = "\u{E138}";
pub const CARET_RIGHT: &str = "\u{E13A}";
pub const CARET_UP: &str = "\u{E13C}";
pub const CHAT_TEXT: &str = "\u{E17A}";
pub const CIRCLE: &str = "\u{E18A}";
pub const CLIPBOARD: &str = "\u{E196}";
pub const CLIPBOARD_TEXT: &str = "\u{E198}";
pub const COFFEE: &str = "\u{E1C2}";
pub const COLUMNS: &str = "\u{E546}";
pub const COMMAND: &str = "\u{E1C4}";
pub const CURSOR: &str = "\u{E1DC}";
pub const ERASER: &str = "\u{E21E}";
pub const EXPORT: &str = "\u{EAF0}";
pub const EYE_SLASH: &str = "\u{E224}";
pub const FILE: &str = "\u{E230}";
pub const FILE_IMAGE: &str = "\u{EA24}";
pub const FILE_PDF: &str = "\u{E702}";
pub const FILE_PLUS: &str = "\u{E236}";
pub const FILE_TEXT: &str = "\u{E23A}";
pub const FILES: &str = "\u{E710}";
pub const FLOPPY_DISK: &str = "\u{E248}";
pub const FOLDER_OPEN: &str = "\u{E256}";
pub const HAND: &str = "\u{E298}";
pub const HIGHLIGHTER: &str = "\u{EC76}";
pub const IMAGE: &str = "\u{E2CA}";
pub const LINE_SEGMENT: &str = "\u{E6D2}";
pub const LIST_BULLETS: &str = "\u{E2F2}";
pub const MAGNIFYING_GLASS: &str = "\u{E30C}";
pub const MAGNIFYING_GLASS_MINUS: &str = "\u{E30E}";
pub const MAGNIFYING_GLASS_PLUS: &str = "\u{E310}";
pub const MOON: &str = "\u{E330}";
pub const PENCIL_SIMPLE: &str = "\u{E3B4}";
pub const PLUS: &str = "\u{E3D4}";
pub const PRINTER: &str = "\u{E3DC}";
pub const PROJECTOR_SCREEN: &str = "\u{E658}";
pub const RECTANGLE: &str = "\u{E3F0}";
pub const ROWS: &str = "\u{E5A2}";
pub const SIDEBAR_SIMPLE: &str = "\u{EC24}";
pub const SIGNATURE: &str = "\u{EBAC}";
#[cfg_attr(not(feature = "local-ai"), allow(dead_code))]
pub const SPARKLE: &str = "\u{E6A2}";
pub const SQUARES_FOUR: &str = "\u{E464}";
pub const SUN: &str = "\u{E472}";
pub const TEXT_AA: &str = "\u{E6EE}";
pub const TEXT_STRIKETHROUGH: &str = "\u{E5C2}";
pub const TEXT_T: &str = "\u{E48A}";
pub const TEXT_UNDERLINE: &str = "\u{E5C4}";
pub const TEXTBOX: &str = "\u{EB0A}";
pub const TRASH: &str = "\u{E4A6}";
pub const TREE_STRUCTURE: &str = "\u{E67C}";
pub const WAVE_SINE: &str = "\u{EA9A}";
pub const X: &str = "\u{E4F6}";
