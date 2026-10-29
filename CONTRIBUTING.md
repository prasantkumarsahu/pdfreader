# Contributing

Thanks for helping improve PDF Reader!

## Getting started

```bash
cargo xtask fetch-pdfium
cargo run -- path/to/file.pdf
```

## Before opening a pull request

All of these must pass (CI runs them on Windows, Linux and macOS):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Guidelines:

- Keep the layering: `pdf-core` is engine-independent and has no PDFium types; PDFium calls live only in
  `pdf-engine-pdfium` and run on its worker thread; the app talks to the engine through `Request`/`Event`.
- New editing features are `EditOp` variants. Add a round-trip test to
  `crates/pdf-engine-pdfium/tests/engine.rs` (edit, save, reopen, assert).
- Bad input must never panic: return a `PdfError` and show it in the UI.
- Add new user-facing commands to `Command` so they appear in menus, the command palette and the
  shortcuts list.
- Update `CHANGELOG.md` under "Unreleased".
- Test fixtures must be generated in tests or be freely licensed; do not commit personal documents.

## Commit messages

Use the imperative mood ("Add page labels", not "Added page labels") and explain *why* in the body when
it is not obvious.

## Releases

Maintainers bump `version` in the root `Cargo.toml`, update `CHANGELOG.md`, and push a `vX.Y.Z` tag.
The release workflow builds the installers and portable binaries and drafts a GitHub release.

By contributing you agree that your contributions are dual licensed under MIT OR Apache-2.0.
