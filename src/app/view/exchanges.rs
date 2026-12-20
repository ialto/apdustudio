// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The exchanges: their toolbar and their list.

use super::*;

impl ApduStudio {
    pub(super) fn exchanges(&mut self, ui: &mut Ui, p: &Palette) {
        ui.horizontal(|ui| {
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
                ui.checkbox(&mut self.filter.problems_only, "Problems only")
                    .on_hover_text(
                        "Failed exchanges, unexpected answers, status words other than 9000 \
                         and 61xx, warnings and errors",
                    );
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter.text)
                        .hint_text("Find: hex or text")
                        .desired_width(150.0),
                )
                .on_hover_text(
                    "Shows the exchanges and notes holding this (spaces and case don't count)",
                );
            });
        });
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

    /// The entries, drawn only where visible (a session may hold thousands).
    pub(super) fn exchange_list(&mut self, ui: &mut Ui, p: &Palette) {
        let font = FontId::monospace(12.5);
        let line_h = ui.fonts_mut(|f| f.row_height(&font));
        let gap = 6.0;
        let filter = self.filter.clone();
        let shown: Vec<&Entry> = self
            .transcript
            .entries()
            .filter(|e| filter.matches(e))
            .collect();
        // A line with the day above the first entry shown of each day.
        let days = day_lines(&shown);
        let heights: Vec<f32> = shown
            .iter()
            .zip(&days)
            .map(|(e, day)| (entry_lines(e) + usize::from(day.is_some())) as f32 * line_h + gap)
            .collect();
        let total: f32 = heights.iter().sum();
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("exchanges")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_viewport(ui, |ui, viewport| {
                ui.set_height(total);
                let origin = ui.min_rect().min;
                let width = ui.available_width();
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
                    paint_entry(ui, e, rect, &font, line_h, p);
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

/// One entry of the list: time, then what was sent and what came back, or the note.
fn paint_entry(ui: &Ui, e: &Entry, rect: Rect, font: &FontId, line_h: f32, p: &Palette) {
    let painter = ui.painter_at(rect);
    let x = rect.left() + 6.0;
    let y = rect.top() + 3.0;
    let time = e.at.time();
    let indent = " ".repeat(time.len() + 2);
    match &e.body {
        Body::Note { level, text, .. } => {
            let color = match level {
                Level::Info => p.text,
                Level::Warning => p.warn,
                Level::Error => p.err,
                Level::Console => p.sent,
            };
            for (k, l) in text.lines().enumerate() {
                let lead = if k == 0 {
                    format!("{time}  ")
                } else {
                    indent.clone()
                };
                let prompt = match (level, k) {
                    (Level::Console, 0) => "js> ",
                    (Level::Console, _) => "    ",
                    _ => "",
                };
                let job = line_job(&[(&lead, p.weak), (prompt, p.weak), (l, color)], font);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                painter.galley(egui::pos2(x, y + k as f32 * line_h), g, p.text);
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
            let sent_hex = list_hex(sent);
            let tag = format!("   {}", exchange_label(*channel, via.as_ref()));
            let job = line_job(
                &[
                    (&format!("{time}  "), p.weak),
                    ("> ", p.weak),
                    (&sent_hex, p.sent),
                    (&tag, p.weak),
                ],
                font,
            );
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(egui::pos2(x, y), g, p.text);

            let (got, got_color) = match reply {
                Ok(r) => (list_hex(r), p.text),
                Err(why) => (why.clone(), p.err),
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
            let meaning = match (reply, verdict) {
                (Ok(r), Verdict::Unchecked | Verdict::Passed) => iso::sw_of(r)
                    .and_then(|(_, _, m)| m)
                    .map(|m| format!("   · {m}"))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            let meaning_color = match (reply, verdict) {
                (Ok(r), Verdict::Unchecked) => match iso::level_of(r) {
                    Some(iso::SwLevel::Warning) => p.warn,
                    Some(iso::SwLevel::Error) => p.err,
                    _ => p.weak,
                },
                _ => p.weak,
            };
            let job = line_job(
                &[
                    (&indent, p.weak),
                    ("< ", p.weak),
                    (&got, got_color),
                    (&ms, p.weak),
                    (&check, check_color),
                    (&meaning, meaning_color),
                ],
                font,
            );
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(egui::pos2(x, y + line_h), g, p.text);
        }
    }
}
