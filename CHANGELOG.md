# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Create PDF: new blank documents (lined, grid and dot paper templates), from images, text files
  or the clipboard, or by combining PDFs, images, text and blank pages in any order.
  Created documents open as unsaved "Untitled" tabs; Save asks where to write them.
- File → New menu, welcome-screen buttons and the shortcuts Ctrl+N, Ctrl+Shift+N and Ctrl+Alt+V.
- Dropping images or text files on the window opens the Create PDF dialog with them.
- Contents (auto) sidebar tab: chapters and sections detected from the text layout or a printed
  contents page, with page links, and a button to save them as PDF bookmarks (undoable).
- Optional local AI (`local-ai` feature, on in release builds): topic titles for long sections
  without headings, from Qwen2.5-0.5B-Instruct downloaded on request and verified by checksum.
  On CPUs with AVX2 it runs in the bundled `pdfreader-ai` helper, about three times faster.
- `cargo xtask train-toc <dir>` refits the heading detector's weights on PDFs that have bookmarks.

### Fixed

- The outline (bookmarks) tab no longer leaves out the first bookmark at each level.
- Opening a PDF with an annotation that has no colour (such as a stamp) no longer crashes the
  app, and neither does recolouring a highlight or shape after it has been drawn.
- Resizing the sidebar works on the Outline and Contents (auto) tabs.

## [0.1.0]

### Added

- PDFium-based rendering on a background worker, with night and sepia reading modes.
- Tabs, session restore, recent files, drag-and-drop and automatic reload on file change.
- Continuous, single and two-page views; fit width, fit page and pointer-anchored zoom.
- Sidebar with thumbnails, outline, annotations and search results.
- Incremental search, text selection and copy, links, back/forward navigation.
- Annotation tools: highlight, underline, strike-out, squiggly, notes, free text, ink and shapes.
- Content editing: add and edit text, images, move and delete objects, whiteout.
- Page organizer: reorder, insert, duplicate, rotate, delete, extract, split and merge.
- Form filling and flattening, drawn and typed signatures.
- Redaction, watermarks, page numbers, metadata editing and PNG export.
- Undo/redo for every edit, with safe saving (write to a temporary file, then rename).
- Command palette and keyboard shortcuts.
- Single-file executable with embedded PDFium and an NSIS installer.
