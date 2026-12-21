// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The command line (APDU or JavaScript), the CCID escape, the log and the status line.

use super::*;

impl ApduStudio {
    pub(super) fn console(&mut self, ui: &mut Ui, p: &Palette) {
        let idle = self.idle();
        let connected = self.card_open;
        ui.horizontal(|ui| {
            self.line_mode(ui);
            if self.console.on {
                self.js_line(ui, idle);
            } else {
            let buttons_w = 290.0;
            let te = ui.add_enabled(
                !self.running,
                egui::TextEdit::singleline(&mut self.command_text)
                    .font(TextStyle::Monospace)
                    // As typed: monospace, a byte a group.
                    .hint_text(
                        RichText::new("APDU in hex, e.g. 00 A4 04 00 06 F0 41 50 44 55 01")
                            .monospace(),
                    )
                    .desired_width((ui.available_width() - buttons_w).max(200.0)),
            );
            if te.changed() {
                self.history_pos = None;
            }
            if te.has_focus() {
                let (up, down) = ui.input_mut(|i| {
                    (
                        i.consume_key(Modifiers::NONE, Key::ArrowUp),
                        i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    )
                });
                if up {
                    self.history_back();
                }
                if down {
                    self.history_forward();
                }
            }
            let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let send = ui
                .add_enabled(idle && connected, egui::Button::new("Transmit"))
                .on_hover_text("SCardTransmit (Enter)")
                .clicked();
            if (enter && idle) || send {
                self.send_command_line();
                te.request_focus();
            }
            }
            let mut follow = self.settings.follow_up;
            if ui
                .add_enabled(!self.running, egui::Checkbox::new(&mut follow, "Follow 61xx / 6Cxx"))
                .on_hover_text(
                    "After 61xx, send GET RESPONSE; after 6Cxx, send the command again with that Le \
                     (ISO/IEC 7816-4). Every command sent is shown; a scenario's expected answer is \
                     compared with the whole answer.",
                )
                .changed()
            {
                self.set_follow_up(follow);
            }
        });
        ui.add_space(3.0);
        let bounds = ui.max_rect();
        let row = ui.horizontal(|ui| {
            ui.label(RichText::new("CCID escape").color(p.weak));
            ui.add_enabled(
                idle && connected,
                egui::TextEdit::singleline(&mut self.escape_text)
                    .font(TextStyle::Monospace)
                    .desired_width(220.0),
            );
            let hist = self.escape_history.clone();
            ui.add_enabled_ui(idle && connected, |ui| {
                egui::ComboBox::from_id_salt("escape_hist")
                    .width(24.0)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        for h in &hist {
                            if ui.selectable_label(false, mono(h.as_str())).clicked() {
                                self.escape_text = h.clone();
                            }
                        }
                    });
            });
            if ui
                .add_enabled(idle && connected, egui::Button::new("Execute"))
                .clicked()
            {
                self.do_escape();
            }
            ui.separator();
            let logging = self.log.is_some();
            dot(ui, if logging { p.ok } else { p.weak });
            let label = if logging { "Stop log" } else { "Start log" };
            if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                self.do_toggle_log();
            }
            if ui
                .add_enabled(idle && !logging, egui::Button::new("...").small())
                .on_hover_text("Choose where Start log writes")
                .on_disabled_hover_text("Stop the log first")
                .clicked()
            {
                self.choose_log_file();
            }
            // Cut from the left: the file's name tells logs apart.
            let path = self.log_path.display().to_string();
            let shown = left_elided(ui, &path, ui.available_width(), TextStyle::Body);
            ui.label(RichText::new(shown).color(p.weak))
                .on_hover_text(format!("Where Start log writes: {path}"));
        });
        self.check_fit("the escape and log row", bounds, row.response.rect);
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let busy = self.worker.busy() || self.running;
            if busy {
                dot(ui, p.accent);
            }
            self.agent_bar(ui);
            let shown = self.status_shown(ui);
            ui.add(egui::Label::new(RichText::new(shown).color(p.weak)).truncate())
                .on_hover_text(self.status.as_str());
        });
    }

    /// The status line's text in the room it has. A long message the exchanges hold whole shows
    /// its first sentence and where the rest is: cut at the edge, it lost its end, what to do.
    pub(in crate::app) fn status_shown(&self, ui: &Ui) -> String {
        let full = self.status.replace('\n', " ");
        let room = ui.available_width();
        if crate::app::widgets::text_width(ui, full.as_str(), TextStyle::Body) <= room {
            return full;
        }
        let in_exchanges =
            self.transcript.entries().rev().take(20).any(
                |e| matches!(&e.body, Body::Note { text, .. } if text.replace('\n', " ") == full),
            );
        match full.find(". ") {
            Some(end) if in_exchanges => format!("{} (see the exchanges)", &full[..=end]),
            _ => full,
        }
    }

    /// The command line's mode: an APDU, or JavaScript (the console).
    pub(super) fn line_mode(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(!self.running, |ui| {
            let apdu = ui
                .selectable_label(!self.console.on, mono("APDU"))
                .on_hover_text("The command line sends an APDU to the card");
            let js = ui
                .selectable_label(self.console.on, mono("JS"))
                .on_hover_text(
                    "The command line evaluates JavaScript with the connected card: \
                     reader().send(\"00 84 00 00 08\"), bytes, tlv, crypto, decode... \
                     Its variables last from one entry to the next, until Reset.",
                );
            if apdu.clicked() {
                self.console.on = false;
            }
            if js.clicked() {
                self.console.on = true;
            }
        });
    }

    /// The command line in JavaScript mode: Enter evaluates (once the window is free),
    /// Shift+Enter starts a new line, ↑/↓ go through the entries while it has one line.
    pub(super) fn js_line(&mut self, ui: &mut Ui, idle: bool) {
        let buttons_w = 370.0;
        let id = js_line_id();
        let focused = ui.memory(|m| m.has_focus(id));
        let single = !self.console.text.contains('\n');
        let (enter, up, down) = if focused {
            ui.input_mut(|i| {
                let enter = !i.modifiers.shift && i.consume_key(Modifiers::NONE, Key::Enter);
                let up = single && i.consume_key(Modifiers::NONE, Key::ArrowUp);
                let down = single && i.consume_key(Modifiers::NONE, Key::ArrowDown);
                (enter, up, down)
            })
        } else {
            (false, false, false)
        };
        if up {
            self.console_history_back();
        }
        if down {
            self.console_history_forward();
        }
        // Editable during an entry, so it keeps the focus and the next one can be typed:
        // only evaluating waits.
        let te = ui.add(
            egui::TextEdit::multiline(&mut self.console.text)
                .id(id)
                .font(TextStyle::Monospace)
                .desired_rows(1)
                .hint_text(
                    RichText::new("JavaScript, e.g. reader().send(\"00 84 00 00 08\").data")
                        .monospace(),
                )
                .desired_width((ui.available_width() - buttons_w).max(200.0)),
        );
        let eval = ui
            .add_enabled(idle, egui::Button::new("Evaluate"))
            .on_hover_text("Enter; Shift+Enter starts a new line")
            .clicked();
        if (enter && idle) || eval {
            self.eval_console();
            te.request_focus();
            self.console.refocus = true;
        } else if self.console.refocus && !self.running {
            self.console.refocus = false;
            if ui.memory(|m| m.focused().is_none()) {
                te.request_focus();
            }
        }
        if ui
            .add_enabled(idle, egui::Button::new("Reset"))
            .on_hover_text("A new console: the variables of the earlier entries are forgotten")
            .clicked()
        {
            self.reset_console();
        }
    }

    pub(in crate::app) fn history_back(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let i = match self.history_pos {
            None => self.history.len() - 1,
            Some(i) => i.saturating_sub(1),
        };
        if let Some(t) = self.history.get(i) {
            self.command_text = t.clone();
            self.history_pos = Some(i);
        }
    }

    pub(in crate::app) fn history_forward(&mut self) {
        match self.history_pos {
            Some(i) if i + 1 < self.history.len() => {
                if let Some(t) = self.history.get(i + 1) {
                    self.command_text = t.clone();
                    self.history_pos = Some(i + 1);
                }
            }
            Some(_) => {
                self.command_text.clear();
                self.history_pos = None;
            }
            None => {}
        }
    }
}

/// The JavaScript line's id: one line in the window, so a fixed id.
pub(in crate::app) fn js_line_id() -> egui::Id {
    egui::Id::new("js_line")
}
