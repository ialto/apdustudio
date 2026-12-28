// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The detail of the selected entry, decoded by the standards that define the bytes: an
//! exchange's command (ISO/IEC 7816-4 header and case, or PC/SC part 3 for class FF) and its
//! answer (status word category and meaning), with hex dumps; a note's ATRs (ISO/IEC 7816-3,
//! historical bytes per ISO/IEC 7816-4, contactless cards per PC/SC part 3). See `decode`.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Id, Layout, RichText, TextStyle, Ui};

use super::transcript::{exchange_label, hex, Body, Channel, Decoded, Entry, Verdict};
use super::widgets::{button_width, copy_button, label_width, Palette};
use super::ApduStudio;
use crate::decode::{self, Field, Span};
use crate::iso;
use crate::js::host::View;
use crate::scenario::Target;

/// An exchange's buttons in the detail's header.
const TO_COMMAND_LINE: &str = "To command line";
const COPY_ANSWER: &str = "Copy answer";
const ADD_TO_SCRIPT: &str = "Add to script";

/// Most bytes shown in the first column; the rest is in its tooltip.
const BYTES_SHOWN: usize = 8;

/// Most bytes shown in the first column of a pane narrower than `NARROW`: 8 left the meaning a
/// word a line.
const BYTES_SHOWN_NARROW: usize = 4;

/// The pane's width under which the first column shows `BYTES_SHOWN_NARROW` bytes: the
/// detail's width at the window's smallest size.
const NARROW: f32 = 600.0;

impl ApduStudio {
    /// The detail panel's content for entry `e`.
    pub(super) fn detail(&mut self, ui: &mut Ui, p: &Palette, e: &Entry) {
        let mut close = false;
        let mut use_command = None;
        let mut to_script = false;
        // An exchange's own buttons go to a second row when the title's can't hold them: the
        // header never gets wider than the pane, which moved the fields with it.
        let extras: Vec<&str> = match &e.body {
            Body::Exchange { reply, .. } => {
                let mut b = vec![TO_COMMAND_LINE];
                if reply.is_ok() {
                    b.push(COPY_ANSWER);
                }
                b.push(ADD_TO_SCRIPT);
                b
            }
            Body::Note { .. } => Vec::new(),
        };
        let bounds = ui.max_rect();
        let time = e.at.time();
        let title = RichText::new("Detail").strong();
        let clock = RichText::new(time.as_str()).color(p.weak).monospace();
        let needed = label_width(ui, title.clone())
            + label_width(ui, clock.clone())
            + button_width(ui, "Close")
            + button_width(ui, "Copy detail")
            + extras.iter().map(|b| button_width(ui, b)).sum::<f32>();
        let one_row = needed <= ui.available_width();
        let row = ui.horizontal(|ui| {
            ui.label(title);
            // The day on hover: the list says it once a day.
            ui.label(clock).on_hover_text(e.at.day_line());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
                if ui
                    .button("Copy detail")
                    .on_hover_text("Everything decoded here, as text")
                    .clicked()
                {
                    ui.ctx().copy_text(detail_text(e));
                }
                if one_row {
                    for b in extras.iter().rev() {
                        self.detail_button(ui, b, e, &mut use_command, &mut to_script);
                    }
                }
            });
        });
        self.check_fit("the detail's header", bounds, row.response.rect);
        if !one_row && !extras.is_empty() {
            let row = ui.horizontal(|ui| {
                for b in &extras {
                    self.detail_button(ui, b, e, &mut use_command, &mut to_script);
                }
            });
            self.check_fit("the detail's buttons", bounds, row.response.rect);
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("detail")
            .auto_shrink([false, false])
            .show(ui, |ui| match &e.body {
                Body::Note {
                    atrs,
                    answer,
                    text,
                    view,
                    told,
                    ..
                } => {
                    if let Some(v) = view {
                        show_view(ui, p, e.id, text, v);
                    }
                    if let Some(t) = told {
                        ui.label(RichText::new(&t.title).strong());
                        let hover = Hover::new(ui, ("told", e.id));
                        fields(ui, p, &hover, &t.fields, &t.source, p.text);
                        ui.add_space(8.0);
                    }
                    for (k, (whose, atr)) in atrs.iter().enumerate() {
                        if k > 0 {
                            ui.add_space(8.0);
                        }
                        let title = if whose.is_empty() {
                            "ATR".to_string()
                        } else {
                            format!("ATR of {whose}")
                        };
                        ui.label(RichText::new(title).strong());
                        // The ATR's line comes before its fields: it shows the field hovered
                        // in the frame before.
                        let hover = Hover::new(ui, ("atr", e.id, k));
                        let line = ui.add(
                            egui::Label::new(highlighted(
                                ui,
                                atr,
                                &hex(atr),
                                |i| (i * 3, 2),
                                p.text,
                                hover.before.map(|s| (s, p.selection)),
                            ))
                            .selectable(true),
                        );
                        copy_tooltip(line, &hex(atr), None);
                        ui.add_space(2.0);
                        fields(ui, p, &hover, &decode::atr(atr), atr, p.text);
                    }
                    if let Some(r) = answer {
                        ui.label(RichText::new("Whole answer").strong());
                        let hover = Hover::new(ui, ("whole", e.id));
                        fields(ui, p, &hover, &decode::response(r), r, p.text);
                        ui.add_space(2.0);
                        let data = r.get(..r.len().saturating_sub(2)).unwrap_or_default();
                        dump(ui, p, data, p.text, hover.now(ui));
                    }
                }
                Body::Exchange {
                    channel,
                    sent,
                    reply,
                    took,
                    verdict,
                    plain,
                    decoded,
                    via,
                    round_trip,
                } => {
                    // No time when it has none, rather than a lone "-".
                    let took = took
                        .map(|d| exchange_times(d, *round_trip))
                        .unwrap_or_default();
                    let to = match via {
                        Some(v) => format!(
                            "{}  ·  {}",
                            exchange_label(*channel, Some(v)),
                            v.reader
                        ),
                        None => exchange_label(*channel, None),
                    };
                    // The number a phone shows with the command (phone link §9.5).
                    ui.label(
                        RichText::new(format!("#{}  ·  {to}{took}", e.id)).color(p.weak),
                    )
                    .on_hover_text(
                        "The exchange's number: a phone shows it with the command, and the \
                         agents' exchanges tool lists the exchange by it",
                    );
                    ui.add_space(4.0);
                    // Why it failed first: it is what the person opened it for. Below, under
                    // the answer, it would be a scroll away.
                    let problem = match (reply, verdict) {
                        (Err(why), _) => Some(why.as_str()),
                        (Ok(_), Verdict::Failed(why)) => Some(why.as_str()),
                        _ => None,
                    };
                    if let Some(why) = problem {
                        ui.add(egui::Label::new(RichText::new(why).color(p.err)).wrap());
                        ui.add_space(6.0);
                    }
                    // A CCID escape goes to the reader in its maker's format: nothing to decode.
                    let iso = *channel == Channel::Card;
                    if let Some(clear) = plain {
                        ui.label(RichText::new(PLAIN).strong()).on_hover_text(
                            "The command before the secure channel wrapped it, as the script gave it",
                        );
                        let hover = Hover::new(ui, ("plain", e.id));
                        fields(ui, p, &hover, &decode::command(clear), clear, p.sent);
                        ui.add_space(2.0);
                        dump(ui, p, clear, p.sent, hover.now(ui));
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new(command_title(plain.is_some())).strong());
                    let hover = Hover::new(ui, ("command", e.id));
                    if iso {
                        fields(ui, p, &hover, &decode::command(sent), sent, p.sent);
                        ui.add_space(2.0);
                    }
                    dump(ui, p, sent, p.sent, hover.now(ui));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Answer").strong());
                    match reply {
                        Ok(r) => {
                            let hover = Hover::new(ui, ("answer", e.id));
                            let fs = answer_fields(sent, r, iso, decoded);
                            if !fs.is_empty() {
                                fields(ui, p, &hover, &fs, r, p.text);
                                ui.add_space(2.0);
                            }
                            let data = answer_data(r, iso);
                            if data.is_empty() {
                                ui.label(RichText::new("no data").color(p.weak));
                            } else {
                                dump(ui, p, data, p.text, hover.now(ui));
                            }
                        }
                        Err(_) => {
                            ui.label(RichText::new("None: why is said above").color(p.weak));
                        }
                    }
                    let data = reply.as_deref().map(|r| answer_data(r, iso)).ok();
                    for (k, d) in elsewhere(decoded, data).enumerate() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("Decoded by {}", d.by)).strong());
                        let hover = Hover::new(ui, ("decoded", e.id, k));
                        let tree = std::slice::from_ref(&d.tree);
                        fields(ui, p, &hover, tree, &d.source, p.text);
                        ui.add_space(2.0);
                        dump(ui, p, &d.source, p.text, hover.now(ui));
                    }
                    match verdict {
                        Verdict::Unchecked => {}
                        Verdict::Passed => {
                            ui.add_space(6.0);
                            ui.label(RichText::new("As expected").color(p.ok));
                        }
                        // Said at the top.
                        Verdict::Failed(_) => {}
                    }
                }
            });
        if close {
            self.transcript.selected = None;
        }
        if let Some(c) = use_command {
            self.command_text = c;
            self.history_pos = None;
        }
        if to_script {
            self.add_to_script(e);
        }
    }

    /// One of an exchange's buttons in the detail's header: `which` of `TO_COMMAND_LINE`,
    /// `COPY_ANSWER` and `ADD_TO_SCRIPT`.
    fn detail_button(
        &self,
        ui: &mut Ui,
        which: &str,
        e: &Entry,
        use_command: &mut Option<String>,
        to_script: &mut bool,
    ) {
        let Body::Exchange { sent, reply, .. } = &e.body else {
            return;
        };
        match which {
            TO_COMMAND_LINE => {
                if ui
                    .add_enabled(!self.running, egui::Button::new(TO_COMMAND_LINE))
                    .on_hover_text("Put this command in the command line")
                    .clicked()
                {
                    *use_command = Some(hex(sent).replace(' ', ""));
                }
            }
            COPY_ANSWER => {
                if let Ok(r) = reply {
                    if ui
                        .button(COPY_ANSWER)
                        .on_hover_text("The answer's bytes, as hex")
                        .clicked()
                    {
                        ui.ctx().copy_text(hex(r).replace(' ', ""));
                    }
                }
            }
            _ => {
                if ui
                    .add_enabled(
                        !self.running && self.js.is_none(),
                        egui::Button::new(ADD_TO_SCRIPT),
                    )
                    .on_hover_text(
                        "A row after the selected one, with this command; its expected answer \
                         is this answer's length and status word (edit it to check the data too)",
                    )
                    .on_disabled_hover_text("For a .apdu script, when no run is going on")
                    .clicked()
                {
                    *to_script = true;
                }
            }
        }
    }

    /// **Add to script**: the exchange as a row after the selected one, so an exploration by
    /// hand becomes a `.apdu` test.
    pub(super) fn add_to_script(&mut self, e: &Entry) {
        let Body::Exchange {
            channel,
            sent,
            reply,
            ..
        } = &e.body
        else {
            return;
        };
        let target = match channel {
            Channel::Card => Target::Card,
            Channel::Escape => Target::Reader,
        };
        let before = self.scenario.commands.len();
        self.add_row();
        if self.scenario.commands.len() == before {
            return;
        }
        let i = self.index;
        if let Some(c) = self.scenario.commands.get_mut(i) {
            c.target = target;
            c.text = hex(sent);
            c.expected = match reply {
                Ok(r) => expected_of(target, r),
                Err(_) => None,
            };
        }
        self.command_edited(i);
        self.status = format!("Added to the script as command {}.", i + 1);
    }
}

/// The expected answer **Add to script** writes: a card's answer by its length and status word
/// ("?? ?? 90 00"), whatever its data; nothing for a reader's, which has no status word.
fn expected_of(target: Target, answer: &[u8]) -> Option<String> {
    if target != Target::Card || answer.len() < 2 {
        return None;
    }
    let data = answer.len() - 2;
    let mut parts = vec!["??".to_string(); data];
    parts.extend(answer[data..].iter().map(|b| format!("{b:02X}")));
    Some(parts.join(" "))
}

/// A value a script showed (`show()`), under its title.
fn show_view(ui: &mut Ui, p: &Palette, id: u64, title: &str, v: &View) {
    ui.label(RichText::new(title).strong());
    ui.add_space(2.0);
    match v {
        View::Bytes(b) => dump(ui, p, b, p.text, None),
        View::Tree { source, tree } => {
            let hover = Hover::new(ui, ("view", id));
            fields(ui, p, &hover, std::slice::from_ref(tree), source, p.text);
            if !source.is_empty() {
                ui.add_space(2.0);
                dump(ui, p, source, p.text, hover.now(ui));
            }
        }
        View::Table { columns, rows } => {
            egui::Grid::new(("view table", id))
                .striped(true)
                .spacing([14.0, 3.0])
                .show(ui, |ui| {
                    for c in columns {
                        ui.label(RichText::new(c).strong());
                    }
                    ui.end_row();
                    for r in rows {
                        for c in r {
                            ui.add(egui::Label::new(RichText::new(c).monospace()).selectable(true));
                        }
                        ui.end_row();
                    }
                });
        }
        View::Text(t) => {
            ui.add(egui::Label::new(RichText::new(t).monospace()).selectable(true));
        }
    }
}

/// The title of the clear command that a secure channel wrapped.
const PLAIN: &str = "Plain command";

/// The command's title: "Command as sent" beside its plain command.
fn command_title(wrapped: bool) -> &'static str {
    if wrapped {
        "Command as sent"
    } else {
        "Command"
    }
}

/// An answer's data: without the status word for a card.
fn answer_data(r: &[u8], iso: bool) -> &[u8] {
    if iso {
        r.get(..r.len().saturating_sub(2)).unwrap_or_default()
    } else {
        r
    }
}

/// The answer's fields: its data as the decoders read it when one did (a script, a registered
/// decoder), else as BER-TLV; and the status word. A reader's answer has only the decoders'.
/// `sent`, the command it answers, tells what the data is when the data alone doesn't.
fn answer_fields(sent: &[u8], r: &[u8], iso: bool, decoded: &[Decoded]) -> Vec<Field> {
    let data = answer_data(r, iso);
    let trees: Vec<&Decoded> = decoded.iter().filter(|d| d.source == data).collect();
    if !iso {
        return trees.iter().map(|d| d.tree.clone()).collect();
    }
    let mut fs = decode::response_to(Some(sent), r);
    if let Some(f) = fs
        .iter_mut()
        .find(|f| f.name == decode::DATA && !trees.is_empty())
    {
        let by: Vec<&str> = trees.iter().map(|d| d.by.as_str()).collect();
        f.meaning = format!(
            "{}, decoded by {}",
            decode::count_bytes(data.len()),
            by.join(" and ")
        );
        f.children = trees.iter().map(|d| d.tree.clone()).collect();
    }
    fs
}

/// The trees decoded from other bytes than the answer's data, which have a section of their own.
fn elsewhere<'a>(
    decoded: &'a [Decoded],
    data: Option<&'a [u8]>,
) -> impl Iterator<Item = &'a Decoded> {
    decoded
        .iter()
        .filter(move |d| Some(d.source.as_slice()) != data)
}

/// What the detail shows for `e`, as text: each section's title, its bytes and its decoded
/// fields (`decode::to_text`), in the order the panel shows them.
pub(super) fn detail_text(e: &Entry) -> String {
    fn section(s: &mut String, title: &str, bytes: &[u8], fs: Option<Vec<Field>>) {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&format!("{title}: {}\n", hex(bytes)));
        if let Some(fs) = fs {
            s.push_str(&decode::to_text(&fs, bytes));
        }
    }
    let mut out = String::new();
    let s = &mut out;
    match &e.body {
        Body::Note {
            atrs,
            answer,
            text,
            view,
            told,
            ..
        } => {
            if let Some(t) = told {
                s.push_str(&format!(
                    "{}:\n{}",
                    t.title,
                    decode::to_text(&t.fields, &t.source)
                ));
            }
            match view {
                Some(View::Tree { source, tree }) if !source.is_empty() => {
                    section(s, text, source, Some(vec![tree.clone()]));
                }
                Some(v) => s.push_str(&format!("{text}\n{}", v.text())),
                None => {}
            }
            for (whose, atr) in atrs {
                let title = if whose.is_empty() {
                    "ATR".to_string()
                } else {
                    format!("ATR of {whose}")
                };
                section(s, &title, atr, Some(decode::atr(atr)));
            }
            if let Some(r) = answer {
                section(s, "Whole answer", r, Some(decode::response(r)));
            }
        }
        Body::Exchange {
            channel,
            sent,
            reply,
            verdict,
            plain,
            decoded,
            via,
            ..
        } => {
            let iso = *channel == Channel::Card;
            if let Some(v) = via {
                s.push_str(&format!("Reader: {} ({})\n", v.alias, v.reader));
            }
            if let Some(clear) = plain {
                section(s, PLAIN, clear, Some(decode::command(clear)));
            }
            let title = command_title(plain.is_some());
            section(s, title, sent, iso.then(|| decode::command(sent)));
            match reply {
                Ok(r) => {
                    let fs = answer_fields(sent, r, iso, decoded);
                    section(s, "Answer", r, (!fs.is_empty()).then_some(fs));
                }
                Err(why) => s.push_str(&format!("\nAnswer: {why}\n")),
            }
            let data = reply.as_deref().map(|r| answer_data(r, iso)).ok();
            for d in elsewhere(decoded, data) {
                let title = format!("Decoded by {}", d.by);
                section(s, &title, &d.source, Some(vec![d.tree.clone()]));
            }
            if let Verdict::Failed(why) = verdict {
                s.push_str(&format!("\n{why}\n"));
            }
        }
    }
    out
}

/// The field hovered in a section of the detail, so that its bytes light up in the section's
/// dump: kept in egui's memory from one frame to the next.
struct Hover {
    id: Id,
    /// The field hovered in the frame before (what a dump drawn before the fields shows).
    before: Option<Span>,
}

impl Hover {
    /// Starts the frame for section `salt`: forgets the field hovered, which the rows set again
    /// while the pointer is on one.
    fn new(ui: &Ui, salt: impl std::hash::Hash + std::fmt::Debug) -> Hover {
        let id = Id::new(("detail hover", salt));
        let before = ui.data_mut(|d| d.remove_temp::<Span>(id));
        Hover { id, before }
    }

    fn set(&self, ui: &Ui, at: Span) {
        ui.data_mut(|d| d.insert_temp(self.id, at));
    }

    /// The field hovered in this frame, after the rows are drawn.
    fn now(&self, ui: &Ui) -> Option<Span> {
        ui.data(|d| d.get_temp::<Span>(self.id))
    }
}

/// Fields decoded from `source`, as a table: bytes or bits, name (its standard's clause on
/// hover), meaning. Hovering a row lights its bytes up in the section's dump.
fn fields(ui: &mut Ui, p: &Palette, hover: &Hover, fs: &[Field], source: &[u8], bytes: Color32) {
    // Measured outside the grid: inside, the width is the cell's.
    let most = if ui.available_width() < NARROW {
        BYTES_SHOWN_NARROW
    } else {
        BYTES_SHOWN
    };
    // Fields that aren't bytes (a reader's state, its attributes) leave the bytes' column
    // out, rather than an empty one before them.
    fn any_bytes(fs: &[Field]) -> bool {
        fs.iter()
            .any(|f| f.at != Span::None || any_bytes(&f.children))
    }
    let with_bytes = any_bytes(fs);
    egui::Grid::new(hover.id.with("grid"))
        .num_columns(if with_bytes { 3 } else { 2 })
        .spacing([14.0, 3.0])
        .striped(true)
        .show(ui, |ui| {
            for f in fs {
                row(ui, p, hover, f, source, (0, most, with_bytes), bytes);
            }
        });
}

fn row(
    ui: &mut Ui,
    p: &Palette,
    hover: &Hover,
    f: &Field,
    source: &[u8],
    (depth, most, with_bytes): (usize, usize, bool),
    bytes: Color32,
) {
    let text = f.at.text(source);
    let b_rect = if with_bytes {
        let b = ui.label(RichText::new(shorten(&text, most)).monospace().color(bytes));
        let b_rect = b.rect;
        match f.at.bits(source) {
            // A bit field: its bits, and their value.
            Some((digits, value)) => {
                let value = value.map(|v| format!("= {v} (0x{v:X})"));
                copy_tooltip(b, &digits, value.as_deref());
            }
            None => copy_tooltip(b, &text, None),
        }
        Some(b_rect)
    } else {
        None
    };
    let name = ui
        .horizontal(|ui| {
            ui.add_space(depth as f32 * 14.0);
            let r = ui.label(RichText::new(&f.name).strong());
            if f.reference.is_empty() {
                r
            } else {
                r.on_hover_text(f.reference.as_ref())
            }
        })
        .inner;
    let meaning = ui.add(
        egui::Label::new(RichText::new(f.shown()).color(meaning_color(p, f)))
            .wrap()
            .selectable(true),
    );
    // The whole row, from its bytes to the table's right edge.
    let mut rect = name.rect.union(meaning.rect);
    if let Some(b) = b_rect {
        rect = rect.union(b);
    }
    rect.max.x = rect.max.x.max(ui.max_rect().max.x);
    if f.at != Span::None && ui.rect_contains_pointer(rect) {
        hover.set(ui, f.at);
    }
    ui.end_row();
    if depth < decode::MAX_DEPTH {
        for c in &f.children {
            row(
                ui,
                p,
                hover,
                c,
                source,
                (depth + 1, most, with_bytes),
                bytes,
            );
        }
    }
}

fn meaning_color(p: &Palette, f: &Field) -> Color32 {
    if f.problem.is_some() {
        p.err
    } else if f.name == decode::SW && !f.meaning.starts_with("Normal") {
        p.warn
    } else {
        p.text
    }
}

/// Hovering `shown` (bytes, maybe shortened) opens a tooltip with the bytes whole (or a bit
/// field's bits, with `extra` their value) and a Copy button, which copies them as shown there
/// (hex or binary, spaced). The button keeps the tooltip open while the pointer moves onto it.
/// A row without bytes gets none.
fn copy_tooltip(shown: egui::Response, bytes: &str, extra: Option<&str>) {
    if bytes.is_empty() {
        return;
    }
    let copied_at = shown.id.with("copied");
    shown.on_hover_ui(|ui| {
        ui.label(RichText::new(bytes).monospace());
        if let Some(x) = extra {
            ui.label(RichText::new(x).monospace());
        }
        copy_button(ui, bytes, copied_at);
    });
}

/// The first bytes of a long run, with "…".
fn shorten(bytes: &str, most: usize) -> String {
    let chars = (3 * most).saturating_sub(1);
    match bytes.get(..chars) {
        Some(head) if bytes.len() > chars => format!("{head} …"),
        _ => bytes.to_string(),
    }
}

/// A hex dump of `bytes`, the bytes of `lit` (a field hovered) lit up.
fn dump(ui: &mut Ui, p: &Palette, bytes: &[u8], color: Color32, lit: Option<Span>) {
    let text = iso::hexdump(bytes);
    let job = highlighted(
        ui,
        bytes,
        text.trim_end(),
        dump_cell,
        color,
        lit.map(|s| (s, p.selection)),
    );
    ui.add(egui::Label::new(job).selectable(true));
}

/// Where byte `i` lies in `iso::hexdump`'s text: its two hex digits (the ASCII column isn't
/// lit). Each row of 16 bytes is "0000  " then 16 cells of 3 characters, a space after the
/// eighth, then a space and the 16 characters, then a newline: 73 characters and a newline.
fn dump_cell(i: usize) -> (usize, usize) {
    let (row, col) = (i / 16, i % 16);
    let row_start = row * (6 + 16 * 3 + 1 + 1 + 16 + 1);
    (row_start + 6 + col * 3 + usize::from(col >= 8), 2)
}

/// `text` (the hex of `bytes`, laid out so that byte `i`'s digits are at `cell(i)`) in
/// monospace, with the bytes of `lit` on a background of its colour.
fn highlighted(
    ui: &Ui,
    bytes: &[u8],
    text: &str,
    cell: impl Fn(usize) -> (usize, usize),
    color: Color32,
    lit: Option<(Span, Color32)>,
) -> LayoutJob {
    let font = TextStyle::Monospace.resolve(ui.style());
    let plain = TextFormat::simple(font.clone(), color);
    let mut job = LayoutJob::default();
    // The lit stretches of text: each byte's digits, and the spaces between two lit bytes of
    // a row.
    let mut lit_at: Vec<(usize, usize)> = Vec::new();
    let mut bg = Color32::TRANSPARENT;
    if let Some((span, colour)) = lit {
        bg = colour;
        let part = span.slice(bytes);
        let first = decode::offset_in(bytes, part);
        for i in first..first + part.len() {
            let (from, n) = cell(i);
            let to = (from + n).min(text.len());
            match lit_at.last_mut() {
                // Next to the last one: one space, or two in the middle of a dump's row.
                Some(last) if from > last.1 && from - last.1 <= 2 => last.1 = to,
                _ => lit_at.push((from, to)),
            }
        }
    }
    let mut done = 0;
    for (from, to) in lit_at {
        if from < done || to <= from || !text.is_char_boundary(from) || !text.is_char_boundary(to) {
            continue;
        }
        job.append(&text[done..from], 0.0, plain.clone());
        job.append(
            &text[from..to],
            0.0,
            TextFormat {
                background: bg,
                ..TextFormat::simple(font.clone(), color)
            },
        );
        done = to;
    }
    job.append(&text[done..], 0.0, plain);
    job
}

/// An exchange's times, after its number: the card's, and through a phone the round trip with
/// the network apart, the card's being the phone's measure (phone link §6, `us`), zero when the
/// phone answered alone.
pub(super) fn exchange_times(
    took: std::time::Duration,
    round_trip: Option<std::time::Duration>,
) -> String {
    let ms = |d: std::time::Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
    match round_trip {
        Some(all) if took.is_zero() => format!(
            "  ·  the phone answered alone  ·  {} in all, with the network",
            ms(all)
        ),
        Some(all) => format!(
            "  ·  {} at the card, by the phone  ·  {} in all, with the network",
            ms(took),
            ms(all)
        ),
        None => format!("  ·  {} ms", took.as_millis()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An exchange through a phone gives the card's time, the phone's measure, and the round
    /// trip with the network; one the phone answered alone says so. A PC/SC reader's has one
    /// time, as before.
    #[test]
    fn an_exchange_through_a_phone_tells_the_card_s_time_and_the_round_trip() {
        use std::time::Duration;
        let us = Duration::from_micros;
        assert_eq!(
            exchange_times(us(3_200), Some(us(52_430))),
            "  ·  3.2 ms at the card, by the phone  ·  52.4 ms in all, with the network"
        );
        assert_eq!(
            exchange_times(Duration::ZERO, Some(us(80_000))),
            "  ·  the phone answered alone  ·  80.0 ms in all, with the network"
        );
        assert_eq!(exchange_times(us(12_900), None), "  ·  12 ms");
    }

    #[test]
    fn long_byte_runs_are_shortened_on_a_byte_boundary() {
        assert_eq!(shorten("3B 88", BYTES_SHOWN), "3B 88");
        let long = vec!["AA"; 20].join(" ");
        let s = shorten(&long, BYTES_SHOWN);
        assert!(s.ends_with("AA …"), "{s}");
        assert_eq!(s.matches("AA").count(), 8);
        // In a narrow pane, 4.
        let s = shorten(&long, BYTES_SHOWN_NARROW);
        assert_eq!(s, "AA AA AA AA …");
        assert_eq!(shorten("AA AA AA AA", BYTES_SHOWN_NARROW), "AA AA AA AA");
    }

    #[test]
    fn a_dump_cell_is_where_hexdump_writes_the_byte() {
        let bytes: Vec<u8> = (0u8..40).collect();
        let text = iso::hexdump(&bytes);
        for (i, b) in bytes.iter().enumerate() {
            let (at, n) = dump_cell(i);
            assert_eq!(&text[at..at + n], format!("{b:02X}"), "byte {i}");
        }
    }

    fn entry(body: Body) -> Entry {
        Entry {
            id: 1,
            at: crate::app::local_time::tests::sunday(),
            body,
        }
    }

    #[test]
    fn the_copied_detail_of_an_atr_is_its_decoded_fields() {
        let atr = crate::demo::ATR.to_vec();
        let e = entry(Body::Note {
            level: super::super::transcript::Level::Info,
            text: "Connected".into(),
            atrs: vec![("Demo Reader 0".into(), atr.clone())],
            answer: None,
            view: None,
            told: None,
        });
        let text = detail_text(&e);
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(format!("ATR of Demo Reader 0: {}", hex(&atr)).as_str())
        );
        assert_eq!(
            &text[text.find('\n').unwrap_or(0) + 1..],
            decode::to_text(&decode::atr(&atr), &atr)
        );
        let ts = lines.next().unwrap_or_default();
        assert!(ts.starts_with("3B "), "{ts}");
        assert!(ts.contains("TS") && ts.contains("[ISO/IEC 7816-3"), "{ts}");
        // Sub-fields are indented under their parent.
        assert!(
            text.lines()
                .any(|l| l.contains("    ") && !l.starts_with(' ')),
            "{text}"
        );
    }

    #[test]
    fn the_copied_detail_of_an_exchange_has_both_sides_and_the_failure() {
        let e = entry(Body::Exchange {
            channel: Channel::Card,
            sent: vec![0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00],
            reply: Ok(vec![0x6A, 0x82]),
            took: None,
            verdict: Verdict::Failed("Compare error!".into()),
            plain: None,
            round_trip: None,
            decoded: Vec::new(),
            via: None,
        });
        let text = detail_text(&e);
        assert!(
            text.starts_with("Command: 00 A4 00 00 02 3F 00\n"),
            "{text}"
        );
        assert!(text.contains("\nAnswer: 6A 82\n"), "{text}");
        assert!(text.contains(decode::SW), "{text}");
        assert!(text.ends_with("\nCompare error!\n"), "{text}");
        // An escape to the reader is only its bytes.
        let escape = entry(Body::Exchange {
            channel: Channel::Escape,
            sent: vec![0x01, 0x02],
            reply: Err("no answer".into()),
            took: None,
            verdict: Verdict::Unchecked,
            plain: None,
            round_trip: None,
            decoded: Vec::new(),
            via: None,
        });
        assert_eq!(
            detail_text(&escape),
            "Command: 01 02\n\nAnswer: no answer\n"
        );
        // In a script with several readers, the alias and the reader come first.
        let sam = entry(Body::Exchange {
            channel: Channel::Escape,
            sent: vec![0x01, 0x02],
            reply: Err("no answer".into()),
            took: None,
            verdict: Verdict::Unchecked,
            plain: None,
            round_trip: None,
            decoded: Vec::new(),
            via: Some(super::super::transcript::Via {
                alias: "sam".into(),
                reader: "SAM Reader 0".into(),
            }),
        });
        assert!(
            detail_text(&sam).starts_with("Reader: sam (SAM Reader 0)\n\nCommand: 01 02\n"),
            "{}",
            detail_text(&sam)
        );
    }
}
