// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Phones as readers (`reader::phone`), in the window: the Phones dialog (listening, the paired
//! phones, Forget, Pair a phone...), the pairing's code, and the question a phone asking to
//! pair gets. Listening is off until the person turns it on, and stops when the window closes,
//! the state going with it. With `--demo` nothing listens: the simulated phone is listed, and
//! the pairing shows a sample code.
//!
//! The paired phones are read again from the settings file before each change, and before the
//! window writes its settings: `apdustudio-cli phone` may have changed them meanwhile.

use std::sync::mpsc::Sender;

use super::dialogs::{button, dialog_frame, Dialog};
use super::transcript::Level;
use super::widgets::{dot, Palette};
use super::{ApduStudio, APP_NAME};
use crate::reader::phone::listener::{Bind, Listening, DEFAULT_PORT};
use crate::reader::phone::pairing::{self, Offer};
use crate::reader::phone::tls::{self, Fingerprint};
use crate::reader::phone::{self, Phones};
use crate::settings;
use egui::{Align, Color32, Layout, RichText, Sense, Ui, Vec2};

/// The window's phones.
pub(super) struct PhoneState {
    /// What the reader thread's system lists the phones from.
    pub(super) phones: Phones,
    /// Listening, while the person keeps it on.
    listening: Option<Listening>,
    /// The pairing the dialog shows.
    pairing: Option<Pairing>,
    /// The registry's changes when the readers were last listed.
    seen: u64,
    /// What the dialog says under its switch: why listening couldn't start, say.
    note: Option<(Level, String)>,
    /// Where to listen, and on which port (None: the settings'): the tests listen on the
    /// loopback, on a port the system chooses.
    pub(super) bind: (Bind, Option<u16>),
}

impl PhoneState {
    /// The phones `phones` lists, not listening.
    pub(super) fn new(phones: Phones) -> PhoneState {
        PhoneState {
            phones,
            listening: None,
            pairing: None,
            seen: 0,
            note: None,
            bind: (Bind::Network, None),
        }
    }
}

/// A pairing shown: its offer, its code and the code's modules.
struct Pairing {
    offer: Offer,
    code: String,
    qr: (usize, Vec<bool>),
    /// `--demo`'s: made up, and nothing listens.
    sample: bool,
}

/// A phone asks to pair: the person answers.
pub(super) struct PairAsk {
    /// The name the phone gives.
    device: String,
    /// The name it will be paired as (`pairing::unique_name`).
    pub(super) shown: String,
    fingerprint: Fingerprint,
    answer: Sender<bool>,
}

impl PairAsk {
    /// The question a phone's request to pair gets, as the link's codec brings it.
    #[cfg(test)]
    pub(super) fn new(
        device: &str,
        fingerprint: Fingerprint,
        answer: Sender<bool>,
        paired: &[pairing::Paired],
    ) -> PairAsk {
        PairAsk {
            device: device.into(),
            shown: pairing::unique_name(device, paired),
            fingerprint,
            answer,
        }
    }
}

impl ApduStudio {
    /// The paired phones as the settings file holds them now.
    pub(super) fn phones_from_disk(&mut self) {
        let Some(path) = &self.opts.settings else {
            return;
        };
        if let (s, None) = settings::load(path) {
            if !s.is_newer() {
                self.settings.phones = s.phones;
            }
        }
    }

    /// The Phones dialog.
    pub(super) fn open_phones(&mut self) {
        self.phones_from_disk();
        self.phone.phones.set_paired(&self.settings.phones);
        if !self.dialogs.iter().any(|d| matches!(d, Dialog::Phones)) {
            self.dialogs.push_back(Dialog::Phones);
        }
    }

    pub(super) fn phones_listening(&self) -> Option<u16> {
        self.phone.listening.as_ref().map(Listening::port)
    }

    /// Listens for the paired phones (true), or stops.
    pub(super) fn listen_for_phones(&mut self, on: bool) {
        self.phone.note = None;
        if !on {
            self.phone.pairing = None;
            self.phone.listening = None;
            return;
        }
        if self.phone.listening.is_some() || self.opts.demo {
            return;
        }
        self.phones_from_disk();
        self.phone.phones.set_paired(&self.settings.phones);
        let identity = self.opts.settings.as_deref().map(tls::identity_path);
        let (bind, port) = self.phone.bind;
        let port = port.unwrap_or(self.settings.phone_port.unwrap_or(DEFAULT_PORT));
        match Listening::start(
            bind,
            port,
            identity.as_deref(),
            &self.phone.phones,
            phone::serve(),
        ) {
            Ok(l) => {
                let first = if l.new_identity && identity.is_some() {
                    format!(
                        " ApduStudio made its certificate for the phones ({}), kept beside its \
                         settings.",
                        l.fingerprint().short()
                    )
                } else {
                    String::new()
                };
                self.transcript.note(
                    Level::Info,
                    format!(
                        "Listening for phones on port {}, on the local network only.{first}",
                        l.port()
                    ),
                );
                self.phone.listening = Some(l);
            }
            Err(e) => self.phone.note = Some((Level::Error, e)),
        }
    }

    /// Shows a code for a phone to scan, listening first if need be.
    pub(super) fn pair_phone(&mut self) {
        let made = if self.opts.demo {
            Ok((sample_offer(), true))
        } else {
            self.listen_for_phones(true);
            match &self.phone.listening {
                Some(l) => l.pair().map(|o| (o, false)),
                None => return,
            }
        };
        let shown = made.and_then(|(offer, sample)| {
            if offer.addresses.is_empty() {
                return Err(
                    "This PC has no address on a local network for the phone to \
                            reach: connect it to the phone's Wi-Fi network, then pair again."
                        .to_string(),
                );
            }
            let code = offer.code_text();
            let qr = pairing::qr_modules(&code)?;
            Ok(Pairing {
                offer,
                code,
                qr,
                sample,
            })
        });
        match shown {
            Ok(p) => self.phone.pairing = Some(p),
            Err(e) => self.phone.note = Some((Level::Error, e)),
        }
    }

    fn stop_pairing(&mut self) {
        if let Some(l) = &self.phone.listening {
            l.stop_pairing();
        }
        self.phone.pairing = None;
    }

    /// Each frame: a phone asking to pair, a pairing that ended, the readers listed again when
    /// a phone linked or went.
    pub(super) fn phones_tick(&mut self, ctx: &egui::Context) {
        if let Some(l) = &self.phone.listening {
            while let Ok(ask) = l.asks.try_recv() {
                let shown = pairing::unique_name(&ask.device, &self.settings.phones);
                self.dialogs.push_front(Dialog::Pair(PairAsk {
                    device: ask.device,
                    shown,
                    fingerprint: ask.fingerprint,
                    answer: ask.answer,
                }));
            }
        }
        if let Some(p) = &self.phone.pairing {
            let open = match &self.phone.listening {
                Some(l) if !p.sample => l.pairing_open(),
                _ => p.offer.open_now(),
            };
            if !open {
                self.phone.pairing = None;
                self.phone.note = Some((
                    Level::Warning,
                    "The code expired, and no phone paired: Pair a phone... shows a new one."
                        .into(),
                ));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let changes = self.phone.phones.changes();
        if changes != self.phone.seen && !self.running && !self.worker.busy() {
            self.phone.seen = changes;
            self.refresh_readers();
        }
    }

    /// The person's answer to a phone asking to pair.
    pub(super) fn pair_answered(&mut self, ask: PairAsk, yes: bool) {
        if !yes {
            let _ = ask.answer.send(false);
            self.transcript.note(
                Level::Warning,
                format!("{} wasn't paired: you said no.", ask.shown),
            );
            return;
        }
        self.phones_from_disk();
        let name = pairing::add(&mut self.settings.phones, &ask.device, ask.fingerprint);
        self.write_settings("The paired phone");
        self.phone.phones.set_paired(&self.settings.phones);
        let _ = ask.answer.send(true);
        self.phone.pairing = None;
        self.transcript.note(
            Level::Info,
            format!(
                "{name} is paired: it is the reader {} while ApduStudio listens for phones.",
                phone::reader_name(&name)
            ),
        );
    }

    /// Forgets the paired phone `device`.
    fn forget_phone(&mut self, device: &str) {
        self.phones_from_disk();
        let before = self.settings.phones.len();
        self.settings.phones.retain(|p| p.device != device);
        if self.settings.phones.len() == before {
            return;
        }
        self.write_settings("Forgetting the phone");
        self.phone.phones.set_paired(&self.settings.phones);
        self.transcript.note(
            Level::Info,
            format!(
                "{device} is forgotten: it no longer gets past ApduStudio's handshake. Forget \
                 this PC in the phone's app as well."
            ),
        );
    }

    /// Forgets `device`, as its Forget button does.
    #[cfg(test)]
    pub(super) fn forget_phone_for_test(&mut self, device: &str) {
        self.forget_phone(device);
    }

    /// Whether the dialog shows a pairing's code.
    #[cfg(test)]
    pub(super) fn phone_pairing_shown(&self) -> bool {
        self.phone.pairing.is_some()
    }

    /// `--show pairing`: the Phones dialog with a pairing's code (`--demo`: a sample).
    pub(super) fn show_pairing(&mut self) {
        self.open_phones();
        self.pair_phone();
    }

    /// The Phones dialog; true once the person closes it.
    pub(super) fn phones_dialog(&mut self, ctx: &egui::Context) -> bool {
        let p = Palette::of(ctx);
        let mut closed = false;
        let mut listen: Option<bool> = None;
        let mut pair = false;
        let mut stop = false;
        let mut forget: Option<String> = None;
        let shown = self.phone.phones.shown();
        let port = self.phones_listening();
        let demo = self.opts.demo;
        let wanted_port = self.settings.phone_port.unwrap_or(DEFAULT_PORT);
        dialog_frame(ctx, "phones", "Phones", |ui| {
            ui.set_min_width(520.0);
            ui.label(
                "A phone with ApduStudio for Android acts as a contactless reader, over the \
                 local network: hold a card against it.",
            );
            ui.add_space(8.0);
            let mut on = port.is_some();
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    !demo,
                    egui::Checkbox::new(&mut on, "Listen for the paired phones"),
                );
                if r.changed() {
                    listen = Some(on);
                }
                match (demo, port) {
                    (true, _) => ui.label(
                        RichText::new("The demo listens for none: its phone is simulated.")
                            .color(p.weak),
                    ),
                    (false, Some(port)) => {
                        dot(ui, p.ok);
                        ui.label(format!("Listening on port {port}"))
                    }
                    (false, None) => ui.label(
                        RichText::new(format!(
                            "Off: ApduStudio opens no port (port {wanted_port} when on)"
                        ))
                        .color(p.weak),
                    ),
                };
            });
            if let Some((level, text)) = &self.phone.note {
                let color = match level {
                    Level::Error => p.err,
                    Level::Warning => p.warn,
                    _ => p.weak,
                };
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            }
            ui.add_space(8.0);
            if let Some(pairing) = &self.phone.pairing {
                pairing_ui(ui, &p, pairing, &mut stop);
            } else {
                ui.label(RichText::new("Paired phones").strong());
                ui.add_space(2.0);
                if shown.is_empty() {
                    ui.label(
                        RichText::new(
                            "No phone is paired yet: Pair a phone... shows a code to scan.",
                        )
                        .color(p.weak),
                    );
                }
                egui::Grid::new("phones_list")
                    .num_columns(4)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        for s in &shown {
                            ui.horizontal(|ui| {
                                dot(ui, if s.linked { p.ok } else { p.weak });
                                ui.label(&s.device);
                            });
                            ui.label(
                                RichText::new(match (s.fingerprint, s.linked) {
                                    (None, _) => "simulated, linked",
                                    (Some(_), true) => "linked",
                                    (Some(_), false) if port.is_some() => "not linked yet",
                                    (Some(_), false) => "listed while listening",
                                })
                                .color(p.weak),
                            );
                            match s.fingerprint {
                                Some(fp) => ui
                                    .label(RichText::new(fp.short()).monospace().color(p.weak))
                                    .on_hover_text(format!("Its certificate's SHA-256: {fp}")),
                                None => ui.label(""),
                            };
                            if s.fingerprint.is_some() && ui.button("Forget").clicked() {
                                forget = Some(s.device.clone());
                            } else if s.fingerprint.is_none() {
                                ui.label("");
                            }
                            ui.end_row();
                        }
                    });
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Close") || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    closed = true;
                }
                if self.phone.pairing.is_none()
                    && ui
                        .add_sized([120.0, 24.0], egui::Button::new("Pair a phone..."))
                        .on_hover_text(
                            "Shows a code for ApduStudio on the phone to scan; you confirm the \
                             pairing here",
                        )
                        .clicked()
                {
                    pair = true;
                }
            });
        });
        if let Some(on) = listen {
            self.listen_for_phones(on);
        }
        if stop {
            self.stop_pairing();
        }
        if pair {
            self.phone.note = None;
            self.pair_phone();
        }
        if let Some(device) = forget {
            self.forget_phone(&device);
        }
        if closed {
            self.stop_pairing();
        }
        closed
    }

    /// A phone asks to pair: Yes pairs it, No refuses.
    pub(super) fn pair_question(ctx: &egui::Context, ask: &PairAsk) -> Option<bool> {
        let p = Palette::of(ctx);
        let mut answer = None;
        dialog_frame(ctx, "pair", APP_NAME, |ui| {
            ui.set_min_width(380.0);
            ui.label(format!(
                "Pair {}? It will be able to act as a reader for {APP_NAME}.",
                ask.shown
            ));
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("Its certificate: {}", ask.fingerprint.short()))
                    .monospace()
                    .color(p.weak),
            )
            .on_hover_text(format!("SHA-256: {}", ask.fingerprint));
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "No") || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(false);
                }
                if button(ui, "Pair") {
                    answer = Some(true);
                }
            });
        });
        answer
    }
}

/// The pairing's code, what it carries, and Stop.
fn pairing_ui(ui: &mut Ui, p: &Palette, pairing: &Pairing, stop: &mut bool) {
    let left = pairing.offer.remaining().as_secs();
    ui.label(format!(
        "Scan this code with ApduStudio on the phone ({}:{:02} left).",
        left / 60,
        left % 60
    ));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        qr_code(ui, &pairing.qr, 220.0);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            let addresses: Vec<String> = pairing
                .offer
                .addresses
                .iter()
                .map(|a| a.to_string())
                .collect();
            egui::Grid::new("pairing_facts")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Address").color(p.weak));
                    ui.label(RichText::new(addresses.join(", ")).monospace());
                    ui.end_row();
                    ui.label(RichText::new("Port").color(p.weak));
                    ui.label(RichText::new(pairing.offer.port.to_string()).monospace());
                    ui.end_row();
                    ui.label(RichText::new("Certificate").color(p.weak));
                    ui.label(RichText::new(pairing.offer.pc.short()).monospace())
                        .on_hover_text(format!("SHA-256: {}", pairing.offer.pc));
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(if pairing.sample {
                        "A sample code: the demo listens for no phone."
                    } else {
                        "The code is valid once, for two minutes. The phone then asks to \
                         pair, and you say yes here."
                    })
                    .color(p.weak),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .button("Copy the code")
                    .on_hover_text("For a phone that can't scan it: type it in the app")
                    .clicked()
                {
                    ui.ctx().copy_text(pairing.code.clone());
                }
                if ui.button("Stop pairing").clicked() {
                    *stop = true;
                }
            });
        });
    });
}

/// A QR code, `side` points wide with its quiet zone: dark modules on white in either theme,
/// as a camera reads them best.
fn qr_code(ui: &mut Ui, qr: &(usize, Vec<bool>), side: f32) {
    let (width, modules) = qr;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::WHITE);
    // A quiet zone of four modules around the code.
    let unit = side / (*width as f32 + 8.0);
    let origin = rect.min + Vec2::splat(4.0 * unit);
    for (i, dark) in modules.iter().enumerate() {
        if *dark {
            let (x, y) = ((i % width) as f32, (i / width) as f32);
            let min = origin + Vec2::new(x * unit, y * unit);
            painter.rect_filled(
                egui::Rect::from_min_size(min, Vec2::splat(unit + 0.3)),
                0.0,
                Color32::BLACK,
            );
        }
    }
}

/// `--demo`'s pairing: made-up values, and a fixed token, so a capture is the same each time.
fn sample_offer() -> Offer {
    Offer {
        addresses: vec![std::net::IpAddr::from([192, 168, 1, 20])],
        port: DEFAULT_PORT,
        pc: Fingerprint::of(b"ApduStudio demo certificate"),
        token: *b"ApduStudio demo!",
        opened: std::time::Instant::now(),
        used: false,
    }
}
