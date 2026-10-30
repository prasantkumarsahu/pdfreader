//! Writes a short topic title for each page with the local model, on a
//! background thread: through the AVX2 `pdfreader-ai` helper process when the
//! CPU supports it (about 3x faster), otherwise in this process.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use pdf_core::DocId;

use super::FILES;

pub enum TopicUpdate {
    /// The model is loaded and titling has started.
    Ready,
    Title {
        page: usize,
        title: String,
    },
    Finished,
    Failed(String),
}

pub struct TopicJob {
    pub doc: DocId,
    pub total: usize,
    pub done: usize,
    pub ready: bool,
    rx: Receiver<TopicUpdate>,
    cancel: Arc<Cancel>,
}

/// Stops a run: the flag is checked between pages, and a running helper is
/// killed at once.
#[derive(Default)]
struct Cancel {
    flag: AtomicBool,
    helper: Mutex<Option<Child>>,
}

impl Cancel {
    fn is_set(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

impl TopicJob {
    /// Titles `pages`, each given as (page index, page text).
    pub fn start(doc: DocId, pages: Vec<(usize, String)>, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let cancel = Arc::new(Cancel::default());
        let total = pages.len();
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("local-ai".into())
            .spawn(move || {
                let result = run(&pages, &stop, &tx, &ctx);
                if let Ok(mut helper) = stop.helper.lock()
                    && let Some(mut child) = helper.take()
                {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                let update = match result {
                    Ok(()) => TopicUpdate::Finished,
                    Err(e) => TopicUpdate::Failed(format!("{e:#}")),
                };
                let _ = tx.send(update);
                ctx.request_repaint();
            })
            .ok();
        Self {
            doc,
            total,
            done: 0,
            ready: false,
            rx,
            cancel,
        }
    }

    /// Updates received since the last call.
    pub fn poll(&mut self) -> Vec<TopicUpdate> {
        let updates: Vec<TopicUpdate> = self.rx.try_iter().collect();
        for u in &updates {
            match u {
                TopicUpdate::Ready => self.ready = true,
                TopicUpdate::Title { .. } => self.done += 1,
                _ => {}
            }
        }
        updates
    }

    pub fn cancel(&self) {
        self.cancel.flag.store(true, Ordering::Relaxed);
        if let Ok(mut helper) = self.cancel.helper.lock()
            && let Some(child) = helper.as_mut()
        {
            let _ = child.kill();
        }
    }
}

impl Drop for TopicJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(
    pages: &[(usize, String)],
    cancel: &Cancel,
    tx: &Sender<TopicUpdate>,
    ctx: &egui::Context,
) -> Result<()> {
    let dir = super::model_dir().context("no data folder available")?;
    let (gguf, tokenizer) = (dir.join(FILES[0].name), dir.join(FILES[1].name));
    let send = |u| {
        let _ = tx.send(u);
        ctx.request_repaint();
    };
    let mut titler =
        match helper_path().and_then(|exe| Helper::spawn(&exe, &gguf, &tokenizer, cancel)) {
            Some(helper) => Titler::Helper(helper),
            None => Titler::InProcess(Box::new(pdf_ai::Model::load(&gguf, &tokenizer)?)),
        };
    send(TopicUpdate::Ready);
    for (page, text) in pages {
        if cancel.is_set() {
            break;
        }
        let title = if text.trim().is_empty() {
            String::new()
        } else {
            match titler.title(text) {
                Ok(t) => t,
                Err(_) if cancel.is_set() => break,
                Err(e) => return Err(e),
            }
        };
        send(TopicUpdate::Title { page: *page, title });
    }
    Ok(())
}

enum Titler {
    Helper(Helper),
    InProcess(Box<pdf_ai::Model>),
}

impl Titler {
    fn title(&mut self, text: &str) -> Result<String> {
        match self {
            Titler::Helper(h) => h.title(text),
            Titler::InProcess(m) => m.title(text),
        }
    }
}

/// The AVX2 helper next to this executable, when the CPU can run it.
/// `PDFREADER_AI_HELPER=0` forces the in-process model.
fn helper_path() -> Option<PathBuf> {
    if std::env::var_os("PDFREADER_AI_HELPER").is_some_and(|v| v == "0") {
        return None;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let supported = std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c");
        if !supported {
            return None;
        }
        let name = if cfg!(windows) {
            "pdfreader-ai.exe"
        } else {
            "pdfreader-ai"
        };
        let exe = std::env::current_exe().ok()?.with_file_name(name);
        exe.is_file().then_some(exe)
    }
    #[cfg(not(target_arch = "x86_64"))]
    None
}

struct Helper {
    stdin: std::process::ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Helper {
    /// Starts the helper and waits for it to load the model. `None` when it
    /// cannot start, so the caller falls back to the in-process model.
    fn spawn(exe: &Path, gguf: &Path, tokenizer: &Path, cancel: &Cancel) -> Option<Self> {
        let mut cmd = Command::new(exe);
        cmd.arg(gguf)
            .arg(tokenizer)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().ok()?;
        let stdin = child.stdin.take()?;
        let mut stdout = BufReader::new(child.stdout.take()?);
        *cancel.helper.lock().ok()? = Some(child);
        let mut line = String::new();
        let ready = stdout.read_line(&mut line).is_ok() && line.trim_end() == "ready";
        if !ready {
            if let Ok(mut helper) = cancel.helper.lock()
                && let Some(mut child) = helper.take()
            {
                let _ = child.kill();
                let _ = child.wait();
            }
            return None;
        }
        Some(Self { stdin, stdout })
    }

    fn title(&mut self, text: &str) -> Result<String> {
        writeln!(self.stdin, "{}", pdf_ai::escape(text))
            .and_then(|()| self.stdin.flush())
            .context("the AI helper stopped")?;
        let mut line = String::new();
        if self.stdout.read_line(&mut line)? == 0 {
            bail!("the AI helper stopped");
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(title) = line.strip_prefix("ok ") {
            Ok(pdf_ai::unescape(title))
        } else if let Some(error) = line.strip_prefix("err ") {
            Err(anyhow!(pdf_ai::unescape(error)))
        } else {
            Ok(String::new())
        }
    }
}
