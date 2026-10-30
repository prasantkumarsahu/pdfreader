//! PDFium-backed engine for pdfreader.
//!
//! PDFium is not thread-safe, so a single worker thread owns the library and
//! every open document. The UI talks to it with [`Request`]s and receives
//! [`Event`]s; nothing PDFium-specific leaks across this boundary.

mod convert;
mod create;
mod edit;
mod extract;
mod lopdf_ops;
mod worker;
mod xform;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};
use pdf_core::{
    AnnotationInfo, CreateSpec, DocId, DocInfo, EditOp, PageDetail, PdfError, SearchHit,
    SearchOptions, TextLine,
};
use pdfium_render::prelude::*;

/// Post-processing applied to rendered pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RenderMode {
    #[default]
    Normal,
    Night,
    Sepia,
}

/// A rendered bitmap, RGBA8, row-major, no padding.
#[derive(Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RgbaImage({}x{})", self.width, self.height)
    }
}

#[derive(Debug)]
pub enum Request {
    Open {
        id: DocId,
        path: PathBuf,
        password: Option<String>,
    },
    /// Build a new, unsaved document in memory.
    Create {
        id: DocId,
        spec: CreateSpec,
    },
    Close {
        id: DocId,
    },
    /// Re-read the file from disk (e.g. after an external change).
    Reload {
        id: DocId,
    },
    Render {
        id: DocId,
        page: usize,
        scale: f32,
        mode: RenderMode,
        revision: u64,
    },
    Thumbnail {
        id: DocId,
        page: usize,
        width: u32,
        mode: RenderMode,
        revision: u64,
    },
    Detail {
        id: DocId,
        page: usize,
        revision: u64,
    },
    /// List user annotations on every page (for the annotations panel).
    Annotations {
        id: DocId,
    },
    Search {
        id: DocId,
        query: String,
        options: SearchOptions,
        generation: u64,
    },
    CancelSearch {
        id: DocId,
    },
    /// Read every page's text lines for automatic contents, in the background.
    AnalyzeContents {
        id: DocId,
        generation: u64,
    },
    Edit {
        id: DocId,
        op: EditOp,
    },
    Undo {
        id: DocId,
    },
    Redo {
        id: DocId,
    },
    /// Save to `path`, or to the original file when `None`.
    Save {
        id: DocId,
        path: Option<PathBuf>,
    },
    /// Write the given pages to a new PDF.
    ExtractPages {
        id: DocId,
        pages: Vec<usize>,
        dest: PathBuf,
    },
    /// Write each range to its own file: `dest_dir/<stem>-<n>.pdf`.
    Split {
        id: DocId,
        ranges: Vec<(usize, usize)>,
        dest_dir: PathBuf,
    },
    ExportPng {
        id: DocId,
        page: usize,
        scale: f32,
        dest: PathBuf,
    },
    /// Merge several files into a new PDF at `dest`.
    Merge {
        sources: Vec<PathBuf>,
        dest: PathBuf,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum Event {
    Opened {
        id: DocId,
        info: DocInfo,
        revision: u64,
    },
    OpenFailed {
        id: DocId,
        error: PdfError,
    },
    Rendered {
        id: DocId,
        page: usize,
        scale: f32,
        mode: RenderMode,
        revision: u64,
        image: RgbaImage,
    },
    Thumbnail {
        id: DocId,
        page: usize,
        revision: u64,
        image: RgbaImage,
    },
    Detail {
        id: DocId,
        page: usize,
        revision: u64,
        detail: Arc<PageDetail>,
    },
    Annotations {
        id: DocId,
        revision: u64,
        list: Vec<AnnotationInfo>,
    },
    SearchProgress {
        id: DocId,
        generation: u64,
        hits: Vec<SearchHit>,
        searched: usize,
        total: usize,
        done: bool,
    },
    /// Text lines of the next batch of pages for automatic contents.
    ContentsProgress {
        id: DocId,
        generation: u64,
        lines: Vec<TextLine>,
        analyzed: usize,
        total: usize,
        done: bool,
    },
    /// The document changed (edit, undo, redo, reload).
    Changed {
        id: DocId,
        info: DocInfo,
        revision: u64,
        state: EditState,
        structure_changed: bool,
    },
    Saved {
        id: DocId,
        path: PathBuf,
    },
    TaskDone {
        message: String,
    },
    Failed {
        id: Option<DocId>,
        error: PdfError,
    },
}

/// Undo/redo/dirty status reported after every change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditState {
    pub dirty: bool,
    pub undo: Option<&'static str>,
    pub redo: Option<&'static str>,
}

/// Handle to the engine thread.
pub struct Engine {
    tx: Sender<Request>,
    rx: Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Binds PDFium and starts the worker. `wake` is called after every event
    /// is queued (used to request a UI repaint).
    pub fn start(
        library: Option<&Path>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, PdfError> {
        let pdfium = bind(library)?;
        let (tx, req_rx) = unbounded();
        let (ev_tx, rx) = unbounded();
        let thread = std::thread::Builder::new()
            .name("pdf-engine".into())
            .spawn(move || worker::run(pdfium, req_rx, ev_tx, Box::new(wake)))
            .map_err(|e| PdfError::EngineUnavailable(e.to_string()))?;
        Ok(Self {
            tx,
            rx,
            thread: Some(thread),
        })
    }

    pub fn send(&self, req: Request) {
        // The worker only stops on shutdown, so a send error means we are exiting.
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Request::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Locates and binds the PDFium shared library.
///
/// Search order: explicit path, next to the executable, `vendor/pdfium` in a
/// development checkout, then the system library path.
fn bind(explicit: Option<&Path>) -> Result<&'static Pdfium, PdfError> {
    static PDFIUM: std::sync::OnceLock<&'static Pdfium> = std::sync::OnceLock::new();
    if let Some(p) = PDFIUM.get() {
        return Ok(p);
    }
    let pdfium = bind_uncached(explicit)?;
    Ok(PDFIUM.get_or_init(|| pdfium))
}

fn bind_uncached(explicit: Option<&Path>) -> Result<&'static Pdfium, PdfError> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = explicit {
        candidates.push(p.to_path_buf());
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        candidates.push(Pdfium::pdfium_platform_library_name_at_path(&dir));
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium");
    candidates.push(Pdfium::pdfium_platform_library_name_at_path(
        &dev.join("bin"),
    ));
    candidates.push(Pdfium::pdfium_platform_library_name_at_path(
        &dev.join("lib"),
    ));

    let mut last_err = String::from("PDFium library not found");
    for path in candidates.iter().filter(|p| p.exists()) {
        match Pdfium::bind_to_library(path) {
            Ok(bindings) => {
                tracing::info!(path = %path.display(), "bound PDFium");
                return Ok(Box::leak(Box::new(Pdfium::new(bindings))));
            }
            Err(e) => last_err = format!("{}: {e}", path.display()),
        }
    }
    match Pdfium::bind_to_system_library() {
        Ok(bindings) => Ok(Box::leak(Box::new(Pdfium::new(bindings)))),
        Err(_) => Err(PdfError::EngineUnavailable(last_err)),
    }
}

/// The process-wide PDFium instance, for tools and tests that need direct
/// access. Must only be used from one thread at a time alongside [`Engine`].
#[doc(hidden)]
pub fn shared_pdfium() -> Result<&'static Pdfium, PdfError> {
    bind(None)
}

/// Opens a document synchronously on the calling thread. Intended for tests
/// and command-line tools; the GUI uses [`Engine`].
pub fn open_blocking(path: &Path, password: Option<&str>) -> Result<DocInfo, PdfError> {
    let pdfium = bind(None)?;
    let bytes = std::fs::read(path).map_err(|e| PdfError::Io(e.to_string()))?;
    let len = bytes.len() as u64;
    let doc = pdfium
        .load_pdf_from_byte_vec(bytes, password)
        .map_err(convert::map_err)?;
    let mut info = extract::doc_info(&doc);
    info.file_size = len;
    Ok(info)
}

/// Opens a document synchronously and returns its info with the text lines
/// of every page. Intended for command-line tools such as `xtask train-toc`.
pub fn text_lines_blocking(
    path: &Path,
    password: Option<&str>,
) -> Result<(DocInfo, Vec<TextLine>), PdfError> {
    let pdfium = bind(None)?;
    let bytes = std::fs::read(path).map_err(|e| PdfError::Io(e.to_string()))?;
    let doc = pdfium
        .load_pdf_from_byte_vec(bytes, password)
        .map_err(convert::map_err)?;
    let info = extract::doc_info(&doc);
    let lines = (0..info.page_count())
        .flat_map(|p| extract::page_lines(&doc, p))
        .collect();
    Ok((info, lines))
}
