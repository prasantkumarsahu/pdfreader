//! OS integration: printing, app data paths, bundled PDFium extraction.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("io.github", "prasantkumarsahu", "pdfreader")
        .map(|d| d.data_local_dir().to_path_buf())
}

/// Sends a file to the system print pipeline.
pub fn print_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Uses the "Print" verb of the default PDF handler.
        let p = path.display().to_string().replace('\'', "''");
        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("Start-Process -FilePath '{p}' -Verb Print"),
            ])
            .status()?;
        if status.success() {
            return Ok(());
        }
        Err(std::io::Error::other(
            "no application is registered to print PDF files",
        ))
    }
    #[cfg(not(windows))]
    {
        let status = Command::new("lp").arg(path).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other("`lp` failed"))
        }
    }
}

/// Extracts the embedded PDFium library (when built with `bundled-pdfium`)
/// and returns its path.
#[cfg(feature = "bundled-pdfium")]
pub fn bundled_pdfium() -> Option<PathBuf> {
    #[cfg(windows)]
    const LIB: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/pdfium/bin/pdfium.dll"
    ));
    #[cfg(target_os = "macos")]
    const LIB: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/pdfium/lib/libpdfium.dylib"
    ));
    #[cfg(all(unix, not(target_os = "macos")))]
    const LIB: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/pdfium/lib/libpdfium.so"
    ));

    let name = if cfg!(windows) { "pdfium" } else { "libpdfium" };
    let ext = if cfg!(windows) {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    let dir = data_dir()?.join("lib");
    let path = dir.join(format!("{name}-{:016x}.{ext}", fnv1a(LIB)));
    let ok = std::fs::metadata(&path).is_ok_and(|m| m.len() == LIB.len() as u64);
    if !ok {
        std::fs::create_dir_all(&dir).ok()?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, LIB).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    Some(path)
}

#[cfg(not(feature = "bundled-pdfium"))]
pub fn bundled_pdfium() -> Option<PathBuf> {
    None
}

#[cfg_attr(not(feature = "bundled-pdfium"), allow(dead_code))]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    #[test]
    fn fnv_is_stable() {
        assert_eq!(super::fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_ne!(super::fnv1a(b"a"), super::fnv1a(b"b"));
    }
}
