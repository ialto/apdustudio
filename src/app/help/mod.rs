// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The help shown in the window (F1): what each part does, the script format, the options and
//! keys. The text is data: topics made of paragraphs, lists, rows and examples.

/// One piece of a topic.
pub(super) enum Block {
    /// A paragraph.
    P(&'static str),
    /// A subheading.
    H(&'static str),
    /// A bulleted list.
    List(&'static [&'static str]),
    /// Two columns: what is typed (shown in monospace) and what it means.
    Rows(&'static [(&'static str, &'static str)]),
    /// Two columns: a part of the window, a key or a system, and what it means.
    Names(&'static [(&'static str, &'static str)]),
    /// An example, in monospace, with a Copy button.
    Code(&'static str),
    /// The MCP server's task prompts, filled with their defaults, each with a Copy button.
    Prompts,
}

pub(super) struct Topic {
    pub(super) title: &'static str,
    pub(super) blocks: &'static [Block],
}

impl Topic {
    /// The topic holds every word of `query` (case ignored); an empty query matches all.
    pub(super) fn matches(&self, query: &str) -> bool {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return true;
        }
        let text = self.text().to_lowercase();
        words.iter().all(|w| text.contains(w.as_str()))
    }

    /// All the topic's text, for searching.
    pub(super) fn text(&self) -> String {
        let mut s = String::from(self.title);
        for b in self.blocks {
            s.push('\n');
            match b {
                Block::P(t) | Block::H(t) | Block::Code(t) => s.push_str(t),
                Block::List(items) => {
                    for i in *items {
                        s.push_str(i);
                        s.push('\n');
                    }
                }
                Block::Rows(rows) | Block::Names(rows) => {
                    for (a, b) in *rows {
                        s.push_str(a);
                        s.push(' ');
                        s.push_str(b);
                        s.push('\n');
                    }
                }
                Block::Prompts => {
                    for p in PROMPTS {
                        s.push_str(p.title);
                        s.push('\n');
                        s.push_str(&p.shown());
                        s.push('\n');
                    }
                }
            }
        }
        s
    }
}

use crate::app::dialogs::Dialog;
use crate::app::widgets::{app_icon, copy_button, text_width, Palette};
use crate::app::{build_label, ApduStudio, APP_NAME, APP_VERSION};
use crate::mcp::prompts::PROMPTS;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Layout, RichText, Sense, Stroke, TextStyle, Ui, Vec2};
use Block::{Code, List, Names, Prompts, Rows, H, P};

/// The help window's state: open on a topic, with the search text.
#[derive(Default)]
pub(super) struct HelpState {
    pub(super) open: bool,
    pub(super) topic: usize,
    pub(super) query: String,
}

impl ApduStudio {
    /// F1 or "?": opens the help, or closes it when it is open.
    pub(super) fn toggle_help(&mut self) {
        self.help.open = !self.help.open;
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        if !self.help.open {
            return;
        }
        let mut open = true;
        let mut about = false;
        let help = &mut self.help;
        egui::Window::new(format!("{} help", APP_NAME))
            .id(egui::Id::new("help"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            // As tall as the list of topics; the screen bounds it.
            .default_size([780.0, 600.0])
            .min_size([520.0, 300.0])
            .show(ctx, |ui| about = help_ui(ui, help));
        self.help.open &= open;
        if about && self.dialogs.is_empty() {
            self.dialogs.push_back(Dialog::About);
        }
    }
}

/// Draws the help; true when About was clicked.
fn help_ui(ui: &mut Ui, help: &mut HelpState) -> bool {
    let mut about = false;
    let p = Palette::of_ui(ui);
    let found: Vec<usize> = TOPICS
        .iter()
        .enumerate()
        .filter(|(_, t)| t.matches(&help.query))
        .map(|(i, _)| i)
        .collect();
    if !found.contains(&help.topic) {
        if let Some(&first) = found.first() {
            help.topic = first;
        }
    }
    egui::Panel::left("help_topics")
        .resizable(false)
        .default_size(200.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                app_icon(ui, r);
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("{} {}", APP_NAME, APP_VERSION)).strong());
                    ui.label(RichText::new(build_label()).color(p.weak));
                });
            });
            if ui
                .button("About...")
                .on_hover_text("Version, build, system, where settings and log are kept")
                .clicked()
            {
                about = true;
            }
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut help.query)
                    .hint_text("Search")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            // A bar that shows whenever the topics don't all fit, not only under the pointer.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("help_list")
                .show(ui, |ui| {
                    for &i in &found {
                        if let Some(t) = TOPICS.get(i) {
                            if ui.selectable_label(help.topic == i, t.title).clicked() {
                                help.topic = i;
                            }
                        }
                    }
                    if found.is_empty() {
                        ui.label(RichText::new("Nothing found").color(p.weak));
                    }
                });
        });
    egui::CentralPanel::default_margins().show(ui, |ui| {
        let Some(t) = TOPICS.get(help.topic).filter(|_| !found.is_empty()) else {
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt(("help_topic", help.topic))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new(t.title).heading());
                ui.add_space(4.0);
                for b in t.blocks {
                    block_ui(ui, b, &p);
                }
            });
    });
    about
}

pub(super) fn block_ui(ui: &mut Ui, b: &Block, p: &Palette) {
    match b {
        P(text) => {
            ui.add(egui::Label::new(prose(ui, text)).wrap());
            ui.add_space(4.0);
        }
        H(text) => {
            ui.add_space(6.0);
            ui.label(RichText::new(*text).strong());
        }
        List(items) => {
            for item in *items {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(p.weak));
                    ui.add(egui::Label::new(prose(ui, item)).wrap());
                });
            }
            ui.add_space(4.0);
        }
        Rows(rows) => rows_ui(ui, rows, true),
        Names(rows) => rows_ui(ui, rows, false),
        Code(text) => {
            copyable(ui, p, text, RichText::new(*text).monospace());
            ui.add_space(4.0);
        }
        Prompts => {
            for prompt in PROMPTS {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(prompt.title).strong());
                    ui.label(RichText::new(prompt.description).color(p.weak));
                });
                let text = prompt.shown();
                copyable(ui, p, &text, RichText::new(&text));
                ui.add_space(4.0);
            }
        }
    }
}

/// Two columns: the names, as wide as the widest, unless it takes more than 40% of the width,
/// then what each means (at 150 pt, long options ran into their meaning). What is typed is in
/// monospace, the parts of the window aren't.
fn rows_ui(ui: &mut Ui, rows: &[(&str, &str)], typed: bool) {
    let name = |n: &str| {
        if typed {
            RichText::new(n).monospace()
        } else {
            RichText::new(n)
        }
    };
    let widest = rows
        .iter()
        .map(|(n, _)| text_width(ui, name(n), TextStyle::Body))
        .fold(0.0, f32::max);
    let w = widest
        .min(ui.available_width() * 0.4)
        .max(widest.min(100.0))
        .ceil();
    for (n, what) in rows {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                ui.add(egui::Label::new(name(n)).wrap());
            });
            ui.add_space(6.0);
            ui.add(egui::Label::new(prose(ui, what)).wrap());
        });
        ui.add_space(2.0);
    }
    ui.add_space(4.0);
}

/// `text` laid out as prose, what is typed in it in monospace (`code_spans`).
fn prose(ui: &Ui, text: &str) -> LayoutJob {
    let body = TextStyle::Body.resolve(ui.style());
    let mono = TextStyle::Monospace.resolve(ui.style());
    let color = ui.visuals().text_color();
    let mut job = LayoutJob::default();
    for (piece, code) in code_spans(text) {
        let font = if code { mono.clone() } else { body.clone() };
        job.append(piece, 0.0, TextFormat::simple(font, color));
    }
    job
}

/// The files' endings that make a word a file's name.
const FILE_ENDINGS: [&str; 6] = [".json", ".ts", ".apdu", ".js", ".toml", ".log"];

/// The words after `apdustudio-cli` that name what it does.
const SUBCOMMANDS: [&str; 7] = ["init", "mcp", "phone", "pair", "readers", "run", "send"];

/// Other programs the help names, typed as they are.
const PROGRAMS: [&str; 1] = ["pcscd"];

/// `text` in pieces, each with whether it is typed: an option (`--demo`), a file's name
/// (`apdustudio.json`, `.apdu`), a function (`reader()`), a terminal command
/// (`apdustudio-cli init`, `pcscd`). The punctuation around a word stays prose.
fn code_spans(text: &str) -> Vec<(&str, bool)> {
    let mut out: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    let mut add = |range: std::ops::Range<usize>, code: bool| {
        if range.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((last, c)) if *c == code && last.end == range.start => last.end = range.end,
            _ => out.push((range, code)),
        }
    };
    let mut at = 0;
    let mut after_cli = false;
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let lead = word.len() - word.trim_start_matches(['(', '"', '\'']).len();
        let mut core = &word[lead..];
        loop {
            let t = core.trim_end_matches([',', '.', ';', ':', '!', '?', '"', '\'']);
            let t = match t.strip_suffix(')') {
                Some(s) if t.matches('(').count() < t.matches(')').count() => s,
                _ => t,
            };
            if t.len() == core.len() {
                break;
            }
            core = t;
        }
        let option = core
            .strip_prefix("--")
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_lowercase()));
        let file = core.len() > 3 && FILE_ENDINGS.iter().any(|e| core.ends_with(e));
        let call = core.starts_with(|c: char| c.is_ascii_alphabetic() || c == '.')
            && core.contains('(')
            && core.ends_with(')');
        let cli = core == "apdustudio-cli"
            || PROGRAMS.contains(&core)
            || (after_cli && SUBCOMMANDS.contains(&core));
        let end = lead + core.len();
        add(at..at + lead, false);
        add(at + lead..at + end, option || file || call || cli);
        add(at + end..at + piece.len(), false);
        after_cli = cli && end == word.len();
        at += piece.len();
    }
    out.into_iter().map(|(r, c)| (&text[r], c)).collect()
}

/// Text in a frame, selectable, with a Copy button at its right that copies `text`.
fn copyable(ui: &mut Ui, p: &Palette, text: &str, shown: RichText) {
    egui::Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(1.0, p.border))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_top(|ui| {
                const BUTTON: f32 = 64.0;
                let w = (ui.available_width() - BUTTON - ui.spacing().item_spacing.x).max(80.0);
                ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    ui.add(egui::Label::new(shown).selectable(true).wrap());
                });
                copy_button(ui, text, egui::Id::new(("help_copy", text)));
            });
        });
}

mod topics;

pub(super) use topics::TOPICS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_has_a_title_and_content() {
        assert!(!TOPICS.is_empty());
        for t in TOPICS {
            assert!(!t.title.is_empty());
            assert!(!t.blocks.is_empty(), "{}", t.title);
        }
    }

    #[test]
    fn search_needs_every_word_and_ignores_case() {
        let format = TOPICS
            .iter()
            .find(|t| t.title.starts_with("Script files"))
            .expect("the .apdu topic");
        assert!(format.matches(""));
        assert!(format.matches("  "));
        assert!(format.matches("PLACEHOLDER escape"));
        assert!(!format.matches("placeholder nonsense"));
        let found: Vec<&str> = TOPICS
            .iter()
            .filter(|t| t.matches("EscapeCommandEnable"))
            .map(|t| t.title)
            .collect();
        assert_eq!(found, vec!["CCID escape"]);
    }

    /// The risk of allowing CCID escape commands for the session is said as the approval's
    /// tooltip says it.
    #[test]
    fn the_help_says_the_risk_of_escape_commands_as_the_approval_does() {
        let agents = TOPICS
            .iter()
            .find(|t| t.text().contains("Allow for the session"))
            .expect("the agents' topic");
        assert!(
            agents.text().contains(crate::app::agent::ESCAPE_RISK),
            "{}",
            agents.text()
        );
    }

    /// The numbers the help gives are the program's: one changed there must change here.
    #[test]
    fn the_numbers_are_the_program_s() {
        let all: String = TOPICS.iter().map(Topic::text).collect();
        let thousands = |n: usize| {
            let s = n.to_string();
            match s.len() {
                0..=4 => s,
                k => format!("{},{}", &s[..k - 3], &s[k - 3..]),
            }
        };
        for said in [
            format!("up to {} commands", crate::card::MAX_LEGS),
            format!(
                "at most {} commands",
                thousands(crate::scenario::MAX_COMMANDS)
            ),
            format!(
                "{} ms per exchange at most",
                crate::js::decoders::TIME.as_millis()
            ),
        ] {
            assert!(all.contains(&said), "the help doesn't say \"{said}\"");
        }
    }

    /// What is typed in the prose is found: options, files' names, functions, terminal
    /// commands; the punctuation around them, a lone "--", and the words after a command stay
    /// prose.
    #[test]
    fn what_is_typed_in_the_prose_is_found() {
        let code = |text: &'static str| -> Vec<&'static str> {
            let spans = code_spans(text);
            assert_eq!(spans.iter().map(|(s, _)| *s).collect::<String>(), text);
            spans
                .into_iter()
                .filter(|(_, c)| *c)
                .map(|(s, _)| s)
                .collect()
        };
        assert_eq!(
            code("Open it with --demo, or apdustudio-cli init writes apdustudio.d.ts."),
            ["--demo", "apdustudio-cli", "init", "apdustudio.d.ts"]
        );
        assert_eq!(
            code("reader() and reader(\"sam\"), in a script (.apdu) or (see expect())."),
            ["reader()", "reader(\"sam\")", ".apdu", "expect()"]
        );
        assert_eq!(
            code("apdustudio-cli phone pair shows a code"),
            ["apdustudio-cli", "phone", "pair"]
        );
        assert_eq!(
            code("pcscd --version with pcsc-lite"),
            ["pcscd", "--version"]
        );
        assert!(code("a -- b, the readers run").is_empty());
        assert!(code("A plain sentence (with words).").is_empty());
    }

    /// The help names the options and keys the program reads; a renamed one must be renamed here.
    #[test]
    fn the_options_and_keys_are_all_described() {
        let all: String = TOPICS.iter().map(Topic::text).collect();
        for word in [
            "--expert",
            "--no-times",
            "--command-buffer",
            "--response-buffer",
            "--demo",
            "--theme",
            "--show",
            "script.js",
            "--reader ALIAS=R",
            "Shift+Enter",
            "F1",
            "F5",
            "F6",
            "Esc",
            "Ctrl+O",
            "Ctrl+S",
        ] {
            assert!(all.contains(word), "{word} isn't described");
        }
    }
}
