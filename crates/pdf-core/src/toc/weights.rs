//! Weights of the heading classifier, one per entry of [`super::FEATURES`].
//!
//! Hand-tuned; `cargo xtask train-toc <dir>` can re-fit them from PDFs that
//! already have bookmarks and print a replacement for this file.

pub const BIAS: f32 = -4.0;

pub const WEIGHTS: [f32; super::FEATURE_COUNT] = [
    2.6,  // larger than body text
    2.0,  // bold
    1.8,  // numbered
    2.5,  // chapter/part/section keyword
    0.8,  // all caps
    0.6,  // title case
    0.6,  // gap above
    0.4,  // gap below
    0.3,  // top of page
    0.8,  // short
    -3.0, // long
    -1.5, // ends like a sentence
    -2.5, // starts lowercase
    0.5,  // centred
    -2.0, // fills the column width
    -2.5, // starts with a bullet
    -2.5, // contact details or label: value
];
