// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The connection bar, at the top: the reader, the connection and the readings.

use super::*;

impl ApduStudio {
    pub(super) fn connection_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let idle = self.idle();
        let bounds = ui.max_rect();
        let row = ui.horizontal(|ui| self.reader_row(ui, p, idle));
        self.check_fit("the connection bar's first row", bounds, row.response.rect);
        ui.add_space(2.0);
        let row = ui.horizontal(|ui| {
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
                // A phone's reader tells its card's facts without a connection.
                let phone = self.phone.phones.has(&self.reader_name());
                if ui
                    .add_enabled(
                        idle && self.service && (self.card_open || phone),
                        egui::Button::new("Card info"),
                    )
                    .on_hover_text(
                        "What the reader knows of the card. Through a phone: what the phone told \
                         of it as it found it (UID, ATQA and SAK, or ATQB), decoded by ISO/IEC \
                         14443-3, nothing sent. Through a PC/SC reader: the ATR, and the UID: GET \
                         DATA FF CA 00 00 00 (PC/SC part 3), sent to the card.",
                    )
                    .clicked()
                {
                    self.do_card_info();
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
                            // The connection lost, or waiting for its phone: amber, the ATR
                            // greyed, and why on hover.
                            let (state, why) = self.connection_words(info);
                            dot(ui, if why.is_some() { p.warn } else { p.ok });
                            let r = ui.add(egui::Label::new(state).truncate());
                            if let Some(why) = why {
                                r.on_hover_text(why);
                            }
                            let atr = mono(hex(&info.atr));
                            let atr = if self.card_removed {
                                atr.color(p.weak)
                            } else {
                                atr
                            };
                            ui.label(RichText::new("ATR").color(p.weak));
                            ui.add(egui::Label::new(atr).selectable(true).truncate());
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
                            ui.add(
                                egui::Label::new("The smart card service isn't available")
                                    .truncate(),
                            );
                        }
                        // What to do when there is no reader at all.
                        (None, None) if self.readers.is_empty() => {
                            dot(ui, p.weak);
                            ui.add(
                                egui::Label::new(
                                    "No reader: plug one in, or use a phone (Phones...)",
                                )
                                .truncate(),
                            );
                        }
                        (None, None) => {
                            dot(ui, p.weak);
                            ui.label("No card connected");
                        }
                    }
                });
            });
        });
        self.check_fit("the connection bar's second row", bounds, row.response.rect);
    }

    /// The bar's first row: the reader, then the connection. The reader's menu takes what the
    /// rest leaves, 260 points, or up to 480 for a longer name where the row has room (a wide
    /// window kept the name cut), its name cut short with "…" and whole on hover; on a shorter
    /// row the share and protocol choices fold into two menus, then where ApduStudio listens
    /// for phones shows as its dot only (the row ran past the window's edge, and a long
    /// reader's name widened the menu).
    fn reader_row(&mut self, ui: &mut Ui, p: &Palette, idle: bool) {
        let connected = self.card_open;
        let spacing = ui.spacing().item_spacing.x;
        let sep = 6.0 + spacing;
        let dot_w = 12.0 + spacing;
        // Where it listens, short: the first adapter's address ("+1" for another).
        let place = self.phones_place().map(|place| {
            let places = self.phones_places();
            let first = places.first().cloned().unwrap_or_default();
            let short = match places.len() {
                0 | 1 => first,
                n => format!("{first} +{}", n - 1),
            };
            (place, short)
        });
        let place_w = place
            .as_ref()
            .map_or(0.0, |(_, short)| dot_w + label_width(ui, short.as_str()));
        let around = label_width(ui, "Reader")
            + button_width(ui, "Refresh")
            + button_width(ui, "Phones...")
            + sep;
        let shares = SHARES.map(|s| s.label());
        let protos = PROTOS.map(|p| p.label());
        let full = shares.iter().map(|s| button_width(ui, s)).sum::<f32>()
            + label_width(ui, "·")
            + protos.iter().map(|p| button_width(ui, p)).sum::<f32>()
            + sep;
        let menu_w = |labels: &[&str]| {
            labels
                .iter()
                .map(|l| text_width(ui, *l, TextStyle::Button))
                .fold(0.0, f32::max)
                + 36.0
        };
        let (share_w, proto_w) = (menu_w(&shares), menu_w(&protos));
        let folded = share_w + proto_w + 2.0 * spacing + sep;
        let controls = if connected {
            let back = if self.card_removed {
                button_width(ui, "Reconnect")
            } else {
                0.0
            };
            back + button_width(ui, "Disconnect") + 96.0 + spacing
        } else if self.waiting.is_some() {
            button_width(ui, "Cancel")
        } else {
            button_width(ui, "Connect")
        };
        // What the measures leave out (the scopes' own spacing): a little to spare.
        let avail = ui.available_width() - 16.0;
        let menu = |choices: f32, place: f32| avail - around - choices - place - controls - spacing;
        let fold = menu(full, place_w) < 180.0;
        let choices = if fold { folded } else { full };
        let place_shown = menu(choices, place_w) >= 140.0;
        let place_w = match (&place, place_shown) {
            (None, _) => 0.0,
            (Some(_), true) => place_w,
            (Some(_), false) => dot_w,
        };
        // The widest name's need: the menu doesn't change its width for a short one.
        let needed = self
            .readers
            .iter()
            .map(|n| text_width(ui, n.as_str(), TextStyle::Button))
            .fold(0.0, f32::max)
            + 36.0;
        let reader_w = menu(choices, place_w)
            .min(needed.clamp(260.0, 480.0))
            .max(100.0);

        ui.label("Reader");
        let names = self.readers.clone();
        let mut choice = self.reader;
        let selected = if names.is_empty() {
            "(no reader)".to_string()
        } else {
            self.reader_name()
        };
        // In a space of its width: a combo box cuts its text at the width available, which is
        // the rest of the row.
        let size = egui::vec2(reader_w, ui.spacing().interact_size.y);
        let layout = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_max_width(reader_w);
            ui.add_enabled(idle && !names.is_empty(), |ui: &mut Ui| {
                let r = egui::ComboBox::from_id_salt("reader")
                    .width(reader_w)
                    .truncate()
                    .selected_text(selected.as_str())
                    .show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut choice, Some(i), n);
                        }
                    })
                    .response;
                // The room a combo box leaves its text: its width less its padding and its
                // arrow; a name cut there shows whole on hover.
                let s = ui.spacing();
                let room = reader_w - 2.0 * s.button_padding.x - s.icon_spacing - s.icon_width;
                if text_width(ui, selected.as_str(), TextStyle::Button) > room {
                    r.on_hover_text(selected.as_str())
                } else {
                    r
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
        if let Some((place, short)) = place {
            let why = format!(
                "ApduStudio listens for the paired phones on {place}. {} The Phones dialog turns \
                 it off.",
                super::super::phones::vpn_warning()
            );
            if place_shown {
                dot(ui, p.ok);
                ui.label(RichText::new(short).color(p.weak))
                    .on_hover_text(why);
            } else {
                dot_saying(ui, p.ok, why);
            }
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

        // Dimmed as Connect is when there is no smart card service.
        ui.add_enabled_ui(
            idle && !connected && self.waiting.is_none() && self.service,
            |ui| {
                if fold {
                    egui::ComboBox::from_id_salt("share")
                        .width(share_w)
                        .selected_text(self.share.label())
                        .show_ui(ui, |ui| {
                            for s in SHARES {
                                ui.selectable_value(&mut self.share, s, s.label());
                            }
                        })
                        .response
                        .on_hover_text("How the connection shares the reader");
                    ui.add_enabled_ui(self.share != Share::Direct, |ui| {
                        egui::ComboBox::from_id_salt("proto")
                            .width(proto_w)
                            .selected_text(self.proto.label())
                            .show_ui(ui, |ui| {
                                for pr in PROTOS {
                                    ui.selectable_value(&mut self.proto, pr, pr.label());
                                }
                            })
                            .response
                            .on_hover_text("The card's protocol");
                    });
                } else {
                    for s in SHARES {
                        ui.selectable_value(&mut self.share, s, s.label());
                    }
                    ui.label(RichText::new("·").color(p.weak));
                    ui.add_enabled_ui(self.share != Share::Direct, |ui| {
                        for pr in PROTOS {
                            ui.selectable_value(&mut self.proto, pr, pr.label());
                        }
                    });
                }
            },
        );
        ui.separator();

        if connected {
            if self.card_removed {
                let back = self.seen.as_ref().is_some_and(|(_, present, _)| *present);
                if ui
                    .add_enabled(idle && back, egui::Button::new("Reconnect"))
                    .on_hover_text(
                        "The connection's card is gone: connects again, the same way, once a \
                         card is back",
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
    }
}

impl ApduStudio {
    /// The top line's words for the connection, and why on hover when it is lost or waits for
    /// its phone (phone link §8.2).
    pub(in crate::app) fn connection_words(
        &self,
        info: &crate::app::CardInfo,
    ) -> (String, Option<String>) {
        // To the reader: no card protocol.
        let how = if info.share == Share::Direct {
            "Direct".to_string()
        } else {
            format!("{} · {}", info.share.label(), info.protocol)
        };
        if self.card_removed {
            (
                "Connection lost · the card is gone".to_string(),
                Some(
                    "The connection's card was taken out (or, through a phone, activated again): \
                     Reconnect once a card is back."
                        .to_string(),
                ),
            )
        } else if let Some(away) = &self.phone_away {
            (
                format!("Waiting for the phone · {how}"),
                Some(format!(
                    "{away}. The connection goes on only if the phone comes back with the card \
                     still activated, else Reconnect; commands fail until then."
                )),
            )
        } else {
            (format!("Connected · {how}"), None)
        }
    }
}
