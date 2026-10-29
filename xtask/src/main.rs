//! Developer tasks: `cargo xtask <command>`.
//!
//! - `fetch-pdfium` downloads the prebuilt PDFium library for the host platform
//!   into `vendor/pdfium/`.
//! - `dist` builds the release binary (with PDFium embedded) and, when
//!   `cargo-packager` is installed, the platform installer.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Pinned PDFium release from <https://github.com/bblanchon/pdfium-binaries>.
const PDFIUM_RELEASE: &str = "chromium/8125";

fn main() -> Result<()> {
    let task = std::env::args().nth(1).unwrap_or_default();
    match task.as_str() {
        "fetch-pdfium" => fetch_pdfium(),
        "dist" => dist(),
        _ => {
            eprintln!("usage: cargo xtask <fetch-pdfium | dist>");
            Ok(())
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

fn asset_name() -> Result<&'static str> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "pdfium-win-x64.tgz",
        ("windows", "aarch64") => "pdfium-win-arm64.tgz",
        ("linux", "x86_64") => "pdfium-linux-x64.tgz",
        ("linux", "aarch64") => "pdfium-linux-arm64.tgz",
        ("macos", "x86_64") => "pdfium-mac-x64.tgz",
        ("macos", "aarch64") => "pdfium-mac-arm64.tgz",
        (os, arch) => bail!("no prebuilt PDFium for {os}/{arch}"),
    })
}

pub fn library_file_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "pdfium.dll",
        "macos" => "libpdfium.dylib",
        _ => "libpdfium.so",
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("failed to run {cmd:?}"))?;
    if !status.success() {
        bail!("{cmd:?} exited with {status}");
    }
    Ok(())
}

fn fetch_pdfium() -> Result<()> {
    let vendor = root().join("vendor").join("pdfium");
    let lib_dir = vendor.join(if cfg!(windows) { "bin" } else { "lib" });
    if lib_dir.join(library_file_name()).exists() {
        println!("PDFium already present in {}", vendor.display());
        return Ok(());
    }
    std::fs::create_dir_all(&vendor)?;
    let asset = asset_name()?;
    let url = format!(
        "https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_RELEASE}/{asset}"
    );
    let archive = vendor.join(asset);
    println!("downloading {url}");
    run(Command::new("curl")
        .args(["-fL", "--retry", "3", "-o"])
        .arg(&archive)
        .arg(&url))?;
    run(Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&vendor))?;
    std::fs::remove_file(&archive)?;
    println!("PDFium extracted to {}", vendor.display());
    Ok(())
}

fn dist() -> Result<()> {
    fetch_pdfium()?;
    let root = root();
    run(Command::new(env!("CARGO")).current_dir(&root).args([
        "build",
        "--release",
        "-p",
        "pdfreader-app",
        "--features",
        "bundled-pdfium",
    ]))?;

    let out = root.join("dist");
    std::fs::create_dir_all(&out)?;
    let exe = if cfg!(windows) {
        "pdfreader.exe"
    } else {
        "pdfreader"
    };
    std::fs::copy(root.join("target").join("release").join(exe), out.join(exe))?;
    println!("portable binary: {}", out.join(exe).display());

    let packager = Command::new("cargo-packager").arg("--version").output();
    if packager.is_ok_and(|o| o.status.success()) {
        run(Command::new("cargo-packager")
            .current_dir(root.join("crates").join("pdfreader-app"))
            .args(["--release", "--out-dir"])
            .arg(&out))?;
        println!("installers written to {}", out.display());
    } else {
        println!(
            "cargo-packager not found; install it with `cargo install cargo-packager --locked` to build installers"
        );
    }
    Ok(())
}
