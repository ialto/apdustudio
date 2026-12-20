// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The window: a connection bar at the top, the script on the left, the exchanges in the
//! middle, and the command line, CCID escape, log and status at the bottom.

use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, TextFormat, TextStyle, Ui, Vec2,
};

use crate::app::transcript::{day_lines, exchange_label, hex, Body, Entry, Level, Verdict};
use crate::app::widgets::{dot, Palette};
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

/// Bytes for the list: all of them, or the first `LIST_BYTES` and how many there are.
fn list_hex(bytes: &[u8]) -> String {
    if bytes.len() <= LIST_BYTES {
        hex(bytes)
    } else {
        format!(
            "{} ... ({} bytes)",
            hex(bytes.get(..LIST_BYTES).unwrap_or_default()),
            bytes.len()
        )
    }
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

/// How many text lines an entry takes in the list.
fn entry_lines(e: &Entry) -> usize {
    match &e.body {
        Body::Exchange { .. } => 2,
        Body::Note { text, .. } => text.lines().count().max(1),
    }
}

impl ApduStudio {
    pub(super) fn main_window(&mut self, ui: &mut Ui) {
        let p = Palette::of_ui(ui);
        self.shortcuts(ui);
        egui::Panel::top("connection")
            .frame(bar_frame(&p))
            .show(ui, |ui| self.connection_bar(ui, &p));
        egui::Panel::bottom("console")
            .frame(bar_frame(&p))
            .show(ui, |ui| self.console(ui, &p));
        egui::Panel::left("scenario")
            .resizable(true)
            .default_size(480.0)
            .min_size(340.0)
            .frame(bar_frame(&p))
            .show(ui, |ui| self.scenario_panel(ui, &p));
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.field).inner_margin(Margin::same(8)))
            .show(ui, |ui| self.exchanges(ui, &p));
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
