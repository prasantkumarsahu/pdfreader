//! The engine thread: owns PDFium and all open documents.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use pdf_core::{CreateSpec, DocId, DocInfo, EditOp, History, PdfError, SearchOptions};
use pdfium_render::prelude::*;

use crate::convert::{bitmap_to_rgba, map_err};
use crate::edit::{self, Outcome};
use crate::lopdf_ops::{self, AnnotColors};
use crate::{EditState, Event, RenderMode, Request, extract};

/// Upper bound on a single rendered bitmap (pixels), to bound memory use.
const MAX_RENDER_PIXELS: f32 = 24_000_000.0;
/// Time slice given to an incremental search before checking for new requests.
const SEARCH_SLICE: Duration = Duration::from_millis(25);

type Doc = PdfDocument<'static>;
type Snapshot = (Vec<u8>, u64);

struct SearchJob {
    query: String,
    options: SearchOptions,
    generation: u64,
    next_page: usize,
}

struct ContentsJob {
    generation: u64,
    next_page: usize,
}

struct OpenDoc {
    doc: Doc,
    /// `None` for documents created in memory and not yet saved.
    path: Option<PathBuf>,
    password: Option<String>,
    file_size: u64,
    revision: u64,
    /// Identifies the current content; equal to `saved_state` when not dirty.
    state: u64,
    saved_state: u64,
    history: History<Snapshot>,
    search: Option<SearchJob>,
    contents: Option<ContentsJob>,
    /// Annotation colours for `state`, read with lopdf (see
    /// [`lopdf_ops::annotation_colors`]); `None` until a page needs them.
    annot_colors: Option<(u64, Arc<AnnotColors>)>,
}

impl OpenDoc {
    fn edit_state(&self) -> EditState {
        EditState {
            dirty: self.state != self.saved_state,
            undo: self.history.undo_label(),
            redo: self.history.redo_label(),
        }
    }

    fn info(&self) -> DocInfo {
        let mut info = extract::doc_info(&self.doc);
        info.file_size = self.file_size;
        info
    }
}

struct Worker {
    pdfium: &'static Pdfium,
    docs: HashMap<DocId, OpenDoc>,
    events: Sender<Event>,
    wake: Box<dyn Fn() + Send>,
    next_state: u64,
}

pub fn run(
    pdfium: &'static Pdfium,
    rx: Receiver<Request>,
    events: Sender<Event>,
    wake: Box<dyn Fn() + Send>,
) {
    let mut w = Worker {
        pdfium,
        docs: HashMap::new(),
        events,
        wake,
        next_state: 1,
    };
    let mut queue: VecDeque<Request> = VecDeque::new();
    loop {
        let searching = w
            .docs
            .values()
            .any(|d| d.search.is_some() || d.contents.is_some());
        if queue.is_empty() && !searching {
            match rx.recv() {
                Ok(r) => queue.push_back(r),
                Err(_) => break,
            }
        }
        while let Ok(r) = rx.try_recv() {
            queue.push_back(r);
        }
        if let Some(req) = next_request(&mut queue) {
            if matches!(req, Request::Shutdown) {
                break;
            }
            // A panic inside PDFium bindings must not take the whole app down.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.handle(req)));
            if result.is_err() {
                tracing::error!("engine request panicked");
                w.emit(Event::Failed {
                    id: None,
                    error: PdfError::Other("internal engine error".into()),
                });
            }
        } else if searching {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !w.search_step() {
                    w.contents_step();
                }
            }));
            if result.is_err() {
                tracing::error!("background job panicked");
                for d in w.docs.values_mut() {
                    d.search = None;
                    d.contents = None;
                }
            }
        }
    }
    w.docs.clear();
}

fn priority(r: &Request) -> u8 {
    match r {
        Request::Render { .. } => 1,
        Request::Detail { .. } => 2,
        Request::Thumbnail { .. } => 3,
        _ => 0,
    }
}

/// Control requests first (FIFO), then the most recent render (LIFO, so the
/// pages the user is looking at now win), then details, then thumbnails.
fn next_request(queue: &mut VecDeque<Request>) -> Option<Request> {
    if let Some(i) = queue.iter().position(|r| priority(r) == 0) {
        return queue.remove(i);
    }
    for p in 1..=3 {
        if let Some(i) = queue.iter().rposition(|r| priority(r) == p) {
            let req = queue.remove(i)?;
            // Drop older duplicates for the same page.
            let key = match &req {
                Request::Render { id, page, .. }
                | Request::Detail { id, page, .. }
                | Request::Thumbnail { id, page, .. } => Some((*id, *page)),
                _ => None,
            };
            if let Some(key) = key {
                queue.retain(|r| match r {
                    Request::Render { id, page, .. } if p == 1 => (*id, *page) != key,
                    Request::Detail { id, page, .. } if p == 2 => (*id, *page) != key,
                    Request::Thumbnail { id, page, .. } if p == 3 => (*id, *page) != key,
                    _ => true,
                });
            }
            return Some(req);
        }
    }
    None
}

impl Worker {
    fn emit(&self, e: Event) {
        if self.events.send(e).is_ok() {
            (self.wake)();
        }
    }

    fn fail(&self, id: Option<DocId>, error: PdfError) {
        tracing::warn!(?id, %error, "engine request failed");
        self.emit(Event::Failed { id, error });
    }

    fn new_state(&mut self) -> u64 {
        self.next_state += 1;
        self.next_state
    }

    fn handle(&mut self, req: Request) {
        match req {
            Request::Open { id, path, password } => self.open(id, path, password),
            Request::Create { id, spec } => self.create(id, &spec),
            Request::Close { id } => {
                self.docs.remove(&id);
            }
            Request::Reload { id } => self.reload(id),
            Request::Render {
                id,
                page,
                scale,
                mode,
                revision: _,
            } => self.render(id, page, scale, mode),
            Request::Thumbnail {
                id,
                page,
                width,
                mode,
                revision: _,
            } => self.thumbnail(id, page, width, mode),
            Request::Detail {
                id,
                page,
                revision: _,
            } => {
                let colors = self.annotation_colors(id, Some(page));
                let Some(d) = self.docs.get(&id) else { return };
                let revision = d.revision;
                match extract::page_detail(&d.doc, page, &colors) {
                    Ok(detail) => self.emit(Event::Detail {
                        id,
                        page,
                        revision,
                        detail: Arc::new(detail),
                    }),
                    Err(e) => tracing::debug!(%e, page, "page detail failed"),
                }
            }
            Request::Annotations { id } => {
                let colors = self.annotation_colors(id, None);
                let Some(d) = self.docs.get(&id) else { return };
                let list = extract::all_annotations(&d.doc, &colors);
                self.emit(Event::Annotations {
                    id,
                    revision: d.revision,
                    list,
                });
            }
            Request::Search {
                id,
                query,
                options,
                generation,
            } => {
                if let Some(d) = self.docs.get_mut(&id) {
                    d.search = (!query.is_empty()).then_some(SearchJob {
                        query,
                        options,
                        generation,
                        next_page: 0,
                    });
                }
            }
            Request::CancelSearch { id } => {
                if let Some(d) = self.docs.get_mut(&id) {
                    d.search = None;
                }
            }
            Request::AnalyzeContents { id, generation } => {
                if let Some(d) = self.docs.get_mut(&id) {
                    d.contents = Some(ContentsJob {
                        generation,
                        next_page: 0,
                    });
                }
            }
            Request::Edit { id, op } => self.edit(id, op),
            Request::Undo { id } => self.undo_redo(id, true),
            Request::Redo { id } => self.undo_redo(id, false),
            Request::Save { id, path } => self.save(id, path),
            Request::ExtractPages { id, pages, dest } => {
                let r = self.write_pages(id, &[pages], &dest);
                self.report(
                    Some(id),
                    r.map(|_| format!("Extracted pages to {}", dest.display())),
                );
            }
            Request::Split {
                id,
                ranges,
                dest_dir,
            } => {
                let r = self.split(id, &ranges, &dest_dir);
                self.report(
                    Some(id),
                    r.map(|n| format!("Split into {n} files in {}", dest_dir.display())),
                );
            }
            Request::ExportPng {
                id,
                page,
                scale,
                dest,
            } => {
                let r = self.export_png(id, page, scale, &dest);
                self.report(
                    Some(id),
                    r.map(|_| format!("Exported page {} to {}", page + 1, dest.display())),
                );
            }
            Request::Merge { sources, dest } => {
                let r = self.merge(&sources, &dest);
                self.report(
                    None,
                    r.map(|_| format!("Merged {} files into {}", sources.len(), dest.display())),
                );
            }
            Request::Shutdown => {}
        }
    }

    fn report(&self, id: Option<DocId>, r: Result<String, PdfError>) {
        match r {
            Ok(message) => self.emit(Event::TaskDone { message }),
            Err(e) => self.fail(id, e),
        }
    }

    fn load(&self, path: &Path, password: Option<&str>) -> Result<(Doc, u64), PdfError> {
        let bytes = std::fs::read(path).map_err(|e| PdfError::Io(e.to_string()))?;
        let len = bytes.len() as u64;
        let doc = self
            .pdfium
            .load_pdf_from_byte_vec(bytes, password)
            .map_err(|e| match map_err(e) {
                PdfError::PasswordRequired if password.is_some() => PdfError::WrongPassword,
                other => other,
            })?;
        Ok((doc, len))
    }

    fn open(&mut self, id: DocId, path: PathBuf, password: Option<String>) {
        match self.load(&path, password.as_deref()) {
            Ok((doc, file_size)) => {
                let history_limit = if file_size > 64 * 1024 * 1024 { 8 } else { 50 };
                let state = self.new_state();
                let d = OpenDoc {
                    doc,
                    path: Some(path),
                    password,
                    file_size,
                    revision: 1,
                    state,
                    saved_state: state,
                    history: History::new(history_limit),
                    search: None,
                    contents: None,
                    annot_colors: None,
                };
                let info = d.info();
                self.docs.insert(id, d);
                self.emit(Event::Opened {
                    id,
                    info,
                    revision: 1,
                });
            }
            Err(error) => self.emit(Event::OpenFailed { id, error }),
        }
    }

    fn create(&mut self, id: DocId, spec: &CreateSpec) {
        let built = crate::create::build(self.pdfium, spec, |path, password| {
            self.load(path, password).map(|(doc, _)| doc)
        });
        match built {
            Ok(doc) => {
                let state = self.new_state();
                let d = OpenDoc {
                    doc,
                    path: None,
                    password: None,
                    file_size: 0,
                    revision: 1,
                    state,
                    // Never saved, so the document starts dirty.
                    saved_state: 0,
                    history: History::new(50),
                    search: None,
                    contents: None,
                    annot_colors: None,
                };
                let info = d.info();
                self.docs.insert(id, d);
                self.emit(Event::Opened {
                    id,
                    info,
                    revision: 1,
                });
                self.changed(id, false);
            }
            Err(error) => self.emit(Event::OpenFailed { id, error }),
        }
    }

    fn reload(&mut self, id: DocId) {
        let Some(d) = self.docs.get(&id) else { return };
        let Some(path) = d.path.clone() else { return };
        match self.load(&path, d.password.as_deref()) {
            Ok((doc, size)) => {
                let state = self.new_state();
                let Some(d) = self.docs.get_mut(&id) else {
                    return;
                };
                d.doc = doc;
                d.file_size = size;
                d.history.clear();
                d.state = state;
                d.saved_state = state;
                self.changed(id, true);
            }
            Err(e) => self.fail(Some(id), e),
        }
    }

    fn changed(&mut self, id: DocId, structure_changed: bool) {
        let Some(d) = self.docs.get_mut(&id) else {
            return;
        };
        d.revision += 1;
        if d.search.is_some() || structure_changed {
            // Results may have moved; the UI re-issues searches on change.
            d.search = None;
        }
        // Page text may have changed; the UI re-analyzes on the new revision.
        d.contents = None;
        let ev = Event::Changed {
            id,
            info: d.info(),
            revision: d.revision,
            state: d.edit_state(),
            structure_changed,
        };
        self.emit(ev);
    }

    fn render(&self, id: DocId, page: usize, scale: f32, mode: RenderMode) {
        let Some(d) = self.docs.get(&id) else { return };
        let Ok(p) = d.doc.pages().get(page as PdfPageIndex) else {
            return;
        };
        let (w, h) = (p.width().value, p.height().value);
        let max_scale = (MAX_RENDER_PIXELS / (w * h).max(1.0)).sqrt();
        let scale = scale.min(max_scale).max(0.01);
        let cfg = PdfRenderConfig::new()
            .scale_page_by_factor(scale)
            .render_form_data(true)
            .render_annotations(true)
            .use_lcd_text_rendering(false);
        match p.render_with_config(&cfg) {
            Ok(bitmap) => {
                let image = bitmap_to_rgba(&bitmap, mode);
                self.emit(Event::Rendered {
                    id,
                    page,
                    scale,
                    mode,
                    revision: d.revision,
                    image,
                });
            }
            Err(e) => tracing::warn!(%e, page, "render failed"),
        }
    }

    fn thumbnail(&self, id: DocId, page: usize, width: u32, mode: RenderMode) {
        let Some(d) = self.docs.get(&id) else { return };
        let Ok(p) = d.doc.pages().get(page as PdfPageIndex) else {
            return;
        };
        let cfg = PdfRenderConfig::new()
            .set_target_width(width.max(16) as Pixels)
            .render_form_data(true)
            .render_annotations(true);
        if let Ok(bitmap) = p.render_with_config(&cfg) {
            let image = bitmap_to_rgba(&bitmap, mode);
            self.emit(Event::Thumbnail {
                id,
                page,
                revision: d.revision,
                image,
            });
        }
    }

    /// Annotation colours of the current content, parsed only when `page`
    /// (or any page, for `None`) has markup to show and then cached.
    fn annotation_colors(&mut self, id: DocId, page: Option<usize>) -> Arc<AnnotColors> {
        let Some(d) = self.docs.get_mut(&id) else {
            return Arc::default();
        };
        if let Some((state, colors)) = &d.annot_colors
            && *state == d.state
        {
            return colors.clone();
        }
        if !extract::has_markup(&d.doc, page) {
            return Arc::default();
        }
        let colors = d
            .doc
            .save_to_bytes()
            .map_err(map_err)
            .and_then(|bytes| lopdf_ops::annotation_colors(&bytes))
            .unwrap_or_else(|e| {
                tracing::debug!(%e, "annotation colours unavailable");
                AnnotColors::default()
            });
        let colors = Arc::new(colors);
        d.annot_colors = Some((d.state, colors.clone()));
        colors
    }

    /// Runs one slice of a pending search; false when there was none.
    fn search_step(&mut self) -> bool {
        let start = Instant::now();
        let mut out = Vec::new();
        for (id, d) in &mut self.docs {
            let Some(job) = &mut d.search else { continue };
            let total = d.doc.pages().len() as usize;
            let mut hits = Vec::new();
            while job.next_page < total && start.elapsed() < SEARCH_SLICE {
                hits.extend(extract::search_page(
                    &d.doc,
                    job.next_page,
                    &job.query,
                    job.options,
                ));
                job.next_page += 1;
            }
            let done = job.next_page >= total;
            out.push(Event::SearchProgress {
                id: *id,
                generation: job.generation,
                hits,
                searched: job.next_page,
                total,
                done,
            });
            if done {
                d.search = None;
            }
            break; // one document per slice keeps latency low
        }
        let ran = !out.is_empty();
        for e in out {
            self.emit(e);
        }
        ran
    }

    fn contents_step(&mut self) {
        let start = Instant::now();
        let mut out = None;
        for (id, d) in &mut self.docs {
            let Some(job) = &mut d.contents else { continue };
            let total = d.doc.pages().len() as usize;
            let mut lines = Vec::new();
            while job.next_page < total && start.elapsed() < SEARCH_SLICE {
                lines.extend(extract::page_lines(&d.doc, job.next_page));
                job.next_page += 1;
            }
            let done = job.next_page >= total;
            out = Some(Event::ContentsProgress {
                id: *id,
                generation: job.generation,
                lines,
                analyzed: job.next_page,
                total,
                done,
            });
            if done {
                d.contents = None;
            }
            break;
        }
        if let Some(e) = out {
            self.emit(e);
        }
    }

    fn snapshot(d: &OpenDoc) -> Result<Snapshot, PdfError> {
        Ok((d.doc.save_to_bytes().map_err(map_err)?, d.state))
    }

    fn restore(&self, d: &mut OpenDoc, snap: Snapshot) -> Result<(), PdfError> {
        d.doc = self
            .pdfium
            .load_pdf_from_byte_vec(snap.0, d.password.as_deref())
            .map_err(map_err)?;
        d.state = snap.1;
        Ok(())
    }

    fn edit(&mut self, id: DocId, op: EditOp) {
        let state = self.new_state();
        let pdfium = self.pdfium;
        let Some(d) = self.docs.get_mut(&id) else {
            return;
        };
        let snap = match Self::snapshot(d) {
            Ok(s) => s,
            Err(e) => return self.fail(Some(id), e),
        };
        d.history.record(snap, op.label());
        let ctx = edit::Ctx {
            pdfium,
            password: d.password.as_deref(),
        };
        let result = edit::apply(&ctx, &mut d.doc, &op);
        match result {
            Ok(outcome) => {
                if let Outcome::Replace(doc) = outcome {
                    d.doc = *doc;
                }
                d.state = state;
                self.changed(id, op.changes_structure());
            }
            Err(e) => {
                // Roll back any partial change.
                if let Some(snap) = d.history.take_last() {
                    let restored = pdfium.load_pdf_from_byte_vec(snap.0, d.password.as_deref());
                    if let Ok(doc) = restored {
                        d.doc = doc;
                    }
                }
                self.fail(Some(id), e);
                self.changed(id, true);
            }
        }
    }

    fn undo_redo(&mut self, id: DocId, undo: bool) {
        let Some(d) = self.docs.get_mut(&id) else {
            return;
        };
        let current = match Self::snapshot(d) {
            Ok(s) => s,
            Err(e) => return self.fail(Some(id), e),
        };
        let target = if undo {
            d.history.undo(current)
        } else {
            d.history.redo(current)
        };
        let Some(target) = target else { return };
        let mut d_taken = self.docs.remove(&id).expect("document present");
        let r = self.restore(&mut d_taken, target);
        self.docs.insert(id, d_taken);
        match r {
            Ok(()) => self.changed(id, true),
            Err(e) => self.fail(Some(id), e),
        }
    }

    fn save(&mut self, id: DocId, path: Option<PathBuf>) {
        let Some(d) = self.docs.get_mut(&id) else {
            return;
        };
        let Some(target) = path.or_else(|| d.path.clone()) else {
            self.fail(
                Some(id),
                PdfError::Other("choose where to save the new document".into()),
            );
            return;
        };
        let tmp = target.with_extension("pdf.tmp-save");
        let result =
            d.doc.save_to_file(&tmp).map_err(map_err).and_then(|_| {
                std::fs::rename(&tmp, &target).map_err(|e| PdfError::Io(e.to_string()))
            });
        match result {
            Ok(()) => {
                d.path = Some(target.clone());
                d.saved_state = d.state;
                d.file_size = std::fs::metadata(&target)
                    .map(|m| m.len())
                    .unwrap_or(d.file_size);
                self.emit(Event::Saved { id, path: target });
                self.changed(id, false);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                self.fail(Some(id), e);
            }
        }
    }

    fn write_pages(&self, id: DocId, groups: &[Vec<usize>], dest: &Path) -> Result<(), PdfError> {
        let d = self
            .docs
            .get(&id)
            .ok_or_else(|| PdfError::Other("document is not open".into()))?;
        for pages in groups {
            let mut out = self.pdfium.create_new_pdf().map_err(map_err)?;
            for &p in pages {
                let at = out.pages().len();
                let p = p as PdfPageIndex;
                out.pages_mut()
                    .copy_page_range_from_document(&d.doc, p..=p, at)
                    .map_err(map_err)?;
            }
            out.save_to_file(dest).map_err(map_err)?;
        }
        Ok(())
    }

    fn split(&self, id: DocId, ranges: &[(usize, usize)], dir: &Path) -> Result<usize, PdfError> {
        let d = self
            .docs
            .get(&id)
            .ok_or_else(|| PdfError::Other("document is not open".into()))?;
        let stem = d
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .and_then(|s| s.to_str())
            .unwrap_or("document")
            .to_string();
        std::fs::create_dir_all(dir).map_err(|e| PdfError::Io(e.to_string()))?;
        for (n, &(a, b)) in ranges.iter().enumerate() {
            let dest = dir.join(format!("{stem}-{}.pdf", n + 1));
            self.write_pages(id, &[(a.min(b)..=a.max(b)).collect()], &dest)?;
        }
        Ok(ranges.len())
    }

    fn export_png(&self, id: DocId, page: usize, scale: f32, dest: &Path) -> Result<(), PdfError> {
        let d = self
            .docs
            .get(&id)
            .ok_or_else(|| PdfError::Other("document is not open".into()))?;
        let p = d.doc.pages().get(page as PdfPageIndex).map_err(map_err)?;
        let cfg = PdfRenderConfig::new()
            .scale_page_by_factor(scale)
            .render_form_data(true);
        let img = bitmap_to_rgba(
            &p.render_with_config(&cfg).map_err(map_err)?,
            RenderMode::Normal,
        );
        image::save_buffer(
            dest,
            &img.pixels,
            img.width,
            img.height,
            image::ColorType::Rgba8,
        )
        .map_err(|e| PdfError::Io(e.to_string()))
    }

    fn merge(&self, sources: &[PathBuf], dest: &Path) -> Result<(), PdfError> {
        let mut out = self.pdfium.create_new_pdf().map_err(map_err)?;
        for src in sources {
            let (doc, _) = self.load(src, None)?;
            out.pages_mut().append(&doc).map_err(map_err)?;
        }
        out.save_to_file(dest).map_err(map_err)
    }
}
