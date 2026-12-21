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

use super::dialogs::{button, dialog_frame, Dialog};
use super::transcript::Level;
use super::widgets::{dot, Palette};
use super::{ApduStudio, APP_NAME};
use crate::reader::phone::connection::Notice;
use crate::reader::phone::listener::{Ask, Bind, Listening, Question, DEFAULT_PORT, VPN_CAVEAT};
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
    /// The readers of the phones linked when the readers were last listed (`just_linked`).
    linked: Vec<String>,
    /// What the dialog says under its switch: why listening couldn't start, say.
    note: Option<(Level, String)>,
    /// Where to listen, and on which port (None: the settings'): the tests listen on the
    /// loopback, on a port the system chooses.
    pub(super) bind: (Bind, Option<u16>),
    /// New identity... was clicked: the dialog asks to confirm.
    confirm_new: bool,
    /// What the last yes changed, for a phone that stops as the person accepts it.
    yes: Option<pairing::Before>,
    /// The time for a command changed in the dialog, not written yet: it is once the person
    /// leaves the field.
    time_unsaved: bool,
}

/// The readers of the phones linked now.
fn linked_readers(phones: &Phones) -> Vec<String> {
    phones
        .shown()
        .into_iter()
        .filter(|s| s.linked)
        .map(|s| s.reader)
        .collect()
}

impl PhoneState {
    /// The phones `phones` lists, not listening.
    pub(super) fn new(phones: Phones) -> PhoneState {
        PhoneState {
            linked: linked_readers(&phones),
            phones,
            listening: None,
            pairing: None,
            seen: 0,
            note: None,
            bind: (Bind::Network, None),
            confirm_new: false,
            yes: None,
            time_unsaved: false,
        }
    }

    /// The readers of the phones that linked since the readers were last listed, in the order
    /// the phones are listed.
    pub(super) fn just_linked(&mut self) -> Vec<String> {
        let now = linked_readers(&self.phones);
        let new = now
            .iter()
            .filter(|r| !self.linked.contains(r))
            .cloned()
            .collect();
        self.linked = now;
        new
    }

    /// Whether `reader` is a paired phone's that isn't linked: listed, but not there.
    pub(super) fn unlinked(&self, reader: &str) -> bool {
        self.phones
            .shown()
            .iter()
            .any(|s| s.reader == reader && !s.linked)
    }

    /// Phones are paired while ApduStudio doesn't listen for them (not with `--demo`, whose
    /// simulated phone is always listed): their readers aren't listed.
    pub(super) fn phones_paired_unheard(&self, settings: &settings::Settings, demo: bool) -> bool {
        !demo && self.listening.is_none() && !settings.phones.is_empty()
    }

    /// Whether `reader` is a paired phone's reader.
    pub(super) fn paired_reader(&self, settings: &settings::Settings, reader: &str) -> bool {
        settings
            .phones
            .iter()
            .any(|p| phone::reader_name(&p.device) == reader)
    }
}

/// A pairing shown: its offer and its QR code's modules. The code is shown as a QR code only:
/// its token is nowhere else, not on the clipboard either.
struct Pairing {
    offer: Offer,
    /// Where ApduStudio listens, each address with its adapter: "Wi-Fi 192.168.1.20".
    places: Vec<String>,
    qr: (usize, Vec<bool>),
    /// `--demo`'s: made up, and nothing listens.
    sample: bool,
}

/// A phone asks to pair: the person answers.
pub(super) struct PairAsk {
    /// The name the phone gives, as it gave it.
    device: String,
    /// The name it will be paired as (`pairing::unique_name`), shown, and its reader's.
    pub(super) shown: String,
    reader: String,
    fingerprint: Fingerprint,
    /// The pairing's comparison value, which the phone shows too (§3.4).
    comparison: String,
    question: Question,
}

impl PairAsk {
    fn new(ask: Ask, paired: &[pairing::Paired]) -> PairAsk {
        // A phone paired again loses its old record: its name isn't taken by itself.
        let others: Vec<pairing::Paired> = paired
            .iter()
            .filter(|p| p.fingerprint != ask.fingerprint)
            .cloned()
            .collect();
        let name = pairing::unique_name(&ask.device, &others);
        PairAsk {
            shown: phone::shown_name(&name),
            reader: phone::reader_name(&name),
            device: ask.device,
            fingerprint: ask.fingerprint,
            comparison: ask.comparison,
            question: ask.question,
        }
    }

    /// The question a phone's request to pair gets, as the link brings it.
    #[cfg(test)]
    pub(super) fn asked(ask: Ask, paired: &[pairing::Paired]) -> PairAsk {
        PairAsk::new(ask, paired)
    }

    /// Whether the phone still waits for the answer: two devices, wrong codes, its two
    /// minutes, or a new pairing withdraw the question.
    pub(super) fn waits(&self) -> bool {
        self.question.waits()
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

    /// Where ApduStudio listens for phones: "Wi-Fi 192.168.1.20, port 7816".
    pub(super) fn phones_place(&self) -> Option<String> {
        self.phone.listening.as_ref().map(Listening::place)
    }

    /// Each adapter's address ApduStudio listens on: "Wi-Fi 192.168.1.20".
    pub(super) fn phones_places(&self) -> Vec<String> {
        self.phone
            .listening
            .as_ref()
            .map(Listening::places)
            .unwrap_or_default()
    }

    /// Listens for the paired phones (true), or stops: each linked phone is told (`bye`
    /// `closing`, phone link §3.1) before its reader goes, and the exchanges say so.
    pub(super) fn listen_for_phones(&mut self, on: bool) {
        self.phone.note = None;
        if !on {
            self.phone.pairing = None;
            let shown = self.phone.phones.shown();
            if let Some(l) = self.phone.listening.take() {
                let told = l.stop();
                let names = |keep: &dyn Fn(&phone::Shown) -> bool| -> Vec<String> {
                    shown
                        .iter()
                        .filter(|s| keep(s))
                        .map(|s| phone::shown_name(&s.device))
                        .collect()
                };
                let was_told = |s: &phone::Shown| s.fingerprint.is_some_and(|f| told.contains(&f));
                let text = listening_off(
                    &names(&was_told),
                    &names(&|s| s.linked && s.fingerprint.is_some() && !was_told(s)),
                );
                self.transcript.note(Level::Info, text.clone());
                self.log(&format!("{text}\n"));
            }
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
                        " ApduStudio made its key and certificate for the phones (fingerprint \
                         {}), kept apart from its settings, for you alone.",
                        l.fingerprint().short()
                    )
                } else {
                    String::new()
                };
                self.transcript.note(
                    Level::Info,
                    format!(
                        "Listening for phones on {}: only this PC's Wi-Fi and Ethernet \
                         adapters listen, not a VPN's or a virtual machine's.{first}",
                        l.place()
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
            Ok((sample_offer(), vec![SAMPLE_PLACE.to_string()], true))
        } else {
            self.listen_for_phones(true);
            match &self.phone.listening {
                Some(l) => l.pair().map(|o| (o, l.places(), false)),
                None => return,
            }
        };
        let shown = made.and_then(|(offer, places, sample)| {
            if offer.addresses.is_empty() {
                return Err(
                    "This PC has no address on a local network for the phone to \
                            reach: connect it to the phone's Wi-Fi network, then pair again."
                        .to_string(),
                );
            }
            let qr = pairing::qr_modules(&offer.code_text())?;
            Ok(Pairing {
                offer,
                places,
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

    /// Each frame: a phone asking to pair, what the connections tell, a pairing that ended,
    /// the readers listed again when a phone linked or went.
    pub(super) fn phones_tick(&mut self, ctx: &egui::Context) {
        let notes: Vec<Notice> = match &self.phone.listening {
            Some(l) => l.notes.try_iter().collect(),
            None => Vec::new(),
        };
        for n in notes {
            self.phone_notice(n);
        }
        if let Some(l) = &self.phone.listening {
            while let Ok(ask) = l.asks.try_recv() {
                let ask = PairAsk::new(ask, &self.settings.phones);
                self.dialogs.push_front(Dialog::Pair(ask));
            }
        }
        // A question withdrawn goes: the connection's words say why.
        self.dialogs
            .retain(|d| !matches!(d, Dialog::Pair(ask) if !ask.waits()));
        if self.dialogs.iter().any(|d| matches!(d, Dialog::Pair(_))) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if let Some(p) = &self.phone.pairing {
            let open = match &self.phone.listening {
                Some(l) if !p.sample => l.pairing_open(),
                _ => p.offer.open_now(),
            };
            if !open {
                // Ended by its time, or stopped: two devices, or wrong codes (the
                // connection's words say which).
                let note = if p.offer.open_now() {
                    "The pairing stopped, and no phone paired: Pair a phone... shows a new code."
                } else {
                    "The code expired, and no phone paired: Pair a phone... shows a new one."
                };
                self.phone.pairing = None;
                self.phone.note = Some((Level::Warning, note.into()));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let changes = self.phone.phones.changes();
        if changes != self.phone.seen && !self.running && !self.worker.busy() {
            self.phone.seen = changes;
            self.readers_changed();
        }
    }

    /// What a phone's connection tells: the person in the log pane, the log file all of it.
    pub(super) fn phone_notice(&mut self, n: Notice) {
        if let Some(phone) = n.undo {
            self.take_back_yes(phone);
        }
        if let Some(say) = n.say {
            let level = if n.warning {
                Level::Warning
            } else {
                Level::Info
            };
            self.transcript.note(level, say);
        }
        self.log(&format!("phone   {}\n", n.log));
        // The phone forgot this PC: forgotten here too, so that both ends agree (§4.4).
        if let Some(phone) = n.forgotten {
            for p in self.drop_phones(|p| p.fingerprint == phone) {
                self.log(&format!(
                    "phone   {} (fingerprint {}) is forgotten here too.\n",
                    phone::shown_name(&p.device),
                    p.fingerprint.short()
                ));
            }
        }
        if let Some(phone) = n.linked {
            self.phone_linked(phone);
        }
    }

    /// A phone linked: today is kept as the day it last linked (§4.3), written once a day at
    /// most, and not at all into a file the window doesn't write.
    fn phone_linked(&mut self, phone: Fingerprint) {
        let today = pairing::today();
        if self
            .settings
            .phones
            .iter()
            .any(|p| p.fingerprint == phone && p.last_linked == today)
        {
            return;
        }
        self.phones_from_disk();
        if pairing::linked_on(&mut self.settings.phones, &phone, &today)
            && !self.settings.is_newer()
            && !self.settings_unreadable
        {
            self.write_settings("The day the phone last linked");
        }
    }

    /// The person's answer to a phone asking to pair: either ends the pairing (§4.2).
    pub(super) fn pair_answered(&mut self, ask: PairAsk, yes: bool) {
        if !yes {
            if ask.question.answer(None) {
                self.phone.pairing = None;
            }
            self.transcript.note(
                Level::Warning,
                format!("{} wasn't paired: you said no.", ask.shown),
            );
            return;
        }
        self.phones_from_disk();
        let mut phones = self.settings.phones.clone();
        let (name, before) = pairing::keep(&mut phones, &ask.device, ask.fingerprint);
        if !ask.question.answer(Some(name.clone())) {
            self.transcript
                .note(Level::Warning, pairing::withdrawn(&ask.shown));
            return;
        }
        self.phone.yes = Some(before);
        self.phone.pairing = None;
        self.settings.phones = phones;
        self.write_settings("The paired phone");
        self.phone.phones.set_paired(&self.settings.phones);
        self.transcript.note(
            Level::Info,
            format!(
                "You paired {}: it is the reader {} while ApduStudio listens for phones.",
                phone::shown_name(&name),
                phone::reader_name(&name)
            ),
        );
    }

    /// A phone stopped pairing as the person accepted it (§4.2): the yes is taken back, the
    /// phone's earlier entry given back, or a new phone forgotten.
    fn take_back_yes(&mut self, phone: Fingerprint) {
        let before = match self.phone.yes.take_if(|b| b.phone == phone) {
            Some(before) => before,
            // Not expected: the yes the phone's bye crossed is the window's last. Forgetting
            // the phone is the safe side; the log says so, should it happen.
            None => {
                self.log(&format!(
                    "phone   No yes to the phone with fingerprint {} was kept to take back: it is \
                     forgotten, whatever it was before.\n",
                    phone.short()
                ));
                pairing::Before::new_phone(phone)
            }
        };
        self.phones_from_disk();
        let mut phones = self.settings.phones.clone();
        before.undo(&mut phones);
        if phones != self.settings.phones {
            self.settings.phones = phones;
            self.write_settings("Taking the pairing back");
            self.phone.phones.set_paired(&self.settings.phones);
        }
    }

    /// Takes the paired phones `gone` picks out of the settings, the readers and the
    /// pairings; the ones taken.
    fn drop_phones(&mut self, gone: impl Fn(&pairing::Paired) -> bool) -> Vec<pairing::Paired> {
        self.phones_from_disk();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.settings.phones)
            .into_iter()
            .partition(gone);
        self.settings.phones = kept;
        if gone.is_empty() {
            return gone;
        }
        self.write_settings("Forgetting the phone");
        self.phone.phones.set_paired(&self.settings.phones);
        if let Some(l) = &self.phone.listening {
            for p in &gone {
                l.forgot(&p.fingerprint);
            }
        }
        gone
    }

    /// Forgets the paired phone `device`.
    fn forget_phone(&mut self, device: &str) {
        if self.drop_phones(|p| p.device == device).is_empty() {
            return;
        }
        self.transcript.note(
            Level::Info,
            format!(
                "{} is forgotten: it no longer gets past ApduStudio's handshake. Forget this PC \
                 in the phone's app as well.",
                phone::shown_name(device)
            ),
        );
    }

    /// New identity: a new key and certificate for this PC, for a key that may have leaked or a
    /// file that can't be read. Every paired phone is forgotten, as none would know this PC
    /// any more; listening goes on with the new identity if it was on.
    pub(super) fn new_phone_identity(&mut self) {
        let was = self.phone.listening.is_some();
        self.listen_for_phones(false);
        self.phones_from_disk();
        let forgotten: Vec<String> = std::mem::take(&mut self.settings.phones)
            .into_iter()
            .map(|p| phone::shown_name(&p.device))
            .collect();
        if !forgotten.is_empty() {
            self.write_settings("Forgetting the phones");
        }
        self.phone.phones.set_paired(&[]);
        // Without settings (the tests'), the next listening makes one for its run.
        let made = match self.opts.settings.as_deref().map(tls::identity_path) {
            Some(path) => tls::Identity::renew(&path)
                .map(|id| format!(", fingerprint {}", id.fingerprint.short())),
            None => Ok(String::new()),
        };
        match made {
            Ok(certificate) => {
                let phones = match forgotten.len() {
                    0 => String::new(),
                    _ => format!(
                        " Forgotten, to pair again: {}; forget this PC in their app as well.",
                        forgotten.join(", ")
                    ),
                };
                self.transcript.note(
                    Level::Info,
                    format!("ApduStudio has a new identity for the phones{certificate}.{phones}"),
                );
            }
            Err(e) => self.phone.note = Some((Level::Error, e)),
        }
        if was {
            self.listen_for_phones(true);
        }
    }

    /// The listener, while listening.
    #[cfg(test)]
    pub(super) fn listening_for_test(&self) -> Option<&Listening> {
        self.phone.listening.as_ref()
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
        let mut renew = false;
        let mut confirm_new = self.phone.confirm_new;
        let shown = self.phone.phones.shown();
        let port = self.phones_listening();
        let place = self.phones_place().unwrap_or_default();
        let demo = self.opts.demo;
        let wanted_port = self.settings.phone_port.unwrap_or(DEFAULT_PORT);
        let mut secs = self.phone.phones.timeout().as_secs_f64();
        let (mut time_changed, mut time_left) = (false, false);
        // The days each paired phone was paired and last linked.
        let days = |fp: Option<Fingerprint>| {
            self.settings
                .phones
                .iter()
                .find(|p| Some(p.fingerprint) == fp)
                // Written as the exchanges write their days.
                .map(|p| (p.paired.clone(), p.last_linked.clone()))
                .unwrap_or_default()
        };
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
                    (false, Some(_)) => {
                        dot(ui, p.ok);
                        ui.label(format!("Listening on {place}"))
                    }
                    (false, None) => ui.label(
                        RichText::new(format!(
                            "Off: ApduStudio opens no port (port {wanted_port} when on)"
                        ))
                        .color(p.weak),
                    ),
                };
            });
            if port.is_some() && !demo {
                ui.add(egui::Label::new(RichText::new(vpn_warning()).color(p.weak).small()).wrap());
            }
            if let Some((level, text)) = &self.phone.note {
                let color = match level {
                    Level::Error => p.err,
                    Level::Warning => p.warn,
                    _ => p.weak,
                };
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            }
            ui.horizontal(|ui| {
                ui.label("Time a card has for each command");
                let r = ui
                    .add(
                        egui::DragValue::new(&mut secs)
                            .range(0.1..=600.0)
                            .speed(0.1)
                            .fixed_decimals(1)
                            .suffix(" s"),
                    )
                    .on_hover_text(
                        "10 s unless you change it. A run's --timeout or an agent's time limit \
                         gives the card less when it is shorter.",
                    );
                time_changed = r.changed();
                time_left = !(r.dragged() || r.has_focus());
            });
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
                                ui.label(phone::shown_name(&s.device));
                            });
                            let (paired, last) = days(s.fingerprint);
                            let day = |d: &str, weekday| super::local_time::written_day(d, weekday);
                            let state = ui.label(
                                RichText::new(match (s.fingerprint, s.linked) {
                                    (None, _) => "simulated, linked".to_string(),
                                    (Some(_), true) => "linked".to_string(),
                                    (Some(_), false) if !last.is_empty() => {
                                        format!("last linked {}", day(&last, false))
                                    }
                                    (Some(_), false) if port.is_some() => {
                                        "not linked yet".to_string()
                                    }
                                    // Said what it waits for: "listed while listening" didn't.
                                    (Some(_), false) => "listed once you listen".to_string(),
                                })
                                .color(p.weak),
                            );
                            if s.fingerprint.is_some() && !paired.is_empty() {
                                let paired = day(&paired, true);
                                state.on_hover_text(match last.as_str() {
                                    "" if port.is_some() => format!(
                                        "Paired {paired}; not linked since: open ApduStudio on \
                                         the phone, on this PC's network"
                                    ),
                                    "" => format!(
                                        "Paired {paired}; not linked since: tick Listen for the \
                                         paired phones, then open ApduStudio on the phone"
                                    ),
                                    last => {
                                        format!("Paired {paired}; last linked {}", day(last, true))
                                    }
                                });
                            }
                            match s.fingerprint {
                                Some(fp) => ui
                                    .label(RichText::new(fp.short()).monospace().color(p.weak))
                                    .on_hover_text(format!("Its fingerprint, SHA-256: {fp}")),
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
                ui.add_space(8.0);
                if confirm_new {
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Make a new key and certificate for this PC? Every paired phone \
                                 is forgotten, and must pair again.",
                            )
                            .color(p.warn),
                        )
                        .wrap(),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Make a new identity").clicked() {
                            renew = true;
                            confirm_new = false;
                        }
                        if ui.button("Cancel").clicked() {
                            confirm_new = false;
                        }
                    });
                } else if ui
                    .add_enabled(!demo, egui::Button::new("New identity...").small())
                    .on_hover_text(
                        "A new key and certificate for this PC, if its key may have leaked: \
                         every paired phone must pair again",
                    )
                    .clicked()
                {
                    confirm_new = true;
                }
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
        self.phone.confirm_new = confirm_new && !closed;
        if renew {
            self.new_phone_identity();
        }
        if time_changed {
            self.set_phone_time(secs);
        }
        // Written once the person leaves the field, not at each step of a drag.
        if self.phone.time_unsaved && (time_left || closed) {
            self.phone.time_unsaved = false;
            self.keep_settings("The time a card has for each command");
        }
        if closed {
            self.stop_pairing();
        }
        closed
    }

    /// The time a card has for each command through a phone, in seconds, as the dialog sets it
    /// (phone link §9.3): kept in the settings when it isn't the default.
    pub(super) fn set_phone_time(&mut self, secs: f64) {
        let ms = (secs * 1000.0)
            .round()
            .clamp(1.0, f64::from(settings::PHONE_TIMEOUT_MAX)) as u32;
        let chosen = std::time::Duration::from_millis(ms.into());
        self.settings.phone_timeout = (chosen != phone::COMMAND_TIMEOUT).then_some(ms);
        self.phone.phones.set_timeout(self.settings.phone_time());
        self.phone.time_unsaved = true;
    }

    /// A phone asks to pair: Pair pairs it, No refuses.
    pub(super) fn pair_question(ctx: &egui::Context, ask: &PairAsk) -> Option<bool> {
        let p = Palette::of(ctx);
        let mut answer = None;
        dialog_frame(ctx, "pair", APP_NAME, |ui| {
            ui.set_min_width(380.0);
            ui.set_max_width(440.0);
            ui.label(pairing::question(&ask.device, &ask.comparison));
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(&ask.comparison)
                        .monospace()
                        .size(22.0)
                        .strong(),
                )
                .on_hover_text("The phone's screen shows the same, if it is yours.");
            });
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Its reader: {}.", ask.reader)).color(p.weak));
            // Its fingerprint in monospace, as every value in hex, grouped as the phone shows
            // it.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Its fingerprint: ").color(p.weak));
                ui.label(
                    RichText::new(ask.fingerprint.short())
                        .monospace()
                        .color(p.weak),
                )
                .on_hover_text(format!(
                    "SHA-256: {}. The phone shows it grouped the same way.",
                    ask.fingerprint
                ));
            });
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
            egui::Grid::new("pairing_facts")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Address").color(p.weak));
                    ui.label(RichText::new(pairing.places.join("\n")).monospace());
                    ui.end_row();
                    ui.label(RichText::new("Port").color(p.weak));
                    ui.label(RichText::new(pairing.offer.port.to_string()).monospace());
                    ui.end_row();
                    // The word the phone link's document and the phone use.
                    ui.label(RichText::new("Fingerprint").color(p.weak));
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
                        "The code is valid once, for two minutes. Once the phone has \
                         scanned it, this window asks you: Pair, if the phone's screen shows \
                         the same value."
                    })
                    .color(p.weak),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            if ui.button("Stop pairing").clicked() {
                *stop = true;
            }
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

/// What the exchanges say once listening for phones is off: the phones `told`, whose `bye`
/// `closing` went out, and the others, linked, whose link just ended.
pub(super) fn listening_off(told: &[String], others: &[String]) -> String {
    let mut parts = Vec::new();
    match told {
        [] => {}
        [one] => parts.push(format!("{one} was told, and its link ended")),
        many => parts.push(format!(
            "{} were told, and their links ended",
            many.join(", ")
        )),
    }
    match others {
        [] => {}
        [one] => parts.push(format!("the link to {one} ended")),
        many => parts.push(format!("the links to {} ended", many.join(", "))),
    }
    if parts.is_empty() {
        "Listening for phones is off.".into()
    } else {
        format!("Listening for phones is off: {}.", parts.join("; "))
    }
}

/// What the window says beside where ApduStudio listens.
pub(super) fn vpn_warning() -> String {
    format!("{VPN_CAVEAT} Turn listening off while it is connected.")
}

/// Where the sample pairing says ApduStudio listens.
const SAMPLE_PLACE: &str = "Wi-Fi 192.168.1.20";

/// `--demo`'s pairing: made-up values, and a fixed token, so a capture is the same each time.
fn sample_offer() -> Offer {
    Offer {
        addresses: vec![std::net::IpAddr::from([192, 168, 1, 20])],
        port: DEFAULT_PORT,
        // Made up: the demo has no certificate.
        pc: Fingerprint([0xA1; 32]),
        token: *b"ApduStudio demo!",
        opened: std::time::Instant::now(),
    }
}
