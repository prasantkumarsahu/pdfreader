# Security policy

PDF files are untrusted input. We take reports about crashes, memory corruption, or unexpected
file or network access triggered by a document seriously.

## Reporting a vulnerability

Please **do not** open a public issue. Instead, use
[GitHub private vulnerability reporting](https://github.com/prasantkumarsahu/pdfreader/security/advisories/new)
and include:

- the version (Help → About) and operating system,
- a minimal PDF that reproduces the problem (if possible), and
- what happens and what you expected.

You will get an acknowledgement within 7 days. Fixes are released as patch versions and credited
in the changelog unless you prefer otherwise.

## Supported versions

Only the latest release receives security fixes.

## Scope notes

Rendering and parsing are done by PDFium. Issues that are purely in PDFium are forwarded upstream,
and we update the pinned PDFium release (`PDFIUM_RELEASE` in `xtask/src/main.rs`) once a fix is available.
