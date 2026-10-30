//! End-to-end tests of the engine thread against a generated fixture.
//!
//! Requires the PDFium library (`cargo xtask fetch-pdfium`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pdf_core::*;
use pdf_engine_pdfium::{Engine, Event, RenderMode, Request};
use pdfium_render::prelude::*;

const ID: DocId = DocId(1);

/// PDFium is not thread-safe; tests in this binary run one at a time.
static PDFIUM_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    PDFIUM_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn fixture(dir: &Path) -> PathBuf {
    let pdfium = pdf_engine_pdfium::shared_pdfium()
        .expect("PDFium library (run `cargo xtask fetch-pdfium`)");
    let mut doc = pdfium.create_new_pdf().expect("new pdf");
    let font = doc.fonts_mut().helvetica();
    for i in 0..3 {
        let mut page = doc
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .expect("page");
        page.objects_mut()
            .create_text_object(
                PdfPoints::new(72.0),
                PdfPoints::new(700.0),
                format!("Page {} says hello needle world", i + 1),
                font,
                PdfPoints::new(14.0),
            )
            .expect("text");
    }
    let path = dir.join("fixture.pdf");
    doc.save_to_file(&path).expect("save fixture");
    path
}

fn wait<T>(engine: &Engine, mut f: impl FnMut(Event) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match engine.try_recv() {
            Some(Event::Failed { error, .. }) => panic!("engine failure: {error}"),
            Some(e) => {
                if let Some(v) = f(e) {
                    return v;
                }
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("timed out waiting for engine event");
}

fn changed(engine: &Engine) -> (DocInfo, pdf_engine_pdfium::EditState) {
    wait(engine, |e| match e {
        Event::Changed { info, state, .. } => Some((info, state)),
        _ => None,
    })
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pdfreader-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn open_render_search_edit_save() {
    let _guard = lock();
    let dir = temp_dir();
    let path = fixture(&dir);
    let engine = Engine::start(None, || {}).expect("engine");

    engine.send(Request::Open {
        id: ID,
        path: path.clone(),
        password: None,
    });
    let info = wait(&engine, |e| match e {
        Event::Opened { info, .. } => Some(info),
        Event::OpenFailed { error, .. } => panic!("open failed: {error}"),
        _ => None,
    });
    assert_eq!(info.page_count(), 3);
    assert!((info.page_sizes[0].w - 595.0).abs() < 2.0);

    // Render at 2x.
    engine.send(Request::Render {
        id: ID,
        page: 0,
        scale: 2.0,
        mode: RenderMode::Normal,
        revision: 1,
    });
    let img = wait(&engine, |e| match e {
        Event::Rendered { image, .. } => Some(image),
        _ => None,
    });
    assert!((img.width as i32 - 1190).abs() <= 2);
    assert_eq!(img.pixels.len(), (img.width * img.height * 4) as usize);

    // Text extraction in view space: text near the top of the page.
    engine.send(Request::Detail {
        id: ID,
        page: 1,
        revision: 1,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail { detail, .. } => Some(detail),
        _ => None,
    });
    let text: String = detail.text.glyphs.iter().map(|g| g.ch).collect();
    assert!(text.contains("Page 2 says hello"), "got {text:?}");
    let first = detail.text.glyphs[0].rect;
    assert!(
        first.min.y > 100.0 && first.max.y < 160.0,
        "glyph rect {first:?}"
    );

    // Search across all pages.
    engine.send(Request::Search {
        id: ID,
        query: "needle".into(),
        options: SearchOptions::default(),
        generation: 7,
    });
    let mut hits = Vec::new();
    wait(&engine, |e| match e {
        Event::SearchProgress {
            generation: 7,
            hits: h,
            done,
            ..
        } => {
            hits.extend(h);
            done.then_some(())
        }
        _ => None,
    });
    assert_eq!(hits.len(), 3);
    assert!(hits[0].context.contains("needle"));

    // Highlight the first hit, then undo it.
    engine.send(Request::Edit {
        id: ID,
        op: EditOp::AddMarkup {
            page: 0,
            kind: MarkupKind::Highlight,
            rects: hits[0].rects.clone(),
            color: Color::YELLOW,
            note: "check".into(),
        },
    });
    let (_, state) = changed(&engine);
    assert!(state.dirty);
    assert_eq!(state.undo, Some("Highlight"));
    engine.send(Request::Detail {
        id: ID,
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail {
            page: 0, detail, ..
        } => Some(detail),
        _ => None,
    });
    assert!(
        detail
            .annotations
            .iter()
            .any(|a| a.kind == AnnotKind::Highlight && a.contents == "check")
    );

    engine.send(Request::Undo { id: ID });
    let (_, state) = changed(&engine);
    assert!(!state.dirty, "undo back to the saved state clears dirty");
    assert_eq!(state.redo, Some("Highlight"));

    // Page organisation.
    engine.send(Request::Edit {
        id: ID,
        op: EditOp::MovePage { from: 2, to: 0 },
    });
    changed(&engine);
    engine.send(Request::Detail {
        id: ID,
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail {
            page: 0, detail, ..
        } => Some(detail),
        _ => None,
    });
    let text: String = detail.text.glyphs.iter().map(|g| g.ch).collect();
    assert!(text.contains("Page 3"), "page moved to front, got {text:?}");

    engine.send(Request::Edit {
        id: ID,
        op: EditOp::DeletePages { pages: vec![1] },
    });
    let (info, _) = changed(&engine);
    assert_eq!(info.page_count(), 2);

    engine.send(Request::Edit {
        id: ID,
        op: EditOp::InsertBlankPage {
            at: 2,
            size: Size::new(300.0, 400.0),
        },
    });
    let (info, _) = changed(&engine);
    assert_eq!(info.page_count(), 3);
    assert!((info.page_sizes[2].w - 300.0).abs() < 1.0);

    engine.send(Request::Edit {
        id: ID,
        op: EditOp::SetMetadata {
            entries: vec![("Title".into(), "Résumé test".into())],
        },
    });
    let (info, _) = changed(&engine);
    assert_eq!(info.title(), Some("Résumé test"));

    engine.send(Request::Edit {
        id: ID,
        op: EditOp::AddText {
            page: 2,
            at: Point::new(20.0, 20.0),
            text: "Added line one\nAdded line two".into(),
            style: TextStyle::default(),
        },
    });
    changed(&engine);

    // Redaction removes the underlying text.
    engine.send(Request::Detail {
        id: ID,
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail {
            page: 0, detail, ..
        } => Some(detail),
        _ => None,
    });
    let area = detail
        .text
        .glyphs
        .iter()
        .take(6)
        .fold(detail.text.glyphs[0].rect, |a, g| a.union(&g.rect));
    engine.send(Request::Edit {
        id: ID,
        op: EditOp::Redact {
            page: 0,
            rects: vec![area],
        },
    });
    changed(&engine);
    engine.send(Request::Detail {
        id: ID,
        page: 0,
        revision: 0,
    });
    // Save As, reopen, verify.
    let out = dir.join("saved.pdf");
    engine.send(Request::Save {
        id: ID,
        path: Some(out.clone()),
    });
    wait(&engine, |e| matches!(e, Event::Saved { .. }).then_some(()));

    let reopened = pdf_engine_pdfium::open_blocking(&out, None).expect("reopen");
    assert_eq!(reopened.page_count(), 3);
    assert_eq!(reopened.title(), Some("Résumé test"));

    engine.send(Request::Open {
        id: DocId(2),
        path: out.clone(),
        password: None,
    });
    wait(&engine, |e| {
        matches!(e, Event::Opened { id: DocId(2), .. }).then_some(())
    });
    engine.send(Request::Detail {
        id: DocId(2),
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail {
            id: DocId(2),
            detail,
            ..
        } => Some(detail),
        _ => None,
    });
    let text: String = detail.text.glyphs.iter().map(|g| g.ch).collect();
    assert!(
        !text.contains("Page 3"),
        "redacted text must be gone, got {text:?}"
    );
    engine.send(Request::Detail {
        id: DocId(2),
        page: 2,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail {
            id: DocId(2),
            page: 2,
            detail,
            ..
        } => Some(detail),
        _ => None,
    });
    let text: String = detail.text.glyphs.iter().map(|g| g.ch).collect();
    assert!(text.contains("Added line two"), "got {text:?}");

    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("encode png");
    out
}

fn create(engine: &Engine, id: DocId, sources: Vec<CreateSource>, fit: ImageFit) -> DocInfo {
    engine.send(Request::Create {
        id,
        spec: CreateSpec {
            title: "Untitled".into(),
            setup: PageSetup::default(),
            image_fit: fit,
            text_size: 10.0,
            sources,
        },
    });
    wait(engine, |e| match e {
        Event::Opened { id: got, info, .. } if got == id => Some(info),
        Event::OpenFailed { error, .. } => panic!("create failed: {error}"),
        _ => None,
    })
}

#[test]
fn create_documents() {
    let _guard = lock();
    let dir = temp_dir().join("create");
    std::fs::create_dir_all(&dir).expect("dir");
    let fixture = fixture(&dir);
    let engine = Engine::start(None, || {}).expect("engine");

    // Blank ruled pages use the page setup (A4 portrait).
    let info = create(
        &engine,
        DocId(10),
        vec![CreateSource::Blank {
            count: 3,
            style: PaperStyle::Lined { spacing: 20.0 },
        }],
        ImageFit::FitToPage,
    );
    assert_eq!(info.page_count(), 3);
    assert!((info.page_sizes[0].w - 595.0).abs() < 1.0);
    assert!((info.page_sizes[0].h - 842.0).abs() < 1.0);
    let (_, state) = changed(&engine);
    assert!(state.dirty, "a created document starts unsaved");

    // A page sized to the image: 400 x 200 px -> 300 x 150 pt.
    let info = create(
        &engine,
        DocId(11),
        vec![CreateSource::Image {
            name: "red.png".into(),
            bytes: std::sync::Arc::new(png(400, 200)),
        }],
        ImageFit::PageMatchesImage,
    );
    assert_eq!(info.page_count(), 1);
    assert!((info.page_sizes[0].w - 300.0).abs() < 1.0);
    assert!((info.page_sizes[0].h - 150.0).abs() < 1.0);

    // Long text paginates and stays searchable.
    let text = (0..500)
        .map(|i| {
            if i == 321 {
                "the zebra line".to_string()
            } else {
                format!("line number {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let info = create(
        &engine,
        DocId(12),
        vec![CreateSource::Text {
            name: "notes.txt".into(),
            text: std::sync::Arc::new(text),
        }],
        ImageFit::FitToPage,
    );
    assert!(info.page_count() > 1, "500 lines need several pages");
    engine.send(Request::Search {
        id: DocId(12),
        query: "zebra".into(),
        options: SearchOptions::default(),
        generation: 1,
    });
    let mut hits = Vec::new();
    wait(&engine, |e| match e {
        Event::SearchProgress {
            generation: 1,
            hits: h,
            done,
            ..
        } => {
            hits.extend(h);
            done.then_some(())
        }
        _ => None,
    });
    assert_eq!(hits.len(), 1);

    // Mixed sources keep their order: PDF (3) + image (1) + blank (2).
    let info = create(
        &engine,
        DocId(13),
        vec![
            CreateSource::Pdf {
                path: fixture,
                password: None,
            },
            CreateSource::Image {
                name: "red.png".into(),
                bytes: std::sync::Arc::new(png(50, 80)),
            },
            CreateSource::Blank {
                count: 2,
                style: PaperStyle::Grid { spacing: 14.0 },
            },
        ],
        ImageFit::FitToPage,
    );
    assert_eq!(info.page_count(), 6);

    // Saving an untitled document needs a path; with one it round-trips.
    let out = dir.join("created.pdf");
    engine.send(Request::Save {
        id: DocId(13),
        path: Some(out.clone()),
    });
    wait(&engine, |e| matches!(e, Event::Saved { .. }).then_some(()));
    let reopened = pdf_engine_pdfium::open_blocking(&out, None).expect("reopen");
    assert_eq!(reopened.page_count(), 6);

    engine.send(Request::Shutdown);
}

/// Info from the next change to document `id`.
fn changed_info(engine: &Engine, id: DocId) -> DocInfo {
    wait(engine, |e| match e {
        Event::Changed { id: got, info, .. } if got == id => Some(info),
        _ => None,
    })
}

#[test]
fn automatic_contents_and_bookmarks() {
    let _guard = lock();
    let dir = temp_dir().join("contents");
    std::fs::create_dir_all(&dir).expect("dir");
    let engine = Engine::start(None, || {}).expect("engine");
    let id = DocId(20);
    create(
        &engine,
        id,
        vec![CreateSource::Blank {
            count: 3,
            style: PaperStyle::Plain,
        }],
        ImageFit::FitToPage,
    );
    changed_info(&engine, id);

    // Headings in large bold type, each followed by ordinary body text.
    let body = TextStyle {
        font: StdFont::Helvetica,
        size: 10.0,
        color: Color::BLACK,
    };
    let heading = |size| TextStyle {
        font: StdFont::HelveticaBold,
        size,
        ..body.clone()
    };
    let mut ops = Vec::new();
    for (page, y, text, style) in [
        (0, 80.0, "1 Introduction", heading(18.0)),
        (0, 260.0, "1.1 Scope", heading(13.0)),
        (2, 80.0, "2 Methods", heading(18.0)),
    ] {
        ops.push(EditOp::AddText {
            page,
            at: Point::new(72.0, y),
            text: text.into(),
            style,
        });
        for i in 0..8 {
            ops.push(EditOp::AddText {
                page,
                at: Point::new(72.0, y + 30.0 + i as f32 * 14.0),
                text: "Ordinary body text runs across the page in sentences, like this one does."
                    .into(),
                style: body.clone(),
            });
        }
    }
    for op in ops {
        engine.send(Request::Edit { id, op });
        changed_info(&engine, id);
    }

    engine.send(Request::AnalyzeContents { id, generation: 1 });
    let mut lines = Vec::new();
    wait(&engine, |e| match e {
        Event::ContentsProgress {
            lines: batch, done, ..
        } => {
            lines.extend(batch);
            done.then_some(())
        }
        _ => None,
    });
    let sizes = vec![PaperSize::A4.size_pt(); 3];
    let outline = pdf_core::toc::build_contents(&lines, &sizes);
    let titles: Vec<(&str, Option<usize>, usize)> = outline
        .iter()
        .map(|n| (n.title.as_str(), n.page, n.children.len()))
        .collect();
    assert_eq!(
        titles,
        [("1 Introduction", Some(0), 1), ("2 Methods", Some(2), 0)]
    );
    assert_eq!(outline[0].children[0].title, "1.1 Scope");

    // Saving them as bookmarks is an undoable edit that survives a save.
    engine.send(Request::Edit {
        id,
        op: EditOp::SetOutline {
            outline: outline.clone(),
        },
    });
    assert_eq!(changed_info(&engine, id).outline, outline);
    let out = dir.join("bookmarked.pdf");
    engine.send(Request::Save {
        id,
        path: Some(out.clone()),
    });
    wait(&engine, |e| matches!(e, Event::Saved { .. }).then_some(()));
    let reopened = pdf_engine_pdfium::open_blocking(&out, None).expect("reopen");
    assert_eq!(reopened.outline, outline);
    // Saving also reports a change; the undo's is the one with no outline.
    engine.send(Request::Undo { id });
    wait(&engine, |e| match e {
        Event::Changed { id: got, info, .. } if got == id && info.outline.is_empty() => Some(()),
        _ => None,
    });

    engine.send(Request::Shutdown);
}

/// Reading or changing an annotation's colour must not crash PDFium: annotations
/// without `/C`, and rendered ones with an appearance stream, used to.
#[test]
fn annotation_colors_do_not_crash() {
    let _guard = lock();
    let dir = temp_dir().join("annot-colors");
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("stamp.pdf");
    {
        let pdfium = pdf_engine_pdfium::shared_pdfium().expect("PDFium");
        let mut doc = pdfium.create_new_pdf().expect("new pdf");
        let mut page = doc
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .expect("page");
        page.annotations_mut()
            .create_stamp_annotation()
            .expect("stamp");
        doc.save_to_file(&path).expect("save");
    }

    let engine = Engine::start(None, || {}).expect("engine");
    let id = DocId(30);
    engine.send(Request::Open {
        id,
        path,
        password: None,
    });
    wait(&engine, |e| matches!(e, Event::Opened { .. }).then_some(()));
    engine.send(Request::Detail {
        id,
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail { detail, .. } => Some(detail),
        _ => None,
    });
    assert_eq!(detail.annotations.len(), 1);
    assert_eq!(detail.annotations[0].color, None);

    // Draw a highlight, render it (PDFium writes its appearance), then recolour it.
    engine.send(Request::Edit {
        id,
        op: EditOp::AddMarkup {
            page: 0,
            kind: MarkupKind::Highlight,
            rects: vec![Rect::from_xywh(100.0, 100.0, 200.0, 20.0)],
            color: Color::YELLOW,
            note: String::new(),
        },
    });
    changed(&engine);
    engine.send(Request::Render {
        id,
        page: 0,
        scale: 1.0,
        mode: RenderMode::Normal,
        revision: 1,
    });
    wait(&engine, |e| {
        matches!(e, Event::Rendered { .. }).then_some(())
    });
    let blue = Color::rgb(0, 120, 255);
    engine.send(Request::Edit {
        id,
        op: EditOp::UpdateAnnotation {
            page: 0,
            index: 1,
            contents: Some("recoloured".into()),
            color: Some(blue),
            rect: None,
        },
    });
    changed(&engine);
    engine.send(Request::Detail {
        id,
        page: 0,
        revision: 0,
    });
    let detail = wait(&engine, |e| match e {
        Event::Detail { detail, .. } => Some(detail),
        _ => None,
    });
    let highlight = &detail.annotations[1];
    assert_eq!(highlight.color, Some(blue));
    assert_eq!(highlight.contents, "recoloured");

    engine.send(Request::Shutdown);
}
