//! Writes short topic titles for pages of text with Qwen2.5-0.5B-Instruct
//! (Q4_K_M GGUF), on the CPU.
//!
//! candle only uses its fast quantized kernels when AVX2 is enabled at
//! compile time, so the app also ships this crate's `pdfreader-ai` binary
//! built with AVX2 and talks to it over stdin/stdout (see [`escape`]).

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use candle_core::quantized::gguf_file;
use candle_core::{Device, Tensor};
use candle_transformers::models::quantized_qwen2::ModelWeights;
use tokenizers::Tokenizer;

/// Page text given to the model, in characters.
const MAX_PAGE_CHARS: usize = 1_500;
/// Longest title the model may write, in tokens.
const MAX_TITLE_TOKENS: usize = 20;

pub struct Model {
    weights: ModelWeights,
    tokenizer: Tokenizer,
    device: Device,
    stop: Vec<u32>,
}

impl Model {
    pub fn load(gguf: &Path, tokenizer: &Path) -> Result<Self> {
        let device = Device::Cpu;
        let mut file =
            std::fs::File::open(gguf).with_context(|| format!("opening {}", gguf.display()))?;
        let content = gguf_file::Content::read(&mut file).context("reading the model")?;
        let weights =
            ModelWeights::from_gguf(content, &mut file, &device).context("loading the model")?;
        let tokenizer =
            Tokenizer::from_file(tokenizer).map_err(|e| anyhow!("loading the tokenizer: {e}"))?;
        let stop = ["<|im_end|>", "<|endoftext|>"]
            .iter()
            .filter_map(|t| tokenizer.token_to_id(t))
            .collect();
        Ok(Self {
            weights,
            tokenizer,
            device,
            stop,
        })
    }

    /// Greedy decoding of a short title for one page.
    pub fn title(&mut self, page_text: &str) -> Result<String> {
        let text: String = page_text.chars().take(MAX_PAGE_CHARS).collect();
        let prompt = format!(
            "<|im_start|>system\nYou name the topic of a page from a document. \
             Reply with a title of 3 to 7 words and nothing else.<|im_end|>\n\
             <|im_start|>user\n{text}<|im_end|>\n<|im_start|>assistant\n"
        );
        let tokens = self
            .tokenizer
            .encode(prompt, false)
            .map_err(|e| anyhow!("tokenizing: {e}"))?
            .get_ids()
            .to_vec();
        self.weights.clear_kv_cache();
        let input = Tensor::new(tokens.as_slice(), &self.device)?.unsqueeze(0)?;
        let mut logits = self.weights.forward(&input, 0)?.squeeze(0)?;
        let mut out: Vec<u32> = Vec::new();
        for i in 0..MAX_TITLE_TOKENS {
            let next = logits.argmax(0)?.to_scalar::<u32>()?;
            if self.stop.contains(&next) {
                break;
            }
            out.push(next);
            let so_far = self.tokenizer.decode(&out, true).unwrap_or_default();
            if so_far.contains('\n') {
                break;
            }
            let input = Tensor::new(&[next], &self.device)?.unsqueeze(0)?;
            logits = self.weights.forward(&input, tokens.len() + i)?.squeeze(0)?;
        }
        let raw = self
            .tokenizer
            .decode(&out, true)
            .map_err(|e| anyhow!("decoding: {e}"))?;
        Ok(clean_title(&raw))
    }
}

/// First line, without quotes, "Title:" prefixes or a final full stop.
pub fn clean_title(raw: &str) -> String {
    let line = raw.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line = line.trim();
    let line = ["Title:", "title:", "Topic:", "topic:"]
        .iter()
        .find_map(|p| line.strip_prefix(p))
        .unwrap_or(line);
    let line = line
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '*' | '#'))
        .trim_end_matches('.')
        .trim();
    line.chars().take(80).collect()
}

/// Puts text on one line for the helper protocol: `\` and line breaks are
/// written as `\\` and `\n`.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Reverses [`escape`].
pub fn unescape(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_tidied() {
        assert_eq!(
            clean_title("\"Setting Up the Database.\""),
            "Setting Up the Database"
        );
        assert_eq!(
            clean_title("Title: **Query Basics**\nextra"),
            "Query Basics"
        );
        assert_eq!(clean_title("\n\n  # Results  "), "Results");
        assert_eq!(clean_title(""), "");
    }

    #[test]
    fn protocol_lines_round_trip() {
        let text = "first line\nC:\\path\\n literal\r\nend\\";
        let line = escape(text);
        assert!(!line.contains('\n'));
        assert_eq!(unescape(&line), text.replace('\r', ""));
    }
}
