// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The exchanges: their toolbar and their list.

use super::*;

/// The exchanges' filter of problems.
const PROBLEMS_ONLY: &str = "Problems only";

/// The narrowest Find field beside the toolbar's buttons: narrower, it takes a row of its own.
const FIND_LEAST: f32 = 100.0;

impl ApduStudio {
    pub(super) fn exchanges(&mut self, ui: &mut Ui, p: &Palette) {
        let bounds = ui.max_rect();
        // Find and Problems only go to a second row when they don't fit beside the buttons
        // (Find shrank onto the title).
        let mut below = false;
        let row = ui.horizontal(|ui| {
            ui.label(RichText::new("Exchanges").strong());
            let total = self.transcript.len();
            let count = if self.filter.is_active() {
                let shown = self
                    .transcript
                    .entries()
                    .filter(|e| self.filter.matches(e))
                    .count();
                format!("{shown} of {total}")
            } else {
                format!("{total}")
            };
            ui.label(RichText::new(count).color(p.weak));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    self.transcript.clear();
                }
                if ui
                    .button("Save...")
                    .on_hover_text(
                        "Save the exchanges shown in a file: as text, or as JSON lines (.jsonl)",
                    )
                    .clicked()
                {
                    self.save_exchanges();
                }
                if ui
                    .button("Copy")
                    .on_hover_text("Copy the exchanges shown, as text")
                    .clicked()
                {
                    ui.ctx().copy_text(self.transcript.to_text_of(&self.filter));
                }
                self.decoders_button(ui, p);
                let problems = checkbox_width(ui, PROBLEMS_ONLY);
                let spacing = ui.spacing().item_spacing.x;
                let left = ui.available_width() - problems - spacing;
                if left >= FIND_LEAST {
                    self.problems_only(ui);
                    self.find_field(ui, left.min(150.0));
                } else {
                    below = true;
                }
            });
        });
        self.check_fit("the exchanges' toolbar", bounds, row.response.rect);
        if below {
            ui.horizontal(|ui| {
                let problems = checkbox_width(ui, PROBLEMS_ONLY);
                let spacing = ui.spacing().item_spacing.x;
                self.find_field(ui, (ui.available_width() - problems - spacing).min(320.0));
                self.problems_only(ui);
            });
        }
        ui.add_space(2.0);
        let selected = self
            .transcript
            .selected
            .and_then(|id| self.transcript.entries().find(|e| e.id == id))
            .cloned();
        if let Some(e) = selected {
            egui::Panel::bottom("detail")
                .resizable(true)
                .default_size(250.0)
                .min_size(110.0)
                .frame(
                    Frame::new()
                        .fill(p.panel)
                        .inner_margin(Margin::same(8))
                        .stroke(Stroke::new(1.0, p.border)),
                )
                .show(ui, |ui| self.detail(ui, p, &e));
        }
        self.exchange_list(ui, p);
    }

    fn problems_only(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.filter.problems_only, PROBLEMS_ONLY)
            .on_hover_text(
                "Failed exchanges, unexpected answers, status words other than 9000 and 61xx, \
                 warnings and errors",
            );
    }

    fn find_field(&mut self, ui: &mut Ui, width: f32) {
        ui.add(
            egui::TextEdit::singleline(&mut self.filter.text)
                .hint_text("Find: hex or text")
                .desired_width(width),
        )
        .on_hover_text("Shows the exchanges and notes holding this (spaces and case don't count)");
    }

    /// The entries, drawn only where visible (a session may hold thousands).
    pub(super) fn exchange_list(&mut self, ui: &mut Ui, p: &Palette) {
        let font = FontId::monospace(12.5);
        let line_h = ui.fonts_mut(|f| f.row_height(&font));
        let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        let gap = 6.0;
        let filter = self.filter.clone();
        let shown: Vec<&Entry> = self
            .transcript
            .entries()
            .filter(|e| filter.matches(e))
            .collect();
        // Nothing shown of what there is: why, and how to see it all (the pane stayed blank).
        if shown.is_empty() && filter.is_active() && self.transcript.len() > 0 {
            ui.add_space(6.0);
            ui.label(RichText::new(nothing_found(&filter, self.transcript.len())).color(p.weak));
        }
        // A line with the day above the first entry shown of each day.
        let days = day_lines(&shown);
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("exchanges")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_viewport(ui, |ui, viewport| {
                let width = ui.available_width();
                // The characters a line holds, between the margins: long text wraps within.
                let cols = ((width - 12.0) / char_w).floor().max(0.0) as usize;
                let heights: Vec<f32> = shown
                    .iter()
                    .zip(&days)
                    .map(|(e, day)| {
                        (entry_lines(e, cols) + usize::from(day.is_some())) as f32 * line_h + gap
                    })
                    .collect();
                let total: f32 = heights.iter().sum();
                ui.set_height(total);
                let origin = ui.min_rect().min;
                let mut y = 0.0;
                for ((e, h), day) in shown
                    .iter()
                    .copied()
                    .zip(heights.iter().copied())
                    .zip(&days)
                {
                    if y + h < viewport.min.y {
                        y += h;
                        continue;
                    }
                    if y > viewport.max.y {
                        break;
                    }
                    let mut rect =
                        Rect::from_min_size(origin + Vec2::new(0.0, y), Vec2::new(width, h));
                    if let Some(day) = day {
                        let job = line_job(&[(day, p.weak)], &font);
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter()
                            .galley(rect.min + Vec2::new(6.0, 3.0), g, p.weak);
                        rect.min.y += line_h;
                    }
                    // A note with nothing to decode would show its own text again: not selectable.
                    let sense = if e.body.has_detail() {
                        Sense::click()
                    } else {
                        Sense::hover()
                    };
                    let resp = ui.interact(rect, ui.id().with(("entry", e.id)), sense);
                    if self.transcript.selected == Some(e.id) {
                        ui.painter().rect_filled(rect, 2.0, p.selection);
                    } else if resp.hovered() && e.body.has_detail() {
                        ui.painter().rect_filled(rect, 2.0, p.stripe);
                    }
                    paint_entry(ui, e, rect, (&font, line_h, cols), p);
                    if resp.clicked() {
                        clicked = Some(e.id);
                    }
                    y += h;
                }
            });
        if let Some(id) = clicked {
            self.transcript.selected = if self.transcript.selected == Some(id) {
                None
            } else {
                Some(id)
            };
        }
    }
}

/// What the list says when `filter` shows none of its `total` entries.
fn nothing_found(filter: &Filter, total: usize) -> String {
    let text = filter.text.trim();
    let all = if total == 1 {
        "the one there is".to_string()
    } else {
        format!("all {total}")
    };
    match (text.is_empty(), filter.problems_only) {
        (false, false) => format!("Nothing holds \"{text}\". Clear the search to see {all}."),
        (false, true) => format!(
            "No problem holds \"{text}\". Clear the search, or untick Problems only, to see {all}."
        ),
        _ => format!("No problems: nothing failed or warned. Untick Problems only to see {all}."),
    }
}

/// One entry of the list: time, then what was sent and what came back, or the note; in
/// `font`, `line_h` high, `cols` characters wide (`entry_lines`).
fn paint_entry(
    ui: &Ui,
    e: &Entry,
    rect: Rect,
    (font, line_h, cols): (&FontId, f32, usize),
    p: &Palette,
) {
    let painter = ui.painter_at(rect);
    let x = rect.left() + 6.0;
    let y = rect.top() + 3.0;
    let time = e.at.time();
    let indent = " ".repeat(TIME_LEAD);
    let width = cols.saturating_sub(TIME_LEAD);
    let row = |k: usize, pieces: &[(&str, Color32)]| {
        let g = ui.fonts_mut(|f| f.layout_job(line_job(pieces, font)));
        painter.galley(egui::pos2(x, y + k as f32 * line_h), g, p.text);
    };
    match &e.body {
        Body::Note { level, text, .. } => {
            let color = match level {
                Level::Info => p.text,
                Level::Warning => p.warn,
                Level::Error => p.err,
                Level::Console => p.sent,
            };
            let width = width.saturating_sub(prompt_len(*level));
            let mut k = 0;
            for (n, l) in text.lines().enumerate() {
                for (m, piece) in wrapped(l, width).into_iter().enumerate() {
                    let first = n == 0 && m == 0;
                    let lead = if first {
                        format!("{time}  ")
                    } else {
                        indent.clone()
                    };
                    let prompt = match level {
                        Level::Console if first => "js> ",
                        Level::Console => "    ",
                        _ => "",
                    };
                    row(k, &[(&lead, p.weak), (prompt, p.weak), (piece, color)]);
                    k += 1;
                }
            }
        }
        Body::Exchange {
            channel,
            sent,
            reply,
            took,
            verdict,
            via,
            ..
        } => {
            let tag = format!("   {}", exchange_label(*channel, via.as_ref()));
            let room = width.saturating_sub(2);
            let (sent_hex, tag, _) = fit_line(sent, 0, ("", &tag, ""), room);
            row(
                0,
                &[
                    (&format!("{time}  "), p.weak),
                    ("> ", p.weak),
                    (&sent_hex, p.sent),
                    (&tag, p.weak),
                ],
            );
            // Under the time, the exchange's number: the one a phone shows with the command.
            let number = number_lead(e.id, time.len());
            let r = match reply {
                Ok(r) => r,
                Err(why) => {
                    // Why it got no answer, and its check: wrapped, under the "< ".
                    let under = format!("{indent}  ");
                    let line = error_line(why, *took, verdict);
                    for (k, piece) in wrapped(&line, width.saturating_sub(2)).iter().enumerate() {
                        let lead: &[(&str, Color32)] = if k == 0 {
                            &[(&number, p.weak), ("< ", p.weak)]
                        } else {
                            &[(&under, p.weak)]
                        };
                        let pieces: Vec<(&str, Color32)> =
                            lead.iter().copied().chain([(*piece, p.err)]).collect();
                        row(1 + k, &pieces);
                    }
                    return;
                }
            };
            let ms = took
                .map(|d| format!("   {} ms", d.as_millis()))
                .unwrap_or_default();
            let (check, check_color) = match verdict {
                Verdict::Unchecked => (String::new(), p.weak),
                Verdict::Passed => ("   ok".to_string(), p.ok),
                Verdict::Failed(why) => (format!("   FAIL  {}", why.replace('\n', " ")), p.err),
            };
            // The status word's meaning, when the check doesn't already say why it failed. With
            // nothing to compare it with, it takes its category's colour: amber for a warning,
            // red for an error. An answer that matched the expected one stays plain.
            let meaning = match verdict {
                Verdict::Unchecked | Verdict::Passed => iso::sw_of(r)
                    .and_then(|(_, _, m)| m)
                    .map(|m| format!("   · {m}"))
                    .unwrap_or_default(),
                Verdict::Failed(_) => String::new(),
            };
            let (got, check, meaning) = fit_line(r, 2, (&ms, &check, &meaning), room);
            let meaning_color = match (verdict, iso::level_of(r)) {
                (Verdict::Unchecked, Some(iso::SwLevel::Warning)) => p.warn,
                (Verdict::Unchecked, Some(iso::SwLevel::Error)) => p.err,
                _ => p.weak,
            };
            row(
                1,
                &[
                    (&number, p.weak),
                    ("< ", p.weak),
                    (&got, p.text),
                    (&ms, p.weak),
                    (&check, check_color),
                    (&meaning, meaning_color),
                ],
            );
        }
    }
}
