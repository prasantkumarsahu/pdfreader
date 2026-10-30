//! `pdfreader-ai <model.gguf> <tokenizer.json>`: helper process that titles
//! pages for PDF Reader.
//!
//! Prints `ready` once the model is loaded, then reads one escaped page per
//! line on stdin and answers each with `ok <title>` or `err <message>`.
//! Exits when stdin closes.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [gguf, tokenizer] = args.as_slice() else {
        eprintln!("usage: pdfreader-ai <model.gguf> <tokenizer.json>");
        return ExitCode::from(2);
    };
    let mut out = std::io::stdout().lock();
    let mut model = match pdf_ai::Model::load(Path::new(gguf), Path::new(tokenizer)) {
        Ok(m) => m,
        Err(e) => {
            let _ = writeln!(out, "err {}", pdf_ai::escape(&format!("{e:#}")));
            return ExitCode::FAILURE;
        }
    };
    if writeln!(out, "ready").and_then(|()| out.flush()).is_err() {
        return ExitCode::FAILURE;
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let reply = match model.title(&pdf_ai::unescape(&line)) {
            Ok(title) => format!("ok {}", pdf_ai::escape(&title)),
            Err(e) => format!("err {}", pdf_ai::escape(&format!("{e:#}"))),
        };
        if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    ExitCode::SUCCESS
}
