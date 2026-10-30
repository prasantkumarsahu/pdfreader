//! Engine-agnostic core of pdfreader: geometry, layout math, document model,
//! text selection and edit operations. Contains no PDF engine or GUI code.

pub mod create;
pub mod edit;
pub mod geom;
pub mod layout;
pub mod model;
pub mod text;
pub mod toc;

pub use create::{CreateSource, CreateSpec, ImageFit, PageSetup, PaperSize, PaperStyle};
pub use edit::{EditOp, History, MarkupKind, ShapeKind, StampPosition, StdFont, TextStyle};
pub use geom::{Color, Point, Rect, Rotation, Size};
pub use model::*;

/// Errors surfaced to the user from engine operations.
#[derive(Debug, Clone, thiserror::Error)]
pub enum PdfError {
    #[error("this document is password protected")]
    PasswordRequired,
    #[error("the password is incorrect")]
    WrongPassword,
    #[error("the file is not a valid PDF or is damaged")]
    Corrupt,
    #[error("could not read the file: {0}")]
    Io(String),
    #[error("the PDF engine could not be loaded: {0}")]
    EngineUnavailable(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

pub type PdfResult<T> = Result<T, PdfError>;
