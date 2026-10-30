# PDF Reader

A fast, feature-rich desktop PDF reader and editor written in Rust.

Built on [PDFium](https://pdfium.googlesource.com/pdfium/) (the engine in Chrome) for accurate
rendering, and [egui](https://github.com/emilk/egui) for a responsive GPU-accelerated UI.
It ships as **one self-contained executable** (PDFium is embedded) and as a **one-file installer**.

## Features

**Reading**
- Tabs, drag-and-drop, recent files, session restore (open tabs, page, zoom and view per file)
- Continuous, single-page and two-page views; fit width, fit page, custom zoom (Ctrl+wheel, anchored at the pointer)
- Thumbnails, outline (table of contents), annotation list and search results in the sidebar
- Automatic contents: a built-in heading detector lists chapters and sections, with page links,
  even for PDFs without bookmarks (it also reads printed "Contents" pages). The result can be
  saved into the PDF as real bookmarks
- Optional local AI topic titles for long stretches without headings, from a small language model
  (Qwen2.5-0.5B-Instruct, about 500 MB) that is downloaded only when you ask and runs on your
  CPU; page text never leaves the computer
- Incremental full-text search with case and whole-word options
- Text selection and copy, internal and external links, back/forward history
- Light and dark UI; normal, night and sepia reading modes
- Fullscreen and presentation mode
- Password-protected documents, document properties, automatic reload when the file changes on disk
- Command palette (Ctrl+Shift+P) and full keyboard shortcuts (F1)

**Creating** (the new document opens as an unsaved tab, ready for any other tool)
- Blank documents in A3, A4, A5, Letter, Legal, Tabloid or a custom size, portrait or landscape,
  on plain, lined, grid or dot paper
- Images (PNG, JPEG, GIF, BMP, WebP, TIFF) as pages: fit to page, fill the page, or size the
  page to the image; EXIF rotation is respected and JPEGs are embedded without re-encoding
- Text files (.txt, .md, .log, .csv) typeset in a monospace font, wrapped and paginated
- Paste from the clipboard (Ctrl+Alt+V): an image or text becomes a new PDF
- Combine PDFs, images, text files and blank pages, in any order, into one document

**Editing** (every edit can be undone, and Save/Save As write a standard PDF)
- Annotations: highlight, underline, strike-out, squiggly, sticky notes, free text, freehand ink,
  rectangles, ellipses, lines and arrows; edit comments and colours or delete them
- Content: add text, edit existing text objects, insert images, move or delete page objects, whiteout
- Pages: organizer grid with drag-to-reorder, insert blank pages or pages from another PDF,
  duplicate, rotate, delete, extract, split and merge
- Forms: fill text fields and checkboxes, flatten forms and annotations
- Signatures: draw or type a signature and place it on the page
- Document tools: true redaction (content under the area is removed, not just covered),
  text watermarks, page numbers, metadata editor
- Export pages as PNG, print through the operating system

## Install

Download from the [Releases](https://github.com/prasantkumarsahu/pdfreader/releases) page:

| Platform | File |
|----------|------|
| Windows (installer) | `pdfreader_x.y.z_x64-setup.exe`: per-user install (no admin rights), Start Menu and desktop shortcuts, "Open with" entry for `.pdf`, clean uninstall |
| Windows (portable) | `pdfreader.exe`: a single file, nothing to install |
| Linux | `pdfreader` portable binary |
| macOS | `pdfreader` portable binary |

## Building from source

Requirements: Rust 1.88+ (stable), `curl` and `tar` (both included with Windows 10+).

```bash
cargo xtask fetch-pdfium
```

```bash
cargo run --release -- path/to/file.pdf
```

`fetch-pdfium` downloads a pinned prebuilt PDFium from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) into `vendor/pdfium/`.
At runtime the library is searched for next to the executable, in `vendor/pdfium/`, and then on the system.

### Single executable and installer

```bash
cargo xtask dist
```

This builds `dist/pdfreader` (or `pdfreader.exe`) with the `bundled-pdfium` and `local-ai` features,
so PDFium is embedded and extracted to the user data directory on first run. The AI model itself is
never bundled; `local-ai` only adds the code that downloads and runs it. It also builds
`dist/pdfreader-ai(.exe)`, a helper that runs the model with AVX2 enabled (about three times
faster); the app uses it when the CPU supports AVX2 and runs the model itself otherwise. If
[`cargo-packager`](https://github.com/crabnebula-dev/cargo-packager) is installed
(`cargo install cargo-packager --locked`), it also builds the NSIS installer into `dist/`.

## Project layout

```
crates/
  pdf-ai/              optional local AI: topic titles from a small language model, plus the AVX2 helper binary
  pdf-core/            engine-independent model: geometry, layout and zoom math, text selection, edit ops, undo history
  pdf-engine-pdfium/   PDFium backend running on a dedicated worker thread (render, search, edit, save)
  pdfreader-app/       the egui application
xtask/                 developer tasks (fetch-pdfium, dist, train-toc)
assets/                icons and bundled fonts
```

The UI never touches PDFium directly. It sends `Request`s to the engine thread and receives
`Event`s back, so rendering and long operations never block the interface. Stale renders are
dropped, and searches run incrementally and can be cancelled.

## Keyboard shortcuts

| Action | Shortcut |
|--------|----------|
| Open / Save / Save As | Ctrl+O / Ctrl+S / Ctrl+Shift+S |
| New blank / create from files / from clipboard | Ctrl+N / Ctrl+Shift+N / Ctrl+Alt+V |
| Find, next, previous | Ctrl+F, F3, Shift+F3 |
| Go to page | Ctrl+G |
| Zoom in / out / 100% | Ctrl+= / Ctrl+- / Ctrl+0 |
| Fit width / fit page | Ctrl+1 / Ctrl+2 |
| Rotate | Ctrl+R / Ctrl+Shift+R |
| Undo / redo | Ctrl+Z / Ctrl+Y |
| Organize pages | Ctrl+Shift+O |
| Sidebar / fullscreen / presentation | F4 / F11 / F12 |
| Annotation and editing tools | Alt+letter (shown in tooltips) |
| Command palette | Ctrl+Shift+P |
| All shortcuts | F1 |

## Known limitations

- Pages are rendered as a single bitmap capped at about 24 megapixels, so text at extreme zoom
  levels (above roughly 800%) can soften. Tiled rendering is planned.
- Redaction removes every page object that touches the marked area, even partially.
- Printing uses the operating system's default print handler for PDF files.
- Signatures are visual only; there is no cryptographic (PKI) signing yet.
- Text import uses a single monospace font (Hack), which covers Latin, Greek and Cyrillic;
  other scripts such as CJK show as missing glyphs. Markdown is imported as plain text.
- There is no conversion from Office documents or HTML.
- Automatic contents rely on the text layer: scanned PDFs without text need OCR, which is not
  supported. Headings are found from typography, numbering and printed contents pages, so
  headings that look exactly like body text can be missed.
- Local AI topic titles are approximate, work best in English and take about 5 seconds per page
  on a recent desktop CPU, or 15–20 seconds on CPUs without AVX2 (at most 300 pages per run).

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). Please report security issues
privately as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
this work, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.

### Third-party components

- PDFium: BSD-3-Clause and Apache-2.0, © The PDFium Authors (binaries from bblanchon/pdfium-binaries)
- Qwen2.5-0.5B-Instruct model (optional download, not distributed with the app): Apache-2.0,
  © Alibaba Cloud, from [Hugging Face](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF)
- Phosphor Icons font: MIT (see [assets/fonts/README.md](assets/fonts/README.md))
- Rust crate dependencies: run `cargo deny list` to see their licenses
