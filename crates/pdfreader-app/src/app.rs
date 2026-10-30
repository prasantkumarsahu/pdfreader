//! Application state, engine event handling and command dispatch.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{ColorImage, TextureOptions, ViewportCommand};
use pdf_core::layout::{self, ViewMode, ZoomMode};
use pdf_core::{CreateSpec, DocId, EditOp, PdfError, Point, Rotation};
use pdf_engine_pdfium::{Engine, Event, Request};

use crate::commands::Command;
use crate::document::{DocTab, PageTexture, Selected};
use crate::settings::{DocMemory, ReadingMode, STORAGE_KEY, Settings, SidebarTab, Theme};
use crate::tools::Tool;
use crate::ui::dialogs::Dialog;

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub since: Instant,
}

pub struct ReaderApp {
    pub engine: Option<Engine>,
    pub engine_error: Option<String>,
    pub tabs: Vec<DocTab>,
    pub active: usize,
    next_id: u64,
    untitled_count: u32,
    pub settings: Settings,
    pub tool: Tool,
    pub dialog: Option<Dialog>,
    pub palette: Option<crate::ui::palette::Palette>,
    pub toasts: Vec<Toast>,
    pub fullscreen: bool,
    pub presentation: Option<(ViewMode, ZoomMode, bool)>,
    /// Current signature, strokes normalized to the unit square.
    pub signature: Option<Vec<Vec<Point>>>,
    /// Typed signature, placed as italic text.
    pub typed_signature: Option<String>,
    pub annotations: Option<(DocId, u64, Vec<pdf_core::AnnotationInfo>)>,
    queued: Vec<Command>,
    last_disk_check: Instant,
    last_title: String,
    allow_close: bool,
    applied_theme: Option<Theme>,
    #[cfg(feature = "local-ai")]
    pub topic_job: Option<crate::ai::TopicJob>,
    #[cfg(feature = "local-ai")]
    pub ai_download: Option<crate::ai::Download>,
}

impl ReaderApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        files: Vec<PathBuf>,
        pdfium: Option<PathBuf>,
    ) -> Self {
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();
        crate::ui::style::install(&cc.egui_ctx);

        let ctx = cc.egui_ctx.clone();
        let (engine, engine_error) =
            match Engine::start(pdfium.as_deref(), move || ctx.request_repaint()) {
                Ok(e) => (Some(e), None),
                Err(e) => {
                    tracing::error!(%e, "engine unavailable");
                    (None, Some(e.to_string()))
                }
            };

        let mut app = Self {
            engine,
            engine_error,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            untitled_count: 0,
            settings,
            tool: Tool::Select,
            dialog: None,
            palette: None,
            toasts: Vec::new(),
            fullscreen: false,
            presentation: None,
            signature: None,
            typed_signature: None,
            annotations: None,
            queued: Vec::new(),
            last_disk_check: Instant::now(),
            last_title: String::new(),
            allow_close: false,
            applied_theme: None,
            #[cfg(feature = "local-ai")]
            topic_job: None,
            #[cfg(feature = "local-ai")]
            ai_download: None,
        };

        let restore: Vec<PathBuf> = if files.is_empty() && app.settings.restore_session {
            app.settings
                .session
                .iter()
                .filter(|p| p.exists())
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let active = app.settings.session_active;
        // Images and text files given on the command line ("Open with") go to Create PDF.
        let (create, files): (Vec<PathBuf>, Vec<PathBuf>) = files
            .into_iter()
            .partition(|p| crate::create::is_creatable(p));
        for f in files.iter().chain(restore.iter()) {
            app.open_path(f.clone());
        }
        if !create.is_empty() {
            app.create_dialog_with(&create);
        }
        if files.is_empty() && !restore.is_empty() {
            app.active = active.min(app.tabs.len().saturating_sub(1));
        }
        app
    }

    // ---------- helpers ----------

    pub fn send(&self, req: Request) {
        if let Some(e) = &self.engine {
            e.send(req);
        }
    }

    pub fn tab(&self) -> Option<&DocTab> {
        self.tabs.get(self.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut DocTab> {
        self.tabs.get_mut(self.active)
    }

    pub fn queue(&mut self, cmd: Command) {
        self.queued.push(cmd);
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            error: false,
            since: Instant::now(),
        });
    }

    pub fn toast_error(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            error: true,
            since: Instant::now(),
        });
    }

    /// Sends an edit for the active document.
    pub fn edit(&mut self, op: EditOp) {
        if let Some(tab) = self.tab() {
            let id = tab.id;
            self.send(Request::Edit { id, op });
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.active = i;
            return;
        }
        if self.engine.is_none() {
            let msg = self.engine_error.clone().unwrap_or_default();
            self.dialog = Some(Dialog::error("PDF engine unavailable", msg));
            return;
        }
        let id = DocId(self.next_id);
        self.next_id += 1;
        let (zoom, view) = self
            .settings
            .memory_for(&path)
            .map(|m| (m.zoom, m.view))
            .unwrap_or((self.settings.default_zoom, self.settings.default_view));
        self.tabs.push(DocTab::new(id, path.clone(), zoom, view));
        self.active = self.tabs.len() - 1;
        self.send(Request::Open {
            id,
            path,
            password: None,
        });
    }

    /// Opens a new, unsaved tab built from `spec` by the engine.
    pub fn create(&mut self, spec: CreateSpec) {
        if self.engine.is_none() {
            let msg = self.engine_error.clone().unwrap_or_default();
            self.dialog = Some(Dialog::error("PDF engine unavailable", msg));
            return;
        }
        let id = DocId(self.next_id);
        self.next_id += 1;
        let tab = DocTab::new_untitled(
            id,
            spec.title.clone(),
            self.settings.default_zoom,
            self.settings.default_view,
        );
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.send(Request::Create { id, spec });
    }

    pub fn next_untitled_title(&mut self) -> String {
        self.untitled_count += 1;
        format!("Untitled {}", self.untitled_count)
    }

    /// Shows the Create PDF dialog with `paths` added (to the open one, if any).
    pub fn create_dialog_with(&mut self, paths: &[PathBuf]) {
        let mut added = Vec::new();
        let mut errors = Vec::new();
        for p in paths {
            match crate::create::source_from_file(p) {
                Ok(item) => added.push(item),
                Err(e) => errors.push(e),
            }
        }
        let error = (!errors.is_empty()).then(|| errors.join("\n"));
        if let Some(Dialog::CreatePdf {
            items, error: e, ..
        }) = &mut self.dialog
        {
            items.extend(added);
            if error.is_some() {
                *e = error;
            }
            return;
        }
        let mut dialog = Dialog::create_pdf(self, added);
        if let Dialog::CreatePdf { error: e, .. } = &mut dialog {
            *e = error;
        }
        self.dialog = Some(dialog);
    }

    pub fn open_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .add_filter("All files", &["*"]);
        if let Some(dir) = self
            .tab()
            .and_then(|t| t.path.as_deref()?.parent().map(Path::to_path_buf))
        {
            dlg = dlg.set_directory(dir);
        }
        if let Some(files) = dlg.pick_files() {
            for f in files {
                self.open_path(f);
            }
        }
    }

    fn remember_tab(&mut self, i: usize) {
        if let Some(t) = self.tabs.get(i).filter(|t| t.is_loaded())
            && let Some(path) = t.path.clone()
        {
            let mem = DocMemory {
                path,
                page: t.current_page,
                zoom: t.zoom,
                view: t.view,
            };
            self.settings.remember(mem);
        }
    }

    pub fn close_tab(&mut self, i: usize, force: bool) {
        let Some(tab) = self.tabs.get(i) else { return };
        if tab.edit.dirty && !force {
            self.dialog = Some(Dialog::ConfirmClose { tab: i });
            return;
        }
        let id = tab.id;
        self.remember_tab(i);
        self.send(Request::Close { id });
        self.tabs.remove(i);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
    }

    pub fn save_as_dialog(&mut self) {
        let Some(tab) = self.tab() else { return };
        let id = tab.id;
        if let Some(path) = Self::pick_save_path(tab) {
            self.send(Request::Save {
                id,
                path: Some(path),
            });
        }
    }

    /// Asks where to save `tab`; `None` if the user cancelled.
    pub fn pick_save_path(tab: &DocTab) -> Option<PathBuf> {
        let mut dlg = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .set_file_name(&tab.title);
        if let Some(dir) = tab.path.as_deref().and_then(Path::parent) {
            dlg = dlg.set_directory(dir);
        }
        let mut path = dlg.save_file()?;
        if path.extension().is_none() {
            path.set_extension("pdf");
        }
        Some(path)
    }

    /// Saves `tab` in place, or asks for a location if it was never saved.
    /// Returns `false` if the user cancelled the file dialog.
    pub fn save_tab(&mut self, i: usize) -> bool {
        let Some(t) = self.tabs.get(i) else {
            return true;
        };
        let id = t.id;
        let path = if t.path.is_some() {
            None
        } else {
            match Self::pick_save_path(t) {
                Some(p) => Some(p),
                None => return false,
            }
        };
        self.send(Request::Save { id, path });
        true
    }

    pub fn reading_mode(&self) -> pdf_engine_pdfium::RenderMode {
        self.settings.reading_mode.engine()
    }

    // ---------- engine events ----------

    fn pump_events(&mut self, ctx: &egui::Context) {
        let Some(engine) = &self.engine else { return };
        let mut events = Vec::new();
        while let Some(e) = engine.try_recv() {
            events.push(e);
            if events.len() > 256 {
                ctx.request_repaint();
                break;
            }
        }
        for e in events {
            self.on_event(ctx, e);
        }
    }

    fn tab_by_id(&mut self, id: DocId) -> Option<&mut DocTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn on_event(&mut self, ctx: &egui::Context, e: Event) {
        let mode = self.reading_mode();
        match e {
            Event::Opened { id, info, revision } => {
                let mem = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| self.settings.memory_for(t.path.as_deref()?).cloned());
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.revision = revision;
                let pages = info.page_count();
                tab.info = Some(info);
                if let Some(m) = mem {
                    tab.scroll_to_page(m.page.min(pages.saturating_sub(1)));
                }
                if let Some(path) = tab.path.clone() {
                    self.settings.add_recent(&path);
                }
            }
            Event::OpenFailed { id, error } => {
                let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                let Some(path) = self.tabs[i].path.clone() else {
                    // A document being created: drop the tab and explain why.
                    self.tabs.remove(i);
                    self.active = self.active.min(self.tabs.len().saturating_sub(1));
                    self.toast_error(format!("Could not create the PDF: {error}"));
                    return;
                };
                match error {
                    PdfError::PasswordRequired | PdfError::WrongPassword => {
                        self.dialog = Some(Dialog::Password {
                            id,
                            path,
                            password: String::new(),
                            wrong: matches!(error, PdfError::WrongPassword),
                        });
                    }
                    other => {
                        self.tabs.remove(i);
                        self.active = self.active.min(self.tabs.len().saturating_sub(1));
                        self.toast_error(format!("Could not open {}: {other}", path.display()));
                    }
                }
            }
            Event::Rendered {
                id,
                page,
                scale,
                mode: m,
                revision,
                image,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.pending_render.remove(&page);
                if revision != tab.revision || m != mode {
                    return;
                }
                let img = ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.pixels,
                );
                let options = TextureOptions {
                    mipmap_mode: None,
                    ..TextureOptions::LINEAR
                };
                match tab.textures.get_mut(&page) {
                    Some(t) => {
                        t.texture.set(img, options);
                        t.scale = scale;
                        t.revision = revision;
                        t.mode = m;
                    }
                    None => {
                        let texture =
                            ctx.load_texture(format!("page-{}-{page}", id.0), img, options);
                        tab.textures.insert(
                            page,
                            PageTexture {
                                texture,
                                scale,
                                revision,
                                mode: m,
                            },
                        );
                    }
                }
            }
            Event::Thumbnail {
                id,
                page,
                revision,
                image,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.pending_thumb.remove(&page);
                if revision != tab.revision {
                    return;
                }
                let img = ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.pixels,
                );
                let tex = ctx.load_texture(
                    format!("thumb-{}-{page}", id.0),
                    img,
                    TextureOptions::LINEAR,
                );
                tab.thumbnails.insert(page, (tex, revision));
            }
            Event::Detail {
                id,
                page,
                revision,
                detail,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.pending_detail.remove(&page);
                if revision == tab.revision {
                    tab.details.insert(page, (revision, detail));
                }
            }
            Event::Annotations { id, revision, list } => {
                self.annotations = Some((id, revision, list));
            }
            Event::SearchProgress {
                id,
                generation,
                hits,
                searched,
                total,
                done,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                let s = &mut tab.search;
                if generation != s.generation {
                    return;
                }
                let first = s.hits.is_empty() && !hits.is_empty();
                s.hits.extend(hits);
                s.searched = searched;
                s.total = total;
                s.done = done;
                if first {
                    // Jump to the first hit at or after the current page.
                    let cur = tab.current_page;
                    let idx = tab
                        .search
                        .hits
                        .iter()
                        .position(|h| h.page >= cur)
                        .unwrap_or(0);
                    tab.search.current = Some(idx);
                    let hit = &tab.search.hits[idx];
                    let (page, at) = (hit.page, hit.rects.first().map(|r| r.min));
                    tab.go_to(page, at);
                }
            }
            Event::ContentsProgress {
                id,
                generation,
                lines,
                analyzed,
                total,
                done,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                let c = &mut tab.contents;
                if generation != c.generation {
                    return;
                }
                c.lines.extend(lines);
                c.analyzed = analyzed;
                c.total = total;
                c.done = done;
                if done {
                    let sizes = tab
                        .info
                        .as_ref()
                        .map(|i| i.page_sizes.clone())
                        .unwrap_or_default();
                    tab.contents.result =
                        pdf_core::toc::build_contents(&tab.contents.lines, &sizes);
                    tab.contents.refresh_view();
                }
            }
            Event::Changed {
                id,
                info,
                revision,
                state,
                structure_changed,
            } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.revision = revision;
                tab.edit = state;
                let pages = info.page_count();
                tab.info = Some(info);
                tab.invalidate(structure_changed);
                if tab.current_page >= pages {
                    tab.scroll_to_page(pages.saturating_sub(1));
                }
                if let Some(Selected::Annotation { .. } | Selected::Object { .. }) = tab.selected {
                    tab.selected = None;
                }
                if !tab.search.query.is_empty() && structure_changed {
                    self.restart_search();
                }
            }
            Event::Saved { id, path } => {
                let Some(tab) = self.tab_by_id(id) else {
                    return;
                };
                tab.title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                tab.path = Some(path.clone());
                tab.modified_on_disk = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                self.settings.add_recent(&path);
                self.toast(format!("Saved {}", path.display()));
            }
            Event::TaskDone { message } => self.toast(message),
            Event::Failed { error, .. } => self.toast_error(error.to_string()),
        }
    }

    /// Starts (or restarts) automatic contents detection for the active tab.
    pub fn analyze_contents(&mut self) {
        #[cfg(feature = "local-ai")]
        if self.topic_job.as_ref().map(|j| j.doc) == self.tab().map(|t| t.id) {
            self.topic_job = None;
        }
        let Some(tab) = self.tab_mut() else { return };
        let c = &mut tab.contents;
        c.generation += 1;
        c.revision = Some(tab.revision);
        c.lines.clear();
        c.result.clear();
        c.topics.clear();
        c.view.clear();
        c.analyzed = 0;
        c.done = false;
        let req = Request::AnalyzeContents {
            id: tab.id,
            generation: c.generation,
        };
        self.send(req);
    }

    /// Writes the detected contents into the PDF as bookmarks, asking first
    /// when that would replace existing ones.
    pub fn save_contents_as_bookmarks(&mut self) {
        let Some(tab) = self.tab() else { return };
        let outline = tab.contents.outline();
        if outline.is_empty() {
            self.toast("No automatic contents to save yet");
            return;
        }
        let existing = tab.info.as_ref().map_or(0, |i| count_nodes(&i.outline));
        if existing > 0 {
            self.dialog = Some(Dialog::ConfirmBookmarks { outline, existing });
        } else {
            self.edit(EditOp::SetOutline { outline });
        }
    }

    /// Asks the local AI for topic titles of pages without headings.
    #[cfg(feature = "local-ai")]
    pub fn start_topics(&mut self, ctx: &egui::Context) {
        if !crate::ai::installed() {
            self.dialog = Some(Dialog::LocalAi { then_title: true });
            return;
        }
        if self.topic_job.is_some() {
            return;
        }
        let prepared = {
            let Some(tab) = self.tab_mut() else { return };
            let (id, page_count) = (tab.id, tab.page_count());
            let c = &mut tab.contents;
            if !c.done {
                Err("Wait for the contents analysis to finish")
            } else {
                let pages = pdf_core::toc::topic_pages(&c.result, page_count, MAX_TOPIC_PAGES);
                if pages.is_empty() {
                    Err("Every section already has headings")
                } else {
                    c.topics.clear();
                    c.refresh_view();
                    let texts: Vec<(usize, String)> = pages
                        .iter()
                        .map(|&p| {
                            let text = c
                                .lines
                                .iter()
                                .filter(|l| l.page == p)
                                .map(|l| l.text.as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            (p, text)
                        })
                        .collect();
                    Ok((id, texts))
                }
            }
        };
        match prepared {
            Ok((id, texts)) => {
                self.topic_job = Some(crate::ai::TopicJob::start(id, texts, ctx.clone()));
            }
            Err(message) => self.toast(message),
        }
    }

    #[cfg(feature = "local-ai")]
    fn poll_topics(&mut self) {
        use crate::ai::TopicUpdate;
        let Some(job) = &mut self.topic_job else {
            return;
        };
        let doc = job.doc;
        for update in job.poll() {
            match update {
                TopicUpdate::Ready => {}
                TopicUpdate::Title { page, title } => {
                    if let Some(tab) = self.tab_by_id(doc) {
                        tab.contents.topics.push((page, title));
                        tab.contents.refresh_view();
                    }
                }
                TopicUpdate::Finished => {
                    self.topic_job = None;
                    self.toast("Topic titles added");
                }
                TopicUpdate::Failed(e) => {
                    self.topic_job = None;
                    self.toast_error(format!("Local AI failed: {e}"));
                }
            }
        }
    }

    pub fn restart_search(&mut self) {
        let Some(tab) = self.tab_mut() else { return };
        let s = &mut tab.search;
        s.generation += 1;
        s.hits.clear();
        s.current = None;
        s.searched = 0;
        s.done = s.query.is_empty();
        let req = Request::Search {
            id: tab.id,
            query: s.query.clone(),
            options: s.options,
            generation: s.generation,
        };
        self.send(req);
    }

    pub fn step_search(&mut self, forward: bool) {
        let Some(tab) = self.tab_mut() else { return };
        let n = tab.search.hits.len();
        if n == 0 {
            return;
        }
        let next = match tab.search.current {
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
            None => 0,
        };
        tab.search.current = Some(next);
        let hit = &tab.search.hits[next];
        let (page, at) = (hit.page, hit.rects.first().map(|r| r.min));
        tab.go_to(page, at);
    }

    // ---------- commands ----------

    fn run_queued(&mut self, ctx: &egui::Context) {
        let cmds = std::mem::take(&mut self.queued);
        for c in cmds {
            if c.needs_document() && self.tab().is_none_or(|t| !t.is_loaded()) {
                continue;
            }
            self.run(ctx, c);
        }
    }

    fn set_zoom(&mut self, z: ZoomMode) {
        if let Some(t) = self.tab_mut() {
            t.zoom = z;
        }
    }

    fn current_zoom(&self) -> f32 {
        self.tab().map_or(1.0, |t| {
            if t.layout.zoom > 0.0 {
                t.layout.zoom
            } else {
                1.0
            }
        })
    }

    pub fn run(&mut self, ctx: &egui::Context, cmd: Command) {
        use Command::*;
        let id = self.tab().map(|t| t.id);
        let page = self.tab().map_or(0, |t| t.current_page);
        match cmd {
            Open => self.open_dialog(),
            OpenRecent(i) => {
                if let Some(p) = self.settings.recent.get(i).cloned() {
                    self.open_path(p);
                }
            }
            Save => {
                if self.tab().is_some_and(|t| t.path.is_none()) {
                    self.save_as_dialog();
                } else if let Some(id) = id {
                    self.send(Request::Save { id, path: None });
                }
            }
            SaveAs => self.save_as_dialog(),
            CloseTab => self.close_tab(self.active, false),
            NextTab if !self.tabs.is_empty() => self.active = (self.active + 1) % self.tabs.len(),
            PrevTab if !self.tabs.is_empty() => {
                self.active = (self.active + self.tabs.len() - 1) % self.tabs.len()
            }
            NextTab | PrevTab => {}
            Reload => {
                if let Some(t) = self.tab() {
                    if t.edit.dirty {
                        self.dialog = Some(Dialog::ConfirmReload);
                    } else {
                        let id = t.id;
                        self.send(Request::Reload { id });
                    }
                }
            }
            Print => self.print(),
            Properties => self.dialog = Some(Dialog::Properties),
            ShowContents => {
                self.settings.show_sidebar = true;
                self.settings.sidebar_tab = SidebarTab::Contents;
            }
            SaveContentsAsBookmarks => self.save_contents_as_bookmarks(),
            #[cfg(feature = "local-ai")]
            AddTopicTitles => self.start_topics(ctx),
            #[cfg(feature = "local-ai")]
            LocalAiModel => self.dialog = Some(Dialog::LocalAi { then_title: false }),
            #[cfg(not(feature = "local-ai"))]
            AddTopicTitles | LocalAiModel => {}
            Quit => ctx.send_viewport_cmd(ViewportCommand::Close),

            Undo => {
                if let Some(id) = id {
                    self.send(Request::Undo { id });
                }
            }
            Redo => {
                if let Some(id) = id {
                    self.send(Request::Redo { id });
                }
            }
            Copy => {
                if let Some(text) = self.tab().and_then(DocTab::selected_text) {
                    ctx.copy_text(text);
                    self.toast("Copied to clipboard");
                }
            }
            SelectAll => {
                if let Some(t) = self.tab_mut() {
                    let p = t.current_page;
                    if let Some(n) = t.detail(p).map(|d| d.text.glyphs.len()).filter(|n| *n > 0) {
                        t.selection = Some(crate::document::TextSelection {
                            page: p,
                            range: (0, n - 1),
                        });
                    }
                }
            }
            Find => {
                if let Some(t) = self.tab_mut() {
                    t.search.visible = true;
                    t.search.focus_request = true;
                }
            }
            FindNext => self.step_search(true),
            FindPrev => self.step_search(false),
            Escape => {
                if self.presentation.is_some() {
                    self.toggle_presentation(ctx);
                } else if let Some(t) = self.tab_mut() {
                    if t.gesture.is_some() || t.selection.is_some() || t.selected.is_some() {
                        t.gesture = None;
                        t.selection = None;
                        t.selected = None;
                        t.editing_field = None;
                    } else if t.search.visible {
                        t.search.visible = false;
                    } else {
                        self.tool = crate::tools::Tool::Select;
                    }
                } else {
                    self.tool = crate::tools::Tool::Select;
                }
            }

            NextPage => self.page_step(1),
            PrevPage => self.page_step(-1),
            FirstPage => {
                if let Some(t) = self.tab_mut() {
                    t.go_to(0, None);
                }
            }
            LastPage => {
                if let Some(t) = self.tab_mut() {
                    let n = t.page_count();
                    t.go_to(n.saturating_sub(1), None);
                }
            }
            GoToPage => {
                self.dialog = Some(Dialog::GoToPage {
                    input: (page + 1).to_string(),
                })
            }
            Back => {
                if let Some(t) = self.tab_mut() {
                    t.back();
                }
            }
            Forward => {
                if let Some(t) = self.tab_mut() {
                    t.forward();
                }
            }

            ZoomIn => {
                let z = layout::step_zoom(self.current_zoom(), true);
                self.set_zoom(ZoomMode::Custom(z));
            }
            ZoomOut => {
                let z = layout::step_zoom(self.current_zoom(), false);
                self.set_zoom(ZoomMode::Custom(z));
            }
            ActualSize => self.set_zoom(ZoomMode::Custom(1.0)),
            FitWidth => self.set_zoom(ZoomMode::FitWidth),
            FitPage => self.set_zoom(ZoomMode::FitPage),
            ViewContinuous | ViewSingle | ViewTwoPage => {
                let v = match cmd {
                    ViewSingle => ViewMode::SinglePage,
                    ViewTwoPage => ViewMode::TwoPage,
                    _ => ViewMode::Continuous,
                };
                if let Some(t) = self.tab_mut() {
                    t.view = v;
                    let p = t.current_page;
                    t.scroll_to_page(p);
                }
            }
            RotateCw | RotateCcw => {
                let rotation = if cmd == RotateCw {
                    Rotation::R90
                } else {
                    Rotation::R270
                };
                let pages = self.target_pages();
                self.edit(EditOp::RotatePages { pages, rotation });
            }
            ToggleSidebar => self.settings.show_sidebar = !self.settings.show_sidebar,
            ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Presentation => self.toggle_presentation(ctx),
            ReadingNormal => self.set_reading_mode(ReadingMode::Normal),
            ReadingNight => self.set_reading_mode(ReadingMode::Night),
            ReadingSepia => self.set_reading_mode(ReadingMode::Sepia),
            ToggleTheme => {
                let dark = ctx.theme() == egui::Theme::Dark;
                self.settings.theme = if dark { Theme::Light } else { Theme::Dark };
            }

            Tool(t) => {
                self.tool = t;
                if t == crate::tools::Tool::Signature
                    && self.signature.is_none()
                    && self.typed_signature.is_none()
                {
                    self.dialog = Some(Dialog::signature(None));
                }
            }
            DeleteSelection => self.delete_selection(),

            OrganizePages => {
                if let Some(t) = self.tab_mut() {
                    t.organize = !t.organize;
                    t.organize_selected.clear();
                }
            }
            InsertBlankPage => {
                let size = self
                    .tab()
                    .and_then(|t| {
                        t.info
                            .as_ref()
                            .and_then(|i| i.page_sizes.get(page).copied())
                    })
                    .unwrap_or(pdf_core::Size::new(595.0, 842.0));
                self.edit(EditOp::InsertBlankPage { at: page + 1, size });
            }
            InsertFromFile => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF documents", &["pdf"])
                    .pick_file()
                {
                    self.edit(EditOp::InsertFromFile {
                        at: page + 1,
                        path,
                        password: None,
                    });
                }
            }
            DeleteCurrentPage => {
                let pages = self.target_pages();
                self.edit(EditOp::DeletePages { pages });
            }
            DuplicateCurrentPage => self.edit(EditOp::DuplicatePage { page }),
            ExtractPages => {
                let input = self.selected_pages_text();
                self.dialog = Some(Dialog::Extract { input, error: None });
            }
            SplitDocument => {
                self.dialog = Some(Dialog::Split {
                    every: 1,
                    error: None,
                })
            }
            MergeFiles => self.merge_dialog(),
            NewBlank => {
                let style = self.settings.create.style;
                let items = vec![crate::create::SourceItem::blank(1, style)];
                self.dialog = Some(Dialog::create_pdf(self, items));
            }
            CreateFromFiles => {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("PDFs, images and text", &crate::create::all_extensions())
                    .add_filter("All files", &["*"])
                    .pick_files()
                {
                    self.create_dialog_with(&paths);
                }
            }
            CreateFromClipboard => match crate::create::source_from_clipboard() {
                Ok(item) => {
                    let o = self.settings.create;
                    let spec = CreateSpec {
                        title: self.next_untitled_title(),
                        setup: o.setup,
                        image_fit: o.image_fit,
                        text_size: o.text_size,
                        sources: vec![item.source],
                    };
                    self.create(spec);
                }
                Err(e) => self.toast(e),
            },
            ExportPng => {
                let Some(t) = self.tab() else { return };
                let stem = t.stem();
                if let Some(dest) = rfd::FileDialog::new()
                    .add_filter("PNG image", &["png"])
                    .set_file_name(format!("{stem}-page{}.png", page + 1))
                    .save_file()
                {
                    let id = t.id;
                    self.send(Request::ExportPng {
                        id,
                        page,
                        scale: 2.0,
                        dest,
                    });
                }
            }
            Watermark => self.dialog = Some(Dialog::watermark()),
            PageNumbers => self.dialog = Some(Dialog::page_numbers()),
            EditMetadata => {
                let entries = self
                    .tab()
                    .and_then(|t| t.info.as_ref())
                    .map(|i| {
                        ["Title", "Author", "Subject", "Keywords"]
                            .iter()
                            .map(|k| {
                                let v = i
                                    .metadata
                                    .iter()
                                    .find(|(mk, _)| mk == k)
                                    .map(|(_, v)| v.clone());
                                (k.to_string(), v.unwrap_or_default())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Metadata { entries });
            }
            FlattenForms => self.dialog = Some(Dialog::ConfirmFlatten),
            ApplyRedactions => {
                if self.tab().is_some_and(|t| !t.redactions.is_empty()) {
                    self.dialog = Some(Dialog::ConfirmRedact);
                } else {
                    self.toast("Mark areas with the Redact tool first");
                }
            }
            CommandPalette => self.palette = Some(crate::ui::palette::Palette::default()),
            Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            About => self.dialog = Some(Dialog::About),
        }
    }

    /// Pages targeted by page commands: the organizer selection, else the current page.
    pub fn target_pages(&self) -> Vec<usize> {
        let Some(t) = self.tab() else { return vec![] };
        if t.organize && !t.organize_selected.is_empty() {
            let mut v: Vec<usize> = t.organize_selected.iter().copied().collect();
            v.sort_unstable();
            v
        } else {
            vec![t.current_page]
        }
    }

    fn selected_pages_text(&self) -> String {
        let pages = self.target_pages();
        crate::util::contiguous_ranges(&pages)
            .iter()
            .map(|&(a, b)| {
                if a == b {
                    format!("{}", a + 1)
                } else {
                    format!("{}-{}", a + 1, b + 1)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn page_step(&mut self, delta: i64) {
        let Some(t) = self.tab_mut() else { return };
        let step = if t.view == ViewMode::TwoPage { 2 } else { 1 };
        let n = t.page_count() as i64;
        let next = (t.current_page as i64 + delta * step).clamp(0, (n - 1).max(0));
        t.scroll_to_page(next as usize);
    }

    fn set_reading_mode(&mut self, m: ReadingMode) {
        if self.settings.reading_mode != m {
            self.settings.reading_mode = m;
            for t in &mut self.tabs {
                t.invalidate(false);
                t.thumbnails.clear();
            }
        }
    }

    fn toggle_presentation(&mut self, ctx: &egui::Context) {
        if let Some((view, zoom, sidebar)) = self.presentation.take() {
            if let Some(t) = self.tab_mut() {
                t.view = view;
                t.zoom = zoom;
                let p = t.current_page;
                t.scroll_to_page(p);
            }
            self.settings.show_sidebar = sidebar;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        } else if let Some(t) = self.tabs.get_mut(self.active) {
            self.presentation = Some((t.view, t.zoom, self.settings.show_sidebar));
            t.view = ViewMode::SinglePage;
            t.zoom = ZoomMode::FitPage;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    fn delete_selection(&mut self) {
        let Some(t) = self.tab_mut() else { return };
        let op = match t.selected.take() {
            Some(Selected::Annotation { page, index }) => EditOp::DeleteAnnotation { page, index },
            Some(Selected::Object { page, index }) => EditOp::DeleteObject { page, index },
            None => {
                if t.organize && !t.organize_selected.is_empty() {
                    let pages = t.organize_selected.drain().collect();
                    EditOp::DeletePages { pages }
                } else {
                    return;
                }
            }
        };
        self.edit(op);
    }

    fn merge_dialog(&mut self) {
        let Some(sources) = rfd::FileDialog::new()
            .set_title("Choose PDF files to merge (in order)")
            .add_filter("PDF documents", &["pdf"])
            .pick_files()
        else {
            return;
        };
        if sources.len() < 2 {
            self.toast("Choose at least two files to merge");
            return;
        }
        if let Some(mut dest) = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .set_file_name("merged.pdf")
            .save_file()
        {
            if dest.extension().is_none() {
                dest.set_extension("pdf");
            }
            self.send(Request::Merge { sources, dest });
        }
    }

    fn print(&mut self) {
        let Some(t) = self.tab() else { return };
        if t.edit.dirty {
            self.toast("Save the document before printing so the printout includes your changes");
            return;
        }
        let Some(path) = t.path.clone() else {
            self.toast("Save the document before printing");
            return;
        };
        if let Err(e) = crate::platform::print_file(&path) {
            self.toast_error(format!("Printing failed: {e}"));
        }
    }

    // ---------- periodic work ----------

    fn check_disk_changes(&mut self) {
        if self.last_disk_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_disk_check = Instant::now();
        let mut reload = Vec::new();
        let mut notices = Vec::new();
        for t in &mut self.tabs {
            let Some(path) = &t.path else { continue };
            let Ok(m) = std::fs::metadata(path).and_then(|m| m.modified()) else {
                continue;
            };
            if t.modified_on_disk.is_some_and(|old| old != m) {
                t.modified_on_disk = Some(m);
                if t.edit.dirty {
                    notices.push(format!(
                        "{} changed on disk; your unsaved edits are kept",
                        t.title
                    ));
                } else {
                    reload.push(t.id);
                }
            }
        }
        for id in reload {
            self.send(Request::Reload { id });
        }
        for n in notices {
            self.toast(n);
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        if self.applied_theme != Some(self.settings.theme) {
            self.applied_theme = Some(self.settings.theme);
            ctx.set_theme(match self.settings.theme {
                Theme::System => egui::ThemePreference::System,
                Theme::Light => egui::ThemePreference::Light,
                Theme::Dark => egui::ThemePreference::Dark,
            });
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match self.tab() {
            Some(t) => {
                let doc_title = t
                    .info
                    .as_ref()
                    .and_then(|i| i.title())
                    .map(|s| format!(" — {s}"))
                    .unwrap_or_default();
                format!("{}{doc_title} — PDF Reader", t.display_title())
            }
            None => "PDF Reader".to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && self.tabs.iter().any(|t| t.edit.dirty)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::ConfirmQuit);
        }
    }

    pub fn quit_now(&mut self, ctx: &egui::Context) {
        self.allow_close = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        let (create, open): (Vec<PathBuf>, Vec<PathBuf>) = dropped
            .into_iter()
            .partition(|p| crate::create::is_creatable(p));
        for p in open {
            self.open_path(p);
        }
        if !create.is_empty() {
            self.create_dialog_with(&create);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.text_edit_focused();
        if self.dialog.is_some() || self.palette.is_some() {
            return;
        }
        // egui matches shortcuts logically (Ctrl+O also matches Ctrl+Shift+O),
        // so try the shortcuts with the most modifiers first.
        let mut commands: Vec<Command> = Command::all()
            .into_iter()
            .chain([Command::Escape, Command::CommandPalette])
            .collect();
        commands.sort_by_key(|c| {
            std::cmp::Reverse(c.shortcut().map_or(0, |s| {
                let m = s.modifiers;
                u8::from(m.shift) + u8::from(m.alt) + u8::from(m.ctrl || m.command || m.mac_cmd)
            }))
        });
        for c in commands {
            if typing
                && (c.is_plain_key()
                    || matches!(
                        c,
                        Command::Copy | Command::SelectAll | Command::Undo | Command::Redo
                    ))
            {
                continue;
            }
            if let Some(s) = c.shortcut()
                && ctx.input_mut(|i| i.consume_shortcut(&s))
            {
                self.queue(c);
            }
        }
        // Ctrl+1..9 switch tabs (Ctrl+1/2 are fit commands, so use Alt+digit).
        for (i, key) in [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
        ]
        .into_iter()
        .enumerate()
        {
            if ctx.input_mut(|inp| inp.consume_key(egui::Modifiers::ALT, key))
                && i < self.tabs.len()
            {
                self.active = i;
            }
        }
    }

    fn evict_annotations_cache(&mut self) {
        if let Some((id, rev, _)) = &self.annotations {
            let stale = self.tab().is_none_or(|t| t.id != *id || t.revision != *rev);
            if stale {
                self.annotations = None;
            }
        }
    }
}

impl eframe::App for ReaderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);
        self.pump_events(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_close_request(&ctx);
        self.handle_shortcuts(&ctx);
        #[cfg(feature = "local-ai")]
        self.poll_topics();
        self.check_disk_changes();
        self.evict_annotations_cache();

        crate::ui::draw(self, ui);

        self.run_queued(&ctx);
        self.update_title(&ctx);
        if !self.toasts.is_empty()
            || self
                .tabs
                .iter()
                .any(|t| !t.search.done && !t.search.query.is_empty())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // Keep polling the disk occasionally even when idle.
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        for i in 0..self.tabs.len() {
            self.remember_tab(i);
        }
        self.settings.session = self.tabs.iter().filter_map(|t| t.path.clone()).collect();
        self.settings.session_active = self.active;
        eframe::set_value(storage, STORAGE_KEY, &self.settings);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.extreme_bg_color.to_normalized_gamma_f32()
    }
}

/// Pages titled by the local AI in one run.
#[cfg(feature = "local-ai")]
const MAX_TOPIC_PAGES: usize = 300;

/// Number of entries in an outline tree.
pub fn count_nodes(nodes: &[pdf_core::OutlineNode]) -> usize {
    nodes.iter().map(|n| 1 + count_nodes(&n.children)).sum()
}
