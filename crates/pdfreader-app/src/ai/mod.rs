//! Optional local AI (cargo feature `local-ai`): a small language model,
//! downloaded on request and run on the CPU, that writes topic titles for
//! pages the heading detector found nothing for.
//!
//! Model: Qwen2.5-0.5B-Instruct, Q4_K_M GGUF (Apache-2.0) from Hugging Face.

mod download;
mod topics;

use std::path::PathBuf;

pub use download::Download;
pub use topics::{TopicJob, TopicUpdate};

/// How a downloaded file is verified against the official repository.
#[derive(Clone, Copy)]
pub enum Check {
    /// SHA-256 of the file (Git LFS object id).
    Sha256(&'static str),
    /// Git blob SHA-1 (`sha1("blob <len>\0" + content)`), for files kept
    /// in Git rather than LFS.
    GitBlobSha1(&'static str),
}

pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub check: Check,
}

pub const MODEL_NAME: &str = "Qwen2.5-0.5B-Instruct (Q4_K_M)";
pub const MODEL_LICENSE: &str = "Apache-2.0";

pub const FILES: [ModelFile; 2] = [
    ModelFile {
        name: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q4_k_m.gguf",
        size: 491_400_032,
        check: Check::Sha256("74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db"),
    },
    ModelFile {
        name: "qwen2.5-0.5b-instruct-tokenizer.json",
        url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/resolve/main/tokenizer.json",
        size: 7_031_645,
        check: Check::GitBlobSha1("443909a61d429dff23010e5bddd28ff530edda00"),
    },
];

/// Total download size in bytes.
pub fn download_size() -> u64 {
    FILES.iter().map(|f| f.size).sum()
}

pub fn model_dir() -> Option<PathBuf> {
    crate::platform::data_dir().map(|d| d.join("models"))
}

fn path(file: &ModelFile) -> Option<PathBuf> {
    model_dir().map(|d| d.join(file.name))
}

/// Every model file is present with the expected size (contents were
/// verified when downloaded).
pub fn installed() -> bool {
    FILES.iter().all(|f| {
        path(f)
            .and_then(|p| std::fs::metadata(p).ok())
            .is_some_and(|m| m.len() == f.size)
    })
}

/// Deletes the downloaded model files.
pub fn remove() -> std::io::Result<()> {
    for f in &FILES {
        if let Some(p) = path(f) {
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}
