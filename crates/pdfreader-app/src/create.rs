//! Collecting sources for "Create PDF": files, clipboard and blank pages.

use std::path::Path;
use std::sync::Arc;

use pdf_core::{CreateSource, PaperStyle};

use crate::ui::icons;

/// Largest file accepted as a source.
const MAX_SOURCE_BYTES: u64 = 200 * 1024 * 1024;

pub const IMAGE_EXTENSIONS: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "jfif",
];
pub const TEXT_EXTENSIONS: [&str; 4] = ["txt", "md", "log", "csv"];

/// One row in the Create PDF dialog.
#[derive(Clone)]
pub struct SourceItem {
    pub label: String,
    pub icon: &'static str,
    pub source: CreateSource,
}

impl SourceItem {
    pub fn blank(count: usize, style: PaperStyle) -> Self {
        Self {
            label: blank_label(count, style),
            icon: icons::FILE,
            source: CreateSource::Blank { count, style },
        }
    }

    /// Refreshes the label after a blank source was edited.
    pub fn relabel(&mut self) {
        if let CreateSource::Blank { count, style } = self.source {
            self.label = blank_label(count, style);
        }
    }
}

fn blank_label(count: usize, style: PaperStyle) -> String {
    let pages = if count == 1 {
        "page".to_string()
    } else {
        "pages".to_string()
    };
    format!("{count} blank {pages} ({})", style.label().to_lowercase())
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether a dropped file should go to the Create dialog instead of opening.
pub fn is_creatable(path: &Path) -> bool {
    let ext = extension(path);
    IMAGE_EXTENSIONS.contains(&ext.as_str()) || TEXT_EXTENSIONS.contains(&ext.as_str())
}

/// Every extension the "Add files" dialog accepts.
pub fn all_extensions() -> Vec<&'static str> {
    let mut v = vec!["pdf"];
    v.extend(IMAGE_EXTENSIONS);
    v.extend(TEXT_EXTENSIONS);
    v
}

/// Reads a file into a source. PDFs are referenced by path and read by the engine.
pub fn source_from_file(path: &Path) -> Result<SourceItem, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if meta.len() > MAX_SOURCE_BYTES {
        return Err(format!("{name} is larger than 200 MB"));
    }
    let ext = extension(path);
    if ext == "pdf" {
        return Ok(SourceItem {
            label: name,
            icon: icons::FILE_PDF,
            source: CreateSource::Pdf {
                path: path.to_path_buf(),
                password: None,
            },
        });
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return Ok(SourceItem {
            label: name.clone(),
            icon: icons::FILE_IMAGE,
            source: CreateSource::Image {
                name,
                bytes: Arc::new(bytes),
            },
        });
    }
    if TEXT_EXTENSIONS.contains(&ext.as_str()) {
        let text = match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        };
        let text = text
            .strip_prefix('\u{feff}')
            .map(str::to_string)
            .unwrap_or(text);
        return Ok(SourceItem {
            label: name.clone(),
            icon: icons::FILE_TEXT,
            source: CreateSource::Text {
                name,
                text: Arc::new(text),
            },
        });
    }
    Err(format!("{name}: unsupported file type"))
}

/// Takes an image (preferred) or text from the system clipboard.
pub fn source_from_clipboard() -> Result<SourceItem, String> {
    let mut clip = arboard::Clipboard::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    if let Ok(img) = clip.get_image() {
        let w = img.width as u32;
        let h = img.height as u32;
        let rgba = image::RgbaImage::from_raw(w, h, img.bytes.into_owned())
            .ok_or("the clipboard image has an unexpected format")?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| format!("could not convert the clipboard image: {e}"))?;
        return Ok(SourceItem {
            label: format!("Clipboard image ({w} × {h})"),
            icon: icons::CLIPBOARD,
            source: CreateSource::Image {
                name: "Clipboard image".into(),
                bytes: Arc::new(png),
            },
        });
    }
    match clip.get_text() {
        Ok(text) if !text.trim().is_empty() => {
            let lines = text.lines().count();
            Ok(SourceItem {
                label: format!("Clipboard text ({lines} lines)"),
                icon: icons::CLIPBOARD_TEXT,
                source: CreateSource::Text {
                    name: "Clipboard".into(),
                    text: Arc::new(text),
                },
            })
        }
        _ => Err("The clipboard has no image or text".into()),
    }
}
