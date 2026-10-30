//! `cargo xtask train-toc`: fits the automatic-contents heading classifier.
//!
//! Every PDF in the folder that has bookmarks provides labelled examples: a
//! text line is a heading when it matches a bookmark title on the page the
//! bookmark points at. The fitted weights are printed as a replacement for
//! `crates/pdf-core/src/toc/weights.rs`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use pdf_core::OutlineNode;
use pdf_core::toc::{self, FEATURE_COUNT, FEATURES, Features};

const EPOCHS: usize = 3_000;
const LEARNING_RATE: f32 = 0.05;
const L2: f32 = 0.001;

pub fn run(args: Vec<String>) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("--explain") => {
            let file = args
                .get(1)
                .context("usage: train-toc --explain <file.pdf>")?;
            explain(Path::new(file))
        }
        Some(dir) => train(Path::new(dir)),
        None => bail!("usage: cargo xtask train-toc <dir> | --explain <file.pdf>"),
    }
}

/// Prints each line with its heading score, then the resulting contents.
fn explain(file: &Path) -> Result<()> {
    let (info, lines) = pdf_engine_pdfium::text_lines_blocking(file, None)
        .with_context(|| format!("opening {}", file.display()))?;
    let feats = toc::features(&lines, &info.page_sizes);
    for (l, f) in lines.iter().zip(&feats) {
        let score = f
            .as_ref()
            .map_or("   -".to_string(), |f| format!("{:.2}", toc::score(f)));
        println!(
            "p{:<3} {score} {:>5.1}{} {}",
            l.page + 1,
            l.font_size,
            if l.bold { "b" } else { " " },
            l.text.chars().take(90).collect::<String>()
        );
    }
    println!("\n--- contents ---");
    print_tree(&toc::build_contents(&lines, &info.page_sizes), 0);
    Ok(())
}

fn print_tree(nodes: &[OutlineNode], depth: usize) {
    for n in nodes {
        println!(
            "{}{}  (p{})",
            "  ".repeat(depth),
            n.title,
            n.page.map_or(0, |p| p + 1)
        );
        print_tree(&n.children, depth + 1);
    }
}

fn train(dir: &Path) -> Result<()> {
    let mut samples: Vec<(Features, bool)> = Vec::new();
    let mut used = 0;
    for file in pdf_files(dir)? {
        let (info, lines) = match pdf_engine_pdfium::text_lines_blocking(&file, None) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("skip {}: {e}", file.display());
                continue;
            }
        };
        let mut marks = Vec::new();
        flatten(&info.outline, &mut marks);
        if marks.len() < 3 {
            continue;
        }
        used += 1;
        let feats = toc::features(&lines, &info.page_sizes);
        for (l, f) in lines.iter().zip(feats) {
            let Some(f) = f else { continue };
            let text = normalise(&l.text);
            let label = text.len() >= 3
                && marks.iter().any(|(t, p)| {
                    *p == l.page
                        && (t == &text || t.starts_with(&text) && text.len() * 2 >= t.len())
                });
            samples.push((f, label));
        }
    }
    let positives = samples.iter().filter(|(_, y)| *y).count();
    if positives < 10 {
        bail!(
            "only {positives} labelled headings found in {used} PDFs with bookmarks; add more PDFs"
        );
    }
    eprintln!("{used} PDFs, {} lines, {positives} headings", samples.len());
    report("current", &samples, &toc::WEIGHTS, toc::BIAS);

    // Weighted logistic regression by batch gradient descent, starting from
    // the current weights. Positives are rare, so they count more.
    let pos_weight = ((samples.len() - positives) as f32 / positives as f32).min(20.0);
    let mut w = toc::WEIGHTS;
    let mut b = toc::BIAS;
    let n = samples.len() as f32;
    for _ in 0..EPOCHS {
        let mut gw = [0.0f32; FEATURE_COUNT];
        let mut gb = 0.0;
        for (f, y) in &samples {
            let p = toc::score_with(f, &w, b);
            let (target, weight) = if *y { (1.0, pos_weight) } else { (0.0, 1.0) };
            let err = (p - target) * weight;
            for (g, x) in gw.iter_mut().zip(f) {
                *g += err * x;
            }
            gb += err;
        }
        for (wi, g) in w.iter_mut().zip(gw) {
            *wi -= LEARNING_RATE * (g / n + L2 * *wi);
        }
        b -= LEARNING_RATE * gb / n;
    }
    report("trained", &samples, &w, b);

    println!("pub const BIAS: f32 = {b:.2};\n");
    println!("pub const WEIGHTS: [f32; super::FEATURE_COUNT] = [");
    for (v, name) in w.iter().zip(FEATURES) {
        println!("    {v:.2}, // {name}");
    }
    println!("];");
    Ok(())
}

fn report(name: &str, samples: &[(Features, bool)], w: &Features, b: f32) {
    let (mut tp, mut fp, mut fneg) = (0, 0, 0);
    for (f, y) in samples {
        match (toc::score_with(f, w, b) >= 0.5, *y) {
            (true, true) => tp += 1,
            (true, false) => fp += 1,
            (false, true) => fneg += 1,
            _ => {}
        }
    }
    let precision = tp as f32 / (tp + fp).max(1) as f32;
    let recall = tp as f32 / (tp + fneg).max(1) as f32;
    eprintln!("{name:>8}: precision {precision:.2}, recall {recall:.2}");
}

fn flatten(nodes: &[OutlineNode], out: &mut Vec<(String, usize)>) {
    for n in nodes {
        if let Some(p) = n.page {
            out.push((normalise(&n.title), p));
        }
        flatten(&n.children, out);
    }
}

fn normalise(t: &str) -> String {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn pdf_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            out.extend(pdf_files(&path)?);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            out.push(path);
        }
    }
    Ok(out)
}
