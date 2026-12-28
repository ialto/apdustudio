// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The window: a connection bar at the top, the script on the left, the exchanges in the
//! middle, and the command line, CCID escape, log and status at the bottom.

use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, TextFormat, TextStyle, Ui, Vec2,
};

use crate::app::transcript::{
    day_lines, exchange_label, hex, number_lead, Body, Entry, Filter, Level, Verdict,
};
use crate::app::widgets::{
    button_width, checkbox_width, dot, dot_saying, folder_line, label_width, left_elided,
    text_width, Palette, ADD_FOLDER,
};
use crate::app::{ApduStudio, DISPS, PROTOS, SHARES};

mod command_bar;
mod connection;
mod exchanges;
mod js_panel;
mod script_panel;

use crate::iso;
use crate::reader::Share;
use crate::runner::Mark;
use crate::scenario::Target;
#[cfg(test)]
pub(super) use command_bar::js_line_id;

/// Bytes shown per exchange line in the list; the detail shows them all.
const LIST_BYTES: usize = 48;

fn bar_frame(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.panel)
        .inner_margin(Margin::symmetric(10, 7))
        .stroke(Stroke::new(1.0, p.border))
}

fn mono(text: impl Into<String>) -> RichText {
    RichText::new(text).monospace()
}

/// A line of coloured pieces, in one font.
fn line_job(pieces: &[(&str, Color32)], font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (text, color) in pieces {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: *color,
                ..Default::default()
            },
        );
    }
    job
}

/// `n` of `bytes` for the list, and how many there are when that isn't all: the first ones, then
/// the last `end` of them (an answer's status word is its last two).
pub(in crate::app) fn shown_bytes(bytes: &[u8], n: usize, end: usize) -> String {
    if n >= bytes.len() {
        return hex(bytes);
    }
    let end = end.min(n);
    let (head, tail) = (&bytes[..n - end], &bytes[bytes.len() - end..]);
    let mut s = hex(head);
    s.push_str(if head.is_empty() { "… " } else { " … " });
    if !tail.is_empty() {
        s.push_str(&hex(tail));
        s.push(' ');
    }
    s.push_str(&format!("({} bytes)", bytes.len()));
    s
}

/// `text` in `n` characters at most, its end in "…" when cut.
fn cut_to(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        return text.to_string();
    }
    let mut s: String = text.chars().take(n.saturating_sub(1)).collect();
    s.push('…');
    s
}

/// What an exchange's line holds after its "> " or "< ", in `room` characters: the bytes, then
/// `ms` and `check`, then `more` (the status word's meaning). The time and the check stay in
/// view: the bytes give way first, to whole bytes and their count (8 at least while the meaning
/// shows, 2 after), then the meaning, then the check's end, cut with "…" (a long answer's FAIL
/// ran off the line, which looked passed). The last `end` bytes stay, those before them giving
/// way: an answer's status word, which a long one's line left out. The detail shows it all.
fn fit_line(
    bytes: &[u8],
    end: usize,
    (ms, check, more): (&str, &str, &str),
    room: usize,
) -> (String, String, String) {
    let len = |s: &str| s.chars().count();
    let most = bytes.len().min(LIST_BYTES);
    let fit = |tail: usize, least: usize| {
        (least.min(most)..=most)
            .rev()
            .find(|&n| len(&shown_bytes(bytes, n, end)) + tail <= room)
    };
    if let Some(n) = fit(len(ms) + len(check) + len(more), 8) {
        return (
            shown_bytes(bytes, n, end),
            check.to_string(),
            more.to_string(),
        );
    }
    if let Some(n) = fit(len(ms) + len(check), 2) {
        return (shown_bytes(bytes, n, end), check.to_string(), String::new());
    }
    let shown = shown_bytes(bytes, bytes.len().min(2), end);
    let left = room.saturating_sub(len(&shown) + len(ms));
    (shown, cut_to(check, left), String::new())
}

/// Paints `text` on one line from `pos`, at most `max_width` wide; longer text ends with "…".
fn elided(
    painter: &egui::Painter,
    pos: egui::Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) {
    if max_width <= 0.0 {
        return;
    }
    let mut job = LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    let galley = painter.layout_job(job);
    painter.galley(pos, galley, color);
}

/// What a text that wants `want` points gets of a line of `line` beside another that wants
/// `other`: all it wants when both fit or when it wants half the line or less; else the rest
/// beside a shorter other, or half the line when both want more.
fn share(line: f32, want: f32, other: f32) -> f32 {
    let half = line / 2.0;
    if want + other <= line || want <= half {
        want
    } else if other <= half {
        line - other
    } else {
        half
    }
}

/// `text` in `n` characters at most: when it doesn't fit, words from its middle give way to
/// "…". An expected answer's end, its status word, matters most, then its start, a tag.
fn middle_cut(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        return text.to_string();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let shown = |h: usize, t: usize| -> String {
        let head = words[..h].join(" ");
        let tail = words[words.len() - t..].join(" ");
        match (head.is_empty(), tail.is_empty()) {
            (true, true) => "…".into(),
            (true, false) => format!("… {tail}"),
            (false, true) => format!("{head} …"),
            (false, false) => format!("{head} … {tail}"),
        }
    };
    // Two words from the end (a status word), one from the start, then one from each in turn.
    let (mut h, mut t, mut k, mut stuck) = (0, 0, 0, 0);
    while h + t < words.len() && stuck < 2 {
        let from_head = if k < 3 { k == 2 } else { k % 2 == 1 };
        k += 1;
        let (nh, nt) = if from_head { (h + 1, t) } else { (h, t + 1) };
        if shown(nh, nt).chars().count() <= n {
            (h, t, stuck) = (nh, nt, 0);
        } else {
            stuck += 1;
        }
    }
    shown(h, t)
}

/// The characters before an entry's text in the list: its time ("11:13:05.123"), then two
/// spaces.
const TIME_LEAD: usize = 14;

/// `text` in lines of at most `cols` characters (one at least), cut at a space where one is:
/// a word longer than a line is cut where the line ends. The list's font is monospace, so
/// characters measure its lines.
fn wrapped(text: &str, cols: usize) -> Vec<&str> {
    let cols = cols.max(1);
    let mut lines = Vec::new();
    let mut rest = text;
    // The byte after the line's `cols` characters, while the rest is longer.
    while let Some((cut, _)) = rest.char_indices().nth(cols) {
        let (end, next) = if rest[cut..].starts_with(' ') {
            (cut, cut + 1)
        } else {
            match rest[..cut].rfind(' ') {
                Some(space) if space > 0 => (space, space + 1),
                _ => (cut, cut),
            }
        };
        lines.push(&rest[..end]);
        rest = &rest[next..];
    }
    lines.push(rest);
    lines
}

/// The characters a note's lines take before their text: the console's prompt.
fn prompt_len(level: Level) -> usize {
    if level == Level::Console {
        4
    } else {
        0
    }
}

/// What an exchange that got no answer shows on its second line, after "< ": the time it took
/// when it is known, as an answer's line shows it near the "<", why, and its check when it
/// failed one.
fn error_line(why: &str, took: Option<std::time::Duration>, verdict: &Verdict) -> String {
    let mut line = took
        .map(|d| format!("{} ms   ", d.as_millis()))
        .unwrap_or_default();
    line.push_str(&why.replace('\n', " "));
    if let Verdict::Failed(check) = verdict {
        line.push_str(&format!("   FAIL  {}", check.replace('\n', " ")));
    }
    line
}

/// How many text lines an entry takes in the list, `cols` characters wide: the text of a note,
/// and why an exchange got no answer, wrap after the time (the Disconnect of a phone says what
/// it did instead in a long line); an exchange's bytes stay on their line, which the detail
/// shows whole.
fn entry_lines(e: &Entry, cols: usize) -> usize {
    let width = cols.saturating_sub(TIME_LEAD);
    match &e.body {
        Body::Exchange {
            reply: Err(why),
            took,
            verdict,
            ..
        } => 1 + wrapped(&error_line(why, *took, verdict), width.saturating_sub(2)).len(),
        Body::Exchange { .. } => 2,
        Body::Note { level, text, .. } => {
            let width = width.saturating_sub(prompt_len(*level));
            text.lines()
                .map(|l| wrapped(l, width).len())
                .sum::<usize>()
                .max(1)
        }
    }
}

impl ApduStudio {
    pub(super) fn main_window(&mut self, ui: &mut Ui) {
        let p = Palette::of_ui(ui);
        #[cfg(test)]
        self.overflows.clear();
        self.shortcuts(ui);
        egui::Panel::top("connection")
            .frame(bar_frame(&p))
            .show(ui, |ui| self.connection_bar(ui, &p));
        egui::Panel::bottom("console")
            .frame(bar_frame(&p))
            .show(ui, |ui| self.console(ui, &p));
        // The script's pane leaves the exchanges 540 points at least: at the smallest size, 480
        // left them too little for their toolbar and the detail's.
        let most = (ui.available_width() - 540.0).max(340.0);
        egui::Panel::left("scenario")
            .resizable(true)
            .default_size(480.0)
            .min_size(340.0)
            .max_size(most)
            .frame(bar_frame(&p))
            .show(ui, |ui| self.scenario_panel(ui, &p));
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.field).inner_margin(Margin::same(8)))
            .show(ui, |ui| self.exchanges(ui, &p));
    }

    /// Notes `what`, a row laid out in `bounds`, when it took more room (`used`), which egui
    /// lets a row do with nothing to show it: for the tests.
    pub(in crate::app) fn check_fit(&mut self, what: &'static str, bounds: Rect, used: Rect) {
        #[cfg(test)]
        if used.left() < bounds.left() - 0.5 || used.right() > bounds.right() + 0.5 {
            self.overflows.push(what);
        }
        #[cfg(not(test))]
        let _ = (what, bounds, used);
    }

    /// Keys that work anywhere in the window (F1, F5 and Esc are read in `frame`).
    fn shortcuts(&mut self, ui: &mut Ui) {
        if !self.dialogs.is_empty() {
            return;
        }
        let (open, save, step) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::NONE, Key::F6),
            )
        });
        if open && self.idle() {
            self.do_open_file();
        }
        if save && !self.running {
            self.save_current();
        }
        if step && self.idle() {
            self.step_selected();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::local_time::tests::sunday;
    use crate::app::transcript::Channel;

    fn entry(body: Body) -> Entry {
        Entry {
            id: 12,
            at: sunday(),
            body,
        }
    }

    fn note(level: Level, text: &str) -> Body {
        Body::Note {
            level,
            text: text.into(),
            atrs: Vec::new(),
            answer: None,
            view: None,
            told: None,
        }
    }

    /// A long line wraps at spaces, within the width; a word longer than a line is cut.
    #[test]
    fn long_text_wraps_at_spaces() {
        assert_eq!(wrapped("short", 10), ["short"]);
        assert_eq!(wrapped("", 10), [""]);
        assert_eq!(
            wrapped("one two three four", 9),
            ["one two", "three", "four"]
        );
        assert_eq!(wrapped("abcdefghijkl", 5), ["abcde", "fghij", "kl"]);
        assert_eq!(wrapped("abc defghijkl", 5), ["abc", "defgh", "ijkl"]);
        // A space just after a full line isn't carried to the next.
        assert_eq!(wrapped("abcde fgh", 5), ["abcde", "fgh"]);
        // Characters count, not bytes.
        assert_eq!(wrapped("été à côté", 5), ["été à", "côté"]);
        assert_eq!(wrapped("anything", 0), wrapped("anything", 1));
    }

    /// With a phone, the window's Disconnect told in one long line what the phone did instead,
    /// cut at the window's edge. A note's text, and why an exchange got no answer, wrap after
    /// the time; the bytes stay on their line.
    #[test]
    fn long_notes_and_errors_take_more_lines() {
        assert_eq!(sunday().time().len() + 2, TIME_LEAD, "the time's column");
        let long = "Disconnected. A phone can't cut a card's power: ApduStudio reset the card \
                    instead: the phone activated it again, which drops its selected application \
                    and what was verified.";
        let cols = TIME_LEAD + 60;
        let lines = entry_lines(&entry(note(Level::Info, long)), cols);
        assert_eq!(lines, wrapped(long, 60).len());
        assert!(lines >= 3, "{lines}");
        assert_eq!(entry_lines(&entry(note(Level::Info, long)), 400), 1);
        // A note of two lines, the second long; the console's prompt takes its place.
        let two = format!("Card inserted\n{long}");
        assert_eq!(
            entry_lines(&entry(note(Level::Info, &two)), cols),
            1 + lines
        );
        assert_eq!(
            entry_lines(&entry(note(Level::Console, long)), cols),
            wrapped(long, 56).len()
        );
        let exchange = |reply: Result<Vec<u8>, String>| Body::Exchange {
            channel: Channel::Card,
            sent: vec![0x00; 200],
            reply,
            took: None,
            verdict: Verdict::Unchecked,
            plain: None,
            round_trip: None,
            decoded: Vec::new(),
            via: None,
        };
        assert_eq!(entry_lines(&entry(exchange(Ok(vec![0x00; 200]))), cols), 2);
        assert_eq!(
            entry_lines(&entry(exchange(Err(long.into()))), cols),
            1 + wrapped(long, 58).len()
        );
    }

    /// A 256-byte answer's line was cut at the pane's edge before its count, time and FAIL, so
    /// the failed exchange looked passed. The bytes give way to them, then the meaning, then
    /// the check's end; the line never takes more than its room. An answer's status word, its
    /// last two bytes, stays whatever the room.
    #[test]
    fn a_long_answer_keeps_its_time_and_check_in_view() {
        let answer: Vec<u8> = (0..=255).collect();
        let fail = "   FAIL  byte 1 is 00, expected 90 (SW 0000)";
        let len = |s: &str| s.chars().count();
        let line = |(b, c, m): &(String, String, String), ms: &str| format!("{b}{ms}{c}{m}");
        for room in [40, 52, 60, 80, 120, 200] {
            let f = fit_line(&answer, 2, ("   3 ms", fail, ""), room);
            let l = line(&f, "   3 ms");
            assert!(len(&l) <= room, "{room}: {l}");
            assert!(
                f.0.ends_with("… FE FF (256 bytes)"),
                "{room}: the status word and the count, {l}"
            );
            if room >= 70 {
                assert_eq!(f.1, fail, "{room}: the check whole");
            } else {
                assert!(
                    f.1.starts_with("   FAIL") && f.1.ends_with('…'),
                    "{room}: {l}"
                );
            }
        }
        // Wide enough, the bytes take what the check leaves, whole bytes only.
        let f = fit_line(&answer, 2, ("   3 ms", fail, ""), 200);
        assert_eq!(
            f.0,
            shown_bytes(&answer, 45, 2),
            "45 bytes in 200 characters"
        );
        let f = fit_line(&answer, 2, ("   3 ms", fail, ""), 400);
        assert_eq!(f.0, shown_bytes(&answer, 48, 2), "48 bytes at most");
        // The meaning goes before the bytes fall under 8, and comes back with room.
        let meaning = "   · Success";
        let f = fit_line(&answer[..20], 2, ("   0 ms", "   ok", meaning), 50);
        assert_eq!((f.1.as_str(), f.2.as_str()), ("   ok", ""), "{f:?}");
        assert_eq!(f.0, "00 01 02 03 04 05 … 12 13 (20 bytes)", "{f:?}");
        let f = fit_line(&answer[..20], 2, ("   0 ms", "   ok", meaning), 80);
        assert_eq!(f.2, meaning);
        assert!(len(&line(&f, "   0 ms")) <= 80);
        // What fits is left whole.
        let f = fit_line(&[0x90, 0x00], 2, ("   0 ms", "   ok", meaning), 80);
        assert_eq!(f, ("90 00".into(), "   ok".into(), meaning.into()));
        // Nothing left out, no "…": 50 bytes are 48 and their count, 48 are all there.
        assert!(shown_bytes(&answer[..50], 48, 2).ends_with(" 2D … 30 31 (50 bytes)"));
        assert_eq!(shown_bytes(&answer[..48], 48, 2), hex(&answer[..48]));
        // A sent line: its first bytes, then the exchange's tag, whole.
        let f = fit_line(&answer[..200], 0, ("", "   card", ""), 60);
        assert_eq!(f.1, "   card");
        assert!(
            len(&f.0) + len(&f.1) <= 60 && f.0.ends_with("… (200 bytes)"),
            "{f:?}"
        );
    }

    /// A script row's expected answer and its description share their line: the shorter keeps
    /// its width, two long ones half each.
    #[test]
    fn two_texts_share_a_line_neither_always_giving_way() {
        // Both fit.
        assert_eq!(share(400.0, 150.0, 200.0), 150.0);
        // The shorter keeps its width, whichever it is.
        assert_eq!(share(400.0, 120.0, 390.0), 120.0);
        assert_eq!(share(400.0, 390.0, 120.0), 280.0);
        // Two long ones: half each.
        assert_eq!(share(400.0, 300.0, 300.0), 200.0);
        // Alone on the line: all of it at most.
        assert_eq!(share(400.0, 500.0, 0.0), 400.0);
    }

    /// An expected answer too long for its room gives way in its middle: its status word and
    /// its tag stay.
    #[test]
    fn an_expected_answer_too_long_keeps_its_ends() {
        let e = "6F ?? ?? ?? 90 00";
        assert_eq!(middle_cut(e, 40), e);
        assert_eq!(middle_cut(e, 13), "6F ?? … 90 00");
        assert_eq!(middle_cut(e, 10), "6F … 90 00");
        assert_eq!(middle_cut(e, 9), "… 90 00");
        assert_eq!(middle_cut(e, 2), "…");
        for n in 0..20 {
            assert!(middle_cut(e, n).chars().count() <= n.max(1), "{n}");
        }
    }

    /// An exchange with no answer told its time after the reason's last wrapped line, far from
    /// its "<"; it comes first now, as on an answer's line.
    #[test]
    fn an_error_s_time_comes_first() {
        let took = Some(std::time::Duration::from_millis(1));
        assert_eq!(
            error_line("The reader is gone.", took, &Verdict::Unchecked),
            "1 ms   The reader is gone."
        );
        assert_eq!(
            error_line(
                "The reader is gone.",
                None,
                &Verdict::Failed("expected 90 00".into())
            ),
            "The reader is gone.   FAIL  expected 90 00"
        );
    }
}
