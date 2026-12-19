// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The connection bar, at the top: the reader, the connection and the readings.

use super::*;

impl ApduStudio {
    pub(super) fn connection_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let idle = self.idle();
        ui.horizontal(|ui| {
            ui.label("Reader");
            let names = self.readers.clone();
            let mut choice = self.reader;
            ui.add_enabled_ui(idle && !names.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("reader")
                    .width(260.0)
                    .selected_text(if names.is_empty() {
                        "(no reader)".to_string()
                    } else {
                        self.reader_name()
                    })
                    .show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut choice, Some(i), n);
                        }
                    });
            });
            if let Some(c) = choice.filter(|c| Some(*c) != self.reader) {
                self.choose_reader(c);
            }
            if ui
                .add_enabled(idle, egui::Button::new("Refresh"))
                .on_hover_text("List the readers again")
                .clicked()
            {
                self.refresh_readers();
            }
            // Phones as readers; the dot says ApduStudio listens on the network.
            if let Some(port) = self.phones_listening() {
                dot(ui, p.ok);
                ui.label("")
                    .on_hover_text(format!("Listening for phones on port {port}"));
            }
            if ui
                .add_enabled(idle, egui::Button::new("Phones..."))
                .on_hover_text(
                    "A phone as a contactless reader, over the local network: listen for the \
                     paired phones, pair one",
                )
                .clicked()
            {
                self.open_phones();
            }
            ui.separator();

            let connected = self.card_open;
            ui.add_enabled_ui(idle && !connected && self.waiting.is_none(), |ui| {
                for s in SHARES {
                    ui.selectable_value(&mut self.share, s, s.label());
                }
                ui.label(RichText::new("·").color(p.weak));
                ui.add_enabled_ui(self.share != Share::Direct, |ui| {
                    for pr in PROTOS {
                        ui.selectable_value(&mut self.proto, pr, pr.label());
                    }
                });
            });
            ui.separator();

            if connected {
                if self.card_removed {
                    let back = self.seen.as_ref().is_some_and(|(_, present)| *present);
                    if ui
                        .add_enabled(idle && back, egui::Button::new("Reconnect"))
                        .on_hover_text(
                            "The card was taken out: connect again, the same way, once it is back",
                        )
                        .clicked()
                    {
                        self.do_reconnect();
                    }
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Disconnect"))
                    .clicked()
                {
                    self.do_disconnect(self.disp);
                }
                ui.add_enabled_ui(idle, |ui| {
                    egui::ComboBox::from_id_salt("disp")
                        .width(96.0)
                        .selected_text(self.disp.label())
                        .show_ui(ui, |ui| {
                            for d in DISPS {
                                ui.selectable_value(&mut self.disp, d, d.label());
                            }
                        })
                        .response
                        .on_hover_text("What the reader does with the card on disconnect");
                });
            } else if self.waiting.is_some() {
                if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    self.cancel_waiting();
                }
            } else if ui
                .add_enabled(idle && self.reader.is_some(), egui::Button::new("Connect"))
                .clicked()
            {
                self.do_connect(self.share, self.proto);
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .selectable_label(self.help.open, " ? ")
                    .on_hover_text("Help: functions, scripts, options, keys (F1)")
                    .clicked()
                {
                    self.toggle_help();
                }
                let mut pref = ui.ctx().options(|o| o.theme_preference);
                let before = pref;
                egui::ComboBox::from_id_salt("theme")
                    .width(70.0)
                    .selected_text(match pref {
                        egui::ThemePreference::System => "System",
                        egui::ThemePreference::Light => "Light",
                        egui::ThemePreference::Dark => "Dark",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut pref, egui::ThemePreference::System, "System");
                        ui.selectable_value(&mut pref, egui::ThemePreference::Light, "Light");
                        ui.selectable_value(&mut pref, egui::ThemePreference::Dark, "Dark");
                    })
                    .response
                    .on_hover_text("Theme (kept for the next runs)");
                if pref != before {
                    let ctx = ui.ctx().clone();
                    self.choose_theme(&ctx, pref);
                }
                if ui
                    .add_enabled(idle && self.card_open, egui::Button::new("UID"))
                    .on_hover_text(
                        "The contactless card's UID: GET DATA FF CA 00 00 00 (PC/SC part 3), sent \
                         to the card",
                    )
                    .clicked()
                {
                    self.do_get_uid();
                }
                if ui
                    .add_enabled(
                        idle && self.service && self.reader.is_some(),
                        egui::Button::new("Reader info"),
                    )
                    .on_hover_text(
                        "The reader's vendor, model, version and features (SCardGetAttrib, \
                         PC/SC part 10). Without a connection, a direct one is opened for it.",
                    )
                    .clicked()
                {
                    self.do_reader_info();
                }
                if ui
                    .add_enabled(idle && self.card_open, egui::Button::new("Card state"))
                    .clicked()
                {
                    self.do_card_state();
                }
                if ui
                    .add_enabled(idle && self.service, egui::Button::new("Readers' state"))
                    .on_hover_text("GetStatusChange for every reader")
                    .clicked()
                {
                    self.do_get_status();
                }
                // What the buttons leave, from the left: the connection's state, and the ATR cut
                // short with "..." when the window is narrow (the whole of it on hover).
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    match (&self.card_info, self.waiting) {
                        (Some(info), _) => {
                            dot(ui, p.ok);
                            ui.label(if info.share == Share::Direct {
                                // To the reader: no card protocol.
                                "Connected · Direct".to_string()
                            } else {
                                format!("Connected · {} · {}", info.share.label(), info.protocol)
                            });
                            ui.label(RichText::new("ATR").color(p.weak));
                            ui.add(
                                egui::Label::new(mono(hex(&info.atr)))
                                    .selectable(true)
                                    .truncate(),
                            );
                        }
                        (None, Some(_)) => {
                            dot(ui, p.warn);
                            ui.add(
                                egui::Label::new(format!(
                                    "Waiting for a card in {}...",
                                    self.reader_name()
                                ))
                                .truncate(),
                            );
                        }
                        (None, None) if !self.service => {
                            dot(ui, p.err);
                            ui.label("The smart card service isn't available");
                        }
                        (None, None) => {
                            dot(ui, p.weak);
                            ui.label("No card connected");
                        }
                    }
                });
            });
        });
    }
}
