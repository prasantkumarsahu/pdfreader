//! Command palette (Ctrl+Shift+P): fuzzy search over every command.

use egui::{Id, Key, Modal, TextEdit};

use crate::app::ReaderApp;
use crate::commands::{Command, shortcut_text};

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub selected: usize,
}

/// Subsequence match score; higher is better, `None` if no match.
pub fn score(query: &str, label: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let label_l = label.to_lowercase();
    let q = query.to_lowercase();
    if let Some(pos) = label_l.find(&q) {
        return Some(1000 - pos as i32 * 2 - label.len() as i32);
    }
    let mut score = 0;
    let mut chars = label_l.chars().enumerate();
    let mut last = 0usize;
    for qc in q.chars().filter(|c| !c.is_whitespace()) {
        let (i, _) = chars.by_ref().find(|(_, c)| *c == qc)?;
        score += if i == last + 1 { 5 } else { 1 };
        last = i;
    }
    Some(score)
}

pub fn show(app: &mut ReaderApp, ctx: &egui::Context) {
    let Some(mut palette) = app.palette.take() else {
        return;
    };
    let has_doc = app.tab().is_some_and(|t| t.is_loaded());
    let mut ranked: Vec<(i32, Command)> = Command::all()
        .into_iter()
        .filter(|c| has_doc || !c.needs_document())
        .filter_map(|c| score(&palette.query, &c.label()).map(|s| (s, c)))
        .collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    ranked.truncate(14);

    let mut run = None;
    let mut close = false;
    let modal = Modal::new(Id::unique("palette")).show(ctx, |ui| {
        ui.set_width(460.0);
        let r = ui.add(
            TextEdit::singleline(&mut palette.query)
                .hint_text("Type a command…")
                .desired_width(f32::INFINITY),
        );
        r.request_focus();
        if r.changed() {
            palette.selected = 0;
        }
        if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
            palette.selected = (palette.selected + 1).min(ranked.len().saturating_sub(1));
        }
        if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
            palette.selected = palette.selected.saturating_sub(1);
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            run = ranked.get(palette.selected).map(|(_, c)| *c);
        }
        ui.separator();
        for (i, (_, c)) in ranked.iter().enumerate() {
            let text = shortcut_text(ui.ctx(), *c);
            let r = ui.add(
                egui::Button::selectable(i == palette.selected, c.label()).shortcut_text(text),
            );
            if r.clicked() {
                run = Some(*c);
            }
        }
        if ranked.is_empty() {
            ui.weak("No matching commands");
        }
    });
    if modal.should_close() {
        close = true;
    }
    if let Some(c) = run {
        app.queue(c);
        close = true;
    }
    if !close {
        app.palette = Some(palette);
    }
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn substring_beats_subsequence() {
        let a = score("zoom", "Zoom in").expect("match");
        let b = score("zi", "Zoom in").expect("match");
        assert!(a > b);
        assert!(score("xyz", "Zoom in").is_none());
        assert_eq!(score("", "anything"), Some(0));
    }
}
