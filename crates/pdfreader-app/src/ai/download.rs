//! Downloads and verifies the model files on a background thread.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::{Check, FILES, ModelFile};

#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub finished: bool,
    pub error: Option<String>,
}

pub struct Download {
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

impl Download {
    pub fn start(ctx: egui::Context) -> Self {
        let progress = Arc::new(Mutex::new(Progress {
            total: super::download_size(),
            ..Progress::default()
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            let result = download_all(&p, &c, &ctx);
            if let Ok(mut p) = p.lock() {
                p.finished = true;
                p.error = result.err();
            }
            ctx.request_repaint();
        });
        Self { progress, cancel }
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn download_all(
    progress: &Mutex<Progress>,
    cancel: &AtomicBool,
    ctx: &egui::Context,
) -> Result<(), String> {
    let dir = super::model_dir().ok_or("no data folder available")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut before = 0;
    for file in &FILES {
        let dest = dir.join(file.name);
        if std::fs::metadata(&dest).is_ok_and(|m| m.len() == file.size) {
            before += file.size;
            set_done(progress, before);
            continue;
        }
        download_one(file, &dest, before, progress, cancel, ctx)?;
        before += file.size;
    }
    Ok(())
}

fn set_done(progress: &Mutex<Progress>, done: u64) {
    if let Ok(mut p) = progress.lock() {
        p.done = done;
    }
}

fn download_one(
    file: &ModelFile,
    dest: &std::path::Path,
    before: u64,
    progress: &Mutex<Progress>,
    cancel: &AtomicBool,
    ctx: &egui::Context,
) -> Result<(), String> {
    let part = dest.with_extension("part");
    let result = (|| {
        let mut response = ureq::get(file.url)
            .call()
            .map_err(|e| format!("download failed: {e}"))?;
        let mut reader = response.body_mut().as_reader();
        let mut out =
            std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut sha256 = Sha256::new();
        let mut sha1 = Sha1::new();
        sha1.update(format!("blob {}\0", file.size).as_bytes());
        let mut buf = vec![0u8; 256 * 1024];
        let mut got: u64 = 0;
        let mut last_paint = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("download failed: {e}"))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > file.size {
                return Err(format!("{} is larger than expected", file.name));
            }
            sha256.update(&buf[..n]);
            sha1.update(&buf[..n]);
            out.write_all(&buf[..n])
                .map_err(|e| format!("{}: {e}", part.display()))?;
            set_done(progress, before + got);
            if last_paint.elapsed() > Duration::from_millis(200) {
                ctx.request_repaint();
                last_paint = Instant::now();
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        if got != file.size {
            return Err(format!(
                "{} is incomplete ({got} of {} bytes)",
                file.name, file.size
            ));
        }
        let (want, have) = match file.check {
            Check::Sha256(want) => (want, hex(&sha256.finalize())),
            Check::GitBlobSha1(want) => (want, hex(&sha1.finalize())),
        };
        if have != want {
            return Err(format!(
                "{} failed verification (checksum mismatch)",
                file.name
            ));
        }
        std::fs::rename(&part, dest).map_err(|e| format!("{}: {e}", dest.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_blob_sha1_matches_git() {
        // `git hash-object` of "hello\n".
        let mut h = Sha1::new();
        h.update(b"blob 6\0hello\n");
        assert_eq!(
            hex(&h.finalize()),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }
}
