// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The Script panel of a `.apdu` script: the run's controls, the rows and the row editor.

use super::*;

/// The row editor's field for a row's description.
const DESCRIPTION: &str = "Description";

impl ApduStudio {
    pub(super) fn scenario_panel(&mut self, ui: &mut Ui, p: &Palette) {
        let idle = self.idle();
        let bounds = ui.max_rect();
        let row = ui.horizontal(|ui| {
            ui.label(RichText::new("Script").strong());
            let name = self
                .file
                .as_ref()
                .and_then(|f| f.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(none)".into());
            let marker = if self.scenario_modified { " *" } else { "" };
            let path = self
                .file
                .as_ref()
                .map(|f| f.display().to_string())
                .unwrap_or_default();
            // The buttons first, the name in what they leave, cut short with "…" (a long name
            // ran under the buttons and widened the pane).
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(!self.running, egui::Button::new("Save"))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.save_current();
                }
                // The Recent list, right of Open... (the layout runs right to left).
                let mut recent = None;
                ui.add_enabled_ui(idle && !self.settings.recent.is_empty(), |ui| {
                    egui::ComboBox::from_id_salt("recent")
                        .width(24.0)
                        .selected_text("")
                        .show_ui(ui, |ui| {
                            for f in &self.settings.recent {
                                let name = f
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| f.display().to_string());
                                if ui
                                    .selectable_label(false, name)
                                    .on_hover_text(f.display().to_string())
                                    .clicked()
                                {
                                    recent = Some(f.clone());
                                }
                            }
                        })
                        .response
                        .on_hover_text("Recent scripts");
                });
                if ui
                    .add_enabled(idle, egui::Button::new("Open..."))
                    .on_hover_text("Ctrl+O")
                    .clicked()
                {
                    self.do_open_file();
                }
                if let Some(f) = recent {
                    self.open_recent(f);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(format!("{name}{marker}")).color(p.weak))
                            .truncate(),
                    )
                    .on_hover_text(path);
                });
            });
        });
        self.check_fit("the script's header", bounds, row.response.rect);
        ui.add_space(4.0);
        self.run_controls(ui, p, idle);
        ui.add_space(4.0);
        if self.js.is_some() {
            self.js_panel(ui, p, idle);
            return;
        }
        // The list takes the height the editor below leaves. The editor's height depends on
        // the selection, so it is measured: when it changed, the frame is laid out again before
        // it is shown, so the list never shows at the wrong height for a frame.
        let top = ui.cursor().top();
        let table_h = (ui.available_height() - self.scenario_layout.below).max(80.0);
        let list = Frame::new()
            .fill(p.field)
            .stroke(Stroke::new(1.0, p.border))
            .show(ui, |ui| {
                // The whole width, whatever the content: an empty list holds one short line.
                ui.set_min_width(ui.available_width());
                ui.set_min_height(table_h);
                ui.set_max_height(table_h);
                self.rows(ui, p, idle);
            })
            .response
            .rect;
        ui.add_space(6.0);
        // The editor's own rect: the panel's area always reaches the panel's bottom.
        let content_bottom = ui.scope(|ui| self.row_editor(ui, p)).response.rect.bottom();
        let below = content_bottom - top - table_h;
        if (below - self.scenario_layout.below).abs() > 0.5 {
            ui.ctx().request_discard("scenario editor height");
        }
        self.scenario_layout = crate::app::ScenarioLayout {
            below,
            list,
            panel: ui.max_rect(),
            content_bottom,
        };
    }

    pub(super) fn run_controls(&mut self, ui: &mut Ui, p: &Palette, idle: bool) {
        let js = self.js.as_ref().map(|j| j.error.is_none());
        let has = js.unwrap_or(!self.scenario.commands.is_empty());
        // The last run's counts: passed, warnings, failed.
        let count = |m: Mark| {
            self.row_results
                .iter()
                .flatten()
                .filter(|r| r.mark == m)
                .count()
        };
        let (ok, warn, ko) = (
            count(Mark::Passed),
            count(Mark::Warning),
            count(Mark::Failed),
        );
        let mut counts = Vec::new();
        if ok + warn + ko > 0 {
            counts.push((format!("{ok} passed"), p.ok));
            if warn > 0 {
                let s = if warn == 1 { "" } else { "s" };
                counts.push((format!("{warn} warning{s}"), p.warn));
            }
            let color = if ko > 0 { p.err } else { p.weak };
            counts.push((format!("{ko} failed"), color));
        }
        let mut below = false;
        let bounds = ui.max_rect();
        let row = ui.horizontal(|ui| {
            if ui
                .add_enabled(idle && has, egui::Button::new("Run"))
                .on_hover_text("Run the whole script (F5)")
                .clicked()
            {
                if js.is_some() {
                    self.start_js_run();
                } else {
                    self.start_run();
                }
            }
            if ui
                .add_enabled(idle && has && js.is_none(), egui::Button::new("Step"))
                .on_hover_text("Send the selected command and select the next (F6)")
                .clicked()
            {
                self.step_selected();
            }
            if ui
                .add_enabled(self.running, egui::Button::new("Stop"))
                .on_hover_text("Esc")
                .clicked()
            {
                self.stop_requested = true;
            }
            ui.label(RichText::new("Iterations").color(p.weak));
            ui.add_enabled(
                idle,
                egui::TextEdit::singleline(&mut self.repeat_count)
                    .desired_width(40.0)
                    .horizontal_align(Align::RIGHT),
            );
            self.repeat_count.retain(|c| c.is_ascii_digit());
            self.repeat_count.truncate(6);
            // The counts on the right, or under the buttons when the pane is too narrow for
            // them: they ran over the Iterations field.
            let need = counts
                .iter()
                .map(|(t, _)| label_width(ui, t.as_str()))
                .sum::<f32>();
            if need <= ui.available_width() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (text, color) in counts.iter().rev() {
                        ui.label(RichText::new(text).color(*color));
                    }
                });
            } else {
                below = true;
            }
        });
        self.check_fit("the run's controls", bounds, row.response.rect);
        if below {
            ui.horizontal(|ui| {
                for (text, color) in &counts {
                    ui.label(RichText::new(text).color(*color));
                }
            });
        }
    }

    /// The scenario's commands, two lines each: the command and its expected answer and last
    /// result; then the description.
    pub(super) fn rows(&mut self, ui: &mut Ui, p: &Palette, idle: bool) {
        let font = FontId::monospace(12.5);
        let small = FontId::proportional(11.5);
        let line_h = ui.fonts_mut(|f| f.row_height(&font));
        let row_h = line_h * 2.0 + 6.0;
        let n = self.scenario.commands.len();
        if n == 0 {
            ui.add_space(8.0);
            ui.label(
                RichText::new("  Open a script (.apdu or .js), or Add a command.").color(p.weak),
            );
            return;
        }
        let running_row = if self.running { Some(self.index) } else { None };
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("rows")
            .auto_shrink([false, false])
            .show_rows(ui, row_h, n, |ui, range| {
                for i in range {
                    let Some(c) = self.scenario.commands.get(i) else {
                        break;
                    };
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let bg = if i == self.index {
                        p.selection
                    } else if i % 2 == 1 {
                        p.stripe
                    } else {
                        p.field
                    };
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 0.0, bg);
                    if running_row == Some(i) {
                        painter.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(3.0, row_h)),
                            0.0,
                            p.accent,
                        );
                    }
                    let x0 = rect.left() + 8.0;
                    let y1 = rect.top() + 3.0;
                    let y2 = y1 + line_h;
                    painter.text(
                        egui::pos2(x0, y1),
                        Align2::LEFT_TOP,
                        format!("{:3}", i + 1),
                        font.clone(),
                        p.weak,
                    );
                    // Right side first (the last result, the expected answer); the command and
                    // the description take what is left beside them, ending with "…" if longer.
                    let right = rect.right() - 8.0;
                    let mut line1_end = right;
                    let mut line2_end = right;
                    if let Some(Some(r)) = self.row_results.get(i) {
                        let (mark, color) = match r.mark {
                            Mark::Passed => ("ok", p.ok),
                            Mark::Warning => ("warn", p.warn),
                            Mark::Failed => ("fail", p.err),
                        };
                        let used = painter.text(
                            egui::pos2(right, y1),
                            Align2::RIGHT_TOP,
                            format!("{mark} {}", r.short),
                            font.clone(),
                            color,
                        );
                        line1_end = used.left() - 12.0;
                    }
                    if let Some(e) = &c.expected {
                        // The bytes in monospace, lined up as the command's are. Beside the
                        // description, neither always gives way: the shorter keeps its whole
                        // width, two long ones share the line; the bytes give way in their
                        // middle, the status word and the tag kept, the description at its end.
                        let mono = FontId::monospace(small.size);
                        let char_w = painter
                            .layout_no_wrap("0".into(), mono.clone(), p.weak)
                            .size()
                            .x
                            .max(1.0);
                        let label_w = painter
                            .layout_no_wrap("expect".into(), small.clone(), p.weak)
                            .size()
                            .x
                            + 4.0;
                        let description = c.description.trim();
                        let beside = if description.is_empty() {
                            0.0
                        } else {
                            painter
                                .layout_no_wrap(description.into(), small.clone(), p.weak)
                                .size()
                                .x
                                + 12.0
                        };
                        let wanted = label_w + char_w * e.chars().count() as f32;
                        let line = right - (x0 + 36.0);
                        let room = (share(line, wanted, beside) - label_w).max(0.0);
                        let shown = middle_cut(e, (room / char_w) as usize);
                        let bytes = painter.text(
                            egui::pos2(right, y2),
                            Align2::RIGHT_TOP,
                            shown,
                            mono,
                            p.weak,
                        );
                        let used = painter.text(
                            egui::pos2(bytes.left() - 4.0, y2),
                            Align2::RIGHT_TOP,
                            "expect",
                            small.clone(),
                            p.weak,
                        );
                        line2_end = used.left() - 12.0;
                    }
                    let mut left = x0 + 36.0;
                    if c.target == Target::Reader {
                        // A CCID escape command to the reader, not an APDU to the card.
                        let used = painter.text(
                            egui::pos2(left, y1),
                            Align2::LEFT_TOP,
                            "reader",
                            font.clone(),
                            p.accent,
                        );
                        left = used.right() + 8.0;
                    }
                    let cmd_color = if c.incomplete() { p.warn } else { p.text };
                    elided(
                        &painter,
                        egui::pos2(left, y1),
                        &c.text,
                        font.clone(),
                        cmd_color,
                        line1_end - left,
                    );
                    let left = x0 + 36.0;
                    elided(
                        &painter,
                        egui::pos2(left, y2),
                        c.description.trim(),
                        small.clone(),
                        p.weak,
                        line2_end - left,
                    );
                    if resp.clicked() && idle {
                        clicked = Some(i);
                    }
                    let description = c.description.trim();
                    if description.is_empty() {
                        resp.on_hover_text(c.text.as_str());
                    } else {
                        resp.on_hover_text(format!("{}\n{description}", c.text));
                    }
                }
            });
        if let Some(i) = clicked {
            self.set_index(i);
        }
    }

    /// The selected row's fields, editable, and the row operations.
    pub(super) fn row_editor(&mut self, ui: &mut Ui, p: &Palette) {
        let editable = !self.running;
        let i = self.index;
        let has_row = i < self.scenario.commands.len();
        // Measured outside the grid: inside, the cell's width isn't known yet. The fields end
        // at the list's edge, after the labels' column and the grid's spacing.
        let labels = [70.0, text_width(ui, "Expected", TextStyle::Body)]
            .into_iter()
            .chain([text_width(ui, DESCRIPTION, TextStyle::Body)])
            .fold(0.0, f32::max);
        let w = (ui.available_width() - labels - 8.0).max(120.0);
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("row_editor")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    let mut edited = (false, false);
                    if let Some(c) = self.scenario.commands.get_mut(i) {
                        // Where it goes: the card (an APDU) or the reader (a CCID escape).
                        let before = c.target;
                        egui::ComboBox::from_id_salt("row_target")
                            .width(70.0)
                            .selected_text(match c.target {
                                Target::Card => "Card",
                                Target::Reader => "Reader",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut c.target, Target::Card, "Card")
                                    .on_hover_text("An APDU, sent to the card (SCardTransmit)");
                                ui.selectable_value(&mut c.target, Target::Reader, "Reader")
                                    .on_hover_text(
                                        "A CCID escape command, sent to the reader (SCardControl)",
                                    );
                            });
                        edited.0 |= c.target != before;
                        edited.0 |= ui
                            .add(
                                egui::TextEdit::singleline(&mut c.text)
                                    .font(TextStyle::Monospace)
                                    .desired_width(w),
                            )
                            .changed();
                        ui.end_row();
                        ui.label(RichText::new("Expected").color(p.weak));
                        let mut exp = c.expected.clone().unwrap_or_default();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut exp)
                                    .font(TextStyle::Monospace)
                                    .hint_text(RichText::new("e.g. 90 00, 61 ??, 6A *").monospace())
                                    .desired_width(w),
                            )
                            .changed()
                        {
                            let t = exp.trim();
                            c.expected = (!t.is_empty()).then(|| t.to_string());
                            edited.1 = true;
                        }
                        ui.end_row();
                        // "Step" was the button above's name too.
                        ui.label(RichText::new(DESCRIPTION).color(p.weak));
                        edited.1 |= ui
                            .add(egui::TextEdit::singleline(&mut c.description).desired_width(w))
                            .changed();
                        ui.end_row();
                    } else {
                        ui.label(RichText::new("No command selected").color(p.weak));
                        ui.end_row();
                    }
                    if edited.0 {
                        self.command_edited(i);
                    } else if edited.1 {
                        self.row_edited(i);
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .button("Add")
                    .on_hover_text("A new row after this one")
                    .clicked()
                {
                    self.add_row();
                }
                if ui
                    .add_enabled(has_row, egui::Button::new("Delete"))
                    .clicked()
                {
                    self.delete_row();
                }
                if ui
                    .add_enabled(has_row && i > 0, egui::Button::new("Up"))
                    .clicked()
                {
                    self.move_row(true);
                }
                if ui
                    .add_enabled(
                        i + 1 < self.scenario.commands.len(),
                        egui::Button::new("Down"),
                    )
                    .clicked()
                {
                    self.move_row(false);
                }
            });
        });
    }
}
