// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Pairing a phone (`docs/phone-link.md`, §4): ApduStudio shows a QR code (the PC's
//! addresses, its port, the fingerprint of its key and a token valid for two minutes); the app
//! scans it, connects, checks the fingerprint and sends the token over a connection its own key
//! authenticates. The person compares the value both screens show, drawn from the token and the
//! two keys, and answers in the window or the terminal; the settings keep the phone's name and
//! fingerprint. Later links authenticate both sides by their fingerprints, with no token.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant, SystemTime};

use super::tls::Fingerprint;

/// How long a pairing's code is valid; how long the person has to answer a phone that asks;
/// how long the PC keeps a token after the pairing succeeded (§4.1, §4.2).
pub const PAIRING_TIME: Duration = Duration::from_secs(120);

/// The wrong tokens that stop a pairing (§4.2).
pub const WRONG_TOKENS: u8 = 3;

/// A phone paired with ApduStudio, as the settings keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
    /// The phone's name, as it gave it ("Pixel 6"); unique among the paired phones.
    pub device: String,
    /// Its key's fingerprint (§3.4).
    pub fingerprint: Fingerprint,
    /// The day it was paired: "2026-12-19".
    pub paired: String,
    /// The day it last linked; empty before its first link (§4.3).
    pub last_linked: String,
}

/// Keeps `day` as the day `phone` last linked (§4.3). True when it changed: the settings are
/// to be written, once a day at most.
pub fn linked_on(paired: &mut [Paired], phone: &Fingerprint, day: &str) -> bool {
    match paired.iter_mut().find(|p| p.fingerprint == *phone) {
        Some(p) if p.last_linked != day => {
            p.last_linked = day.to_string();
            true
        }
        _ => false,
    }
}

/// A name for a phone newly paired as `device` that no other paired phone has, nor the reader
/// name it gives (`reader_name`): "Pixel 6", else "Pixel 6 (2)", "Pixel 6 (3)"...
pub fn unique_name(device: &str, paired: &[Paired]) -> String {
    let device = super::clean_name(device);
    let device = device.as_str();
    let taken = |n: &str| {
        paired
            .iter()
            .any(|p| p.device == n || super::reader_name(&p.device) == super::reader_name(n))
    };
    if !taken(device) {
        return device.to_string();
    }
    // A name the cleaning emptied: "", then "(2)" (the reader "Phone (2) (NFC)").
    (2..)
        .map(|i| match device {
            "" => format!("({i})"),
            device => format!("{device} ({i})"),
        })
        .find(|n| !taken(n))
        .expect("a free name")
}

/// Pairs the phone `device` whose certificate is `fingerprint`, today: a phone paired again
/// (the same certificate) loses its old record. Returns the name it is paired as
/// (`unique_name`).
pub fn add(paired: &mut Vec<Paired>, device: &str, fingerprint: Fingerprint) -> String {
    paired.retain(|p| p.fingerprint != fingerprint);
    let name = unique_name(device, paired);
    paired.push(Paired {
        device: name.clone(),
        fingerprint,
        paired: today(),
        last_linked: String::new(),
    });
    name
}

/// What a yes changed in the paired phones, for it to be taken back when the phone stopped
/// as the person accepted it (§4.2): the phone's entry before it, and where it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Before {
    pub phone: Fingerprint,
    entry: Option<(usize, Paired)>,
}

/// Pairs the phone as `add` does, and says what it changed.
pub fn keep(paired: &mut Vec<Paired>, device: &str, fingerprint: Fingerprint) -> (String, Before) {
    let entry = paired
        .iter()
        .position(|p| p.fingerprint == fingerprint)
        .map(|i| (i, paired[i].clone()));
    let name = add(paired, device, fingerprint);
    (
        name,
        Before {
            phone: fingerprint,
            entry,
        },
    )
}

impl Before {
    /// Takes the yes back in `paired`: the phone's earlier entry, its name and date, where it
    /// was; none for a phone the PC didn't keep.
    pub fn undo(self, paired: &mut Vec<Paired>) {
        paired.retain(|p| p.fingerprint != self.phone);
        if let Some((i, p)) = self.entry {
            paired.insert(i.min(paired.len()), p);
        }
    }

    /// A phone the PC didn't keep: taking the yes back removes it.
    pub fn new_phone(phone: Fingerprint) -> Before {
        Before { phone, entry: None }
    }
}

/// The paired phone `which` names: its name (any case; "Phone" for an emptied one), its
/// reader's name, or its number in the list from 1. None when none matches.
pub fn find(paired: &[Paired], which: &str) -> Option<usize> {
    let which = which.trim();
    let shown = |p: &Paired| super::shown_name(&p.device);
    paired
        .iter()
        .position(|p| p.device == which || super::reader_name(&p.device) == which)
        .or_else(|| paired.iter().position(|p| shown(p) == which))
        .or_else(|| {
            paired
                .iter()
                .position(|p| shown(p).eq_ignore_ascii_case(which))
        })
        .or_else(|| {
            which
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=paired.len()).contains(n))
                .map(|n| n - 1)
        })
}

/// Today's date, in UTC: "2026-12-19".
pub fn today() -> String {
    let days = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0);
    let (y, m, d) = civil(days as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The civil date of a count of days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// A pairing: what its QR code carries, its token among them.
#[derive(Clone, Debug)]
pub struct Offer {
    /// The PC's local addresses, the likeliest first.
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    /// The fingerprint of ApduStudio's certificate.
    pub pc: Fingerprint,
    pub token: [u8; 16],
    pub opened: Instant,
}

impl Offer {
    /// A new pairing, with a random token.
    pub fn open(addresses: Vec<IpAddr>, port: u16, pc: Fingerprint) -> Result<Offer, String> {
        let mut token = [0u8; 16];
        getrandom::fill(&mut token).map_err(|e| format!("no random numbers: {e}"))?;
        Ok(Offer {
            addresses,
            port,
            pc,
            token,
            opened: Instant::now(),
        })
    }

    /// How long the code stays valid.
    pub fn remaining(&self) -> Duration {
        PAIRING_TIME.saturating_sub(self.opened.elapsed())
    }

    /// Whether its two minutes are left.
    pub fn open_now(&self) -> bool {
        !self.remaining().is_zero()
    }

    /// What the QR code carries (§4.1), upper case for QR's alphanumeric mode:
    /// `APDUSTUDIO-PAIR:1:<port>:<token>:<fingerprint>:<address>+<address>`, the IPv4
    /// addresses the PC listens on, the likeliest first, 4 at most.
    pub fn code_text(&self) -> String {
        let token: String = self.token.iter().map(|b| format!("{b:02X}")).collect();
        let addresses: Vec<String> = self
            .addresses
            .iter()
            .filter(|a| a.is_ipv4())
            .take(4)
            .map(IpAddr::to_string)
            .collect();
        format!(
            "APDUSTUDIO-PAIR:1:{}:{token}:{}:{}",
            self.port,
            self.pc.hex(),
            addresses.join("+")
        )
    }
}

/// A pairing's comparison value (§3.4): the first 8 bytes of the SHA-256 of the token, the
/// PC's fingerprint and the phone's, in four groups of four hex digits: "C145 444E A191 87A5".
/// The phone shows it, and the window's question too: the person compares them.
pub fn comparison(token: &[u8; 16], pc: &Fingerprint, phone: &Fingerprint) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(token);
    h.update(pc.0);
    h.update(phone.0);
    Fingerprint(h.finalize().into()).short()
}

/// The question to the person about a phone asking to pair (§4.2), in the window and the
/// terminal alike: the phone named as it names itself, and the comparison value.
pub fn question(device: &str, comparison: &str) -> String {
    let kept = super::clean_name(device);
    // A name longer than ApduStudio keeps ends in "…", so the cut shows; the settings keep it
    // cut, as before.
    let cut = super::clean_text(device, usize::MAX).chars().count() > kept.chars().count();
    format!(
        "A phone that calls itself \"{}{}\" asks to pair. Pair it only if its screen shows \
         {comparison}. It will then be able to act as a reader for ApduStudio.",
        super::shown_name(&kept),
        if cut { "…" } else { "" }
    )
}

/// What a yes that comes once the question was withdrawn says (two devices, wrong codes, the
/// phone that stopped, its two minutes), in the window and the terminal alike.
pub fn withdrawn(shown: &str) -> String {
    format!("The question about {shown} was withdrawn before your answer: nothing was paired.")
}

/// Two tokens compared in a time that doesn't depend on where they differ (§4.2).
fn same(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Everything the PC knows of its pairings (§4.1, §4.2): the one open, a phone's request the
/// person is asked about, and the token of the last that succeeded, kept 120 s for the phone it
/// paired. Each connection that waits for the person's answer is known by a number of its own.
/// The time is given, never read: the tests and the transcripts' replay bring theirs.
#[derive(Default)]
pub struct Pairings {
    open: Option<Open>,
    after: Option<After>,
    /// What a waiting connection is to hear, by its number.
    told: HashMap<u64, Told>,
    /// The last question's number.
    asked: u64,
}

struct Open {
    offer: Offer,
    wrong: u8,
    asking: Option<Asking>,
}

/// A phone presented the token: the person is asked.
struct Asking {
    phone: Fingerprint,
    /// Its first `pair`: the person has 120 s from then.
    since: Instant,
    /// The connection that waits for the answer: the latest of the phone's.
    conn: u64,
    /// The question's number.
    question: u64,
}

/// A pairing that succeeded, for its phone to be answered `paired` again (§4.2).
struct After {
    token: [u8; 16],
    phone: Fingerprint,
    at: Instant,
    /// The name the person's answer keeps it by.
    name: String,
}

/// What a phone's `pair` gets (§4.2).
#[derive(Debug)]
pub enum Turn {
    /// The person is asked question `question` (`Pairings::answer`), and the connection
    /// waits for the answer until `since` + 120 s.
    Ask {
        since: Instant,
        comparison: String,
        question: u64,
    },
    /// The same phone again, by its key, while the person is asked: this connection waits in
    /// place of the older, and the question stays.
    Retry { since: Instant },
    /// The phone this token paired less than 120 s ago: `paired` again, with no question,
    /// under the name the person's answer keeps it by.
    Again { name: String },
    /// Not the open pairing's token; the third stops the pairing.
    Wrong { third: bool },
    /// Another key presented the token while the person was asked: the pairing stops.
    TwoDevices,
    /// No pairing is open.
    NoPairing,
}

/// What a connection waiting for the person's answer hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The person answered: pair it, under the name it is kept as, or not.
    Answer(Option<String>),
    /// Another device presented the token: the pairing stopped.
    TwoDevices,
    /// Another device sent the third wrong token: the pairing stopped.
    WrongCodes,
    /// The same phone connected again: the newer connection waits.
    Superseded,
    /// The person closed the pairing (its dialog, or the terminal's command), unanswered.
    Closed,
    /// The person opened another pairing, unanswered.
    Replaced,
}

impl Pairings {
    /// Opens `offer`'s pairing, ending the one before (§4.1).
    pub fn offer(&mut self, offer: Offer) {
        self.end_open(Told::Replaced);
        self.open = Some(Open {
            offer,
            wrong: 0,
            asking: None,
        });
    }

    /// The person closed the pairing, or stopped the terminal's command.
    pub fn close(&mut self) {
        self.end_open(Told::Closed);
    }

    /// Ends the open pairing; the connection waiting for an answer, if any, hears `told`.
    fn end_open(&mut self, told: Told) {
        if let Some(a) = self.open.take().and_then(|o| o.asking) {
            self.told.insert(a.conn, told);
        }
    }

    /// The pairing open, as its code shows it.
    pub fn shown(&self) -> Option<&Offer> {
        self.open.as_ref().map(|o| &o.offer)
    }

    /// Whether a pairing is open at `now`: its two minutes aren't over, or the person is asked
    /// and has time left to answer. A device the PC doesn't know gets past the handshake then.
    pub fn is_open(&self, now: Instant) -> bool {
        self.open.as_ref().is_some_and(|o| match &o.asking {
            Some(a) => now < a.since + PAIRING_TIME,
            None => now < o.offer.opened + PAIRING_TIME,
        })
    }

    /// Whether question `question` still waits for the person's answer at `now`.
    pub fn asks(&self, question: u64, now: Instant) -> bool {
        self.open
            .as_ref()
            .and_then(|o| o.asking.as_ref())
            .is_some_and(|a| a.question == question && now < a.since + PAIRING_TIME)
    }

    /// A `pair` with `token`, from the key `phone`, on connection `conn`, at `now` (§4.2).
    pub fn pair(&mut self, phone: Fingerprint, token: &[u8; 16], conn: u64, now: Instant) -> Turn {
        if let Some(a) = &self.after {
            if a.phone == phone && same(&a.token, token) && now < a.at + PAIRING_TIME {
                return Turn::Again {
                    name: a.name.clone(),
                };
            }
        }
        if !self.is_open(now) {
            return Turn::NoPairing;
        }
        let Some(open) = self.open.as_mut() else {
            return Turn::NoPairing;
        };
        if !same(&open.offer.token, token) {
            open.wrong += 1;
            if open.wrong < WRONG_TOKENS {
                return Turn::Wrong { third: false };
            }
            self.end_open(Told::WrongCodes);
            return Turn::Wrong { third: true };
        }
        match &mut open.asking {
            None => {
                self.asked += 1;
                open.asking = Some(Asking {
                    phone,
                    since: now,
                    conn,
                    question: self.asked,
                });
                Turn::Ask {
                    since: now,
                    comparison: comparison(token, &open.offer.pc, &phone),
                    question: self.asked,
                }
            }
            Some(a) if a.phone == phone => {
                let older = std::mem::replace(&mut a.conn, conn);
                let since = a.since;
                if older != conn {
                    self.told.insert(older, Told::Superseded);
                }
                Turn::Retry { since }
            }
            Some(_) => {
                self.end_open(Told::TwoDevices);
                Turn::TwoDevices
            }
        }
    }

    /// The person's answer to question `question` at `now`: the phone is kept as `kept`, or
    /// None for no. The answer ends the pairing; a yes keeps its token 120 s for its phone, for
    /// a `pair` that comes again (§4.2). False when the question no longer waits: the phone is
    /// then not to be kept.
    pub fn answer(&mut self, question: u64, kept: Option<String>, now: Instant) -> bool {
        if !self.asks(question, now) {
            return false;
        }
        let Some(open) = self.open.take() else {
            return false;
        };
        let Some(a) = open.asking else {
            return false;
        };
        if let Some(name) = &kept {
            self.after = Some(After {
                token: open.offer.token,
                phone: a.phone,
                at: now,
                name: name.clone(),
            });
        }
        // The connection that waits hears it; when the phone comes again instead, the token
        // kept answers it.
        self.told.insert(a.conn, Told::Answer(kept));
        true
    }

    /// The person forgot `phone`: a `pair` with the token it paired with no longer gets
    /// `paired` again.
    pub fn forget(&mut self, phone: &Fingerprint) {
        if self.after.as_ref().is_some_and(|a| a.phone == *phone) {
            self.after = None;
        }
    }

    /// The phone `phone` that asked on connection `conn` stopped (`bye`, `error`): its
    /// question is withdrawn, and the pairing stays open until its own time runs out, for the
    /// phone to scan the code again (§4.2). Nothing for a connection whose question went
    /// already. True when the person's yes came first and the connection hadn't heard it, so no
    /// `paired` carried it: the phone, which keeps nothing, wins; the yes is dropped, its token
    /// no longer pairs it again, and the PC is to forget the phone.
    pub fn withdraw(&mut self, conn: u64, phone: &Fingerprint) -> bool {
        if let Some(open) = self.open.as_mut() {
            if open.asking.as_ref().is_some_and(|a| a.conn == conn) {
                open.asking = None;
            }
        }
        let yes = matches!(self.told.remove(&conn), Some(Told::Answer(Some(_))));
        if yes {
            self.forget(phone);
        }
        yes
    }

    /// What connection `conn`, waiting for the person's answer, hears, if anything.
    pub fn hear(&mut self, conn: u64) -> Option<Told> {
        self.told.remove(&conn)
    }

    /// Connection `conn` ended: what it was to hear is no longer kept.
    pub fn ended(&mut self, conn: u64) {
        self.told.remove(&conn);
    }
}

/// A QR code's modules, dark true, by rows, and its width; Err when the text doesn't fit one.
pub fn qr_modules(text: &str) -> Result<(usize, Vec<bool>), String> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .map_err(|e| format!("the pairing code can't be drawn: {e}"))?;
    let width = code.width();
    let modules = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect();
    Ok((width, modules))
}

/// A QR code for a terminal: two rows of modules per line, in block characters, light on
/// dark as a terminal shows it most often, with its quiet zone.
pub fn qr_terminal(text: &str) -> Result<String, String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .map_err(|e| format!("the pairing code can't be drawn: {e}"))?;
    Ok(code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .quiet_zone(true)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::phone::tls::tests::{link_cert, link_vectors};

    const PC: Fingerprint = Fingerprint([0x90; 32]);
    const PHONE: Fingerprint = Fingerprint([0xE0; 32]);
    const OTHER: Fingerprint = Fingerprint([0x8E; 32]);

    fn opened(at: Instant) -> (Pairings, [u8; 16]) {
        let mut p = Pairings::default();
        let mut offer = Offer::open(vec!["192.168.1.20".parse().unwrap()], 7816, PC).unwrap();
        offer.opened = at;
        let token = offer.token;
        p.offer(offer);
        (p, token)
    }

    fn secs(t0: Instant, s: u64) -> Instant {
        t0 + Duration::from_secs(s)
    }

    fn kept() -> Option<String> {
        Some("Pixel 6".into())
    }

    #[test]
    fn a_pairing_asks_the_person_once_and_its_answer_ends_it() {
        let t0 = Instant::now();
        let (mut p, token) = opened(t0);
        assert!(p.is_open(t0) && p.is_open(secs(t0, 119)) && !p.is_open(secs(t0, 120)));
        // pair: the person is asked, with the comparison value.
        let Turn::Ask {
            since,
            comparison: value,
            question,
        } = p.pair(PHONE, &token, 1, secs(t0, 100))
        else {
            panic!("a question")
        };
        assert_eq!(since, secs(t0, 100));
        assert_eq!(value, comparison(&token, &PC, &PHONE));
        // The person has 120 s from the pair, past the code's own two minutes.
        assert!(p.is_open(secs(t0, 219)) && p.asks(question, secs(t0, 219)));
        assert!(!p.is_open(secs(t0, 220)) && !p.asks(question, secs(t0, 220)));
        assert_eq!(p.hear(1), None);
        assert!(
            !p.answer(question + 1, kept(), secs(t0, 101)),
            "another question"
        );
        assert!(p.answer(question, kept(), secs(t0, 101)));
        assert_eq!(p.hear(2), None, "another connection hears nothing");
        assert_eq!(p.hear(1), Some(Told::Answer(kept())));
        assert_eq!(p.hear(1), None, "once");
        assert!(!p.is_open(secs(t0, 102)) && !p.asks(question, secs(t0, 102)));
        assert!(
            !p.answer(question, kept(), secs(t0, 102)),
            "answered already"
        );
        // pair-retry-after-accept: the same key and token, within 120 s, are paired again;
        // from another key, or later, as when no pairing is open.
        assert!(matches!(
            p.pair(PHONE, &token, 3, secs(t0, 220)),
            Turn::Again { name } if Some(&name) == kept().as_ref()
        ));
        assert!(matches!(
            p.pair(OTHER, &token, 4, secs(t0, 150)),
            Turn::NoPairing
        ));
        assert!(matches!(
            p.pair(PHONE, &token, 5, secs(t0, 221)),
            Turn::NoPairing
        ));

        // pair-refused: nothing kept.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(p.answer(question, None, t0));
        assert_eq!(p.hear(1), Some(Told::Answer(None)));
        assert!(matches!(p.pair(PHONE, &token, 2, t0), Turn::NoPairing));
        // pair-no-answer: too late to answer.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(!p.answer(question, kept(), secs(t0, 120)));
        assert!(matches!(
            p.pair(PHONE, &token, 2, secs(t0, 120)),
            Turn::NoPairing
        ));
        // pair-expired, pair-closed: no pairing.
        let (mut p, token) = opened(t0);
        assert!(matches!(
            p.pair(PHONE, &token, 1, secs(t0, 120)),
            Turn::NoPairing
        ));
        p.close();
        assert!(!p.is_open(t0) && matches!(p.pair(PHONE, &token, 1, t0), Turn::NoPairing));
    }

    #[test]
    fn the_same_phone_retries_and_a_second_device_stops_the_pairing() {
        // pair-retry: the newer connection waits in place of the older; the question stays,
        // its 120 s from the first pair.
        let t0 = Instant::now();
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(
            matches!(p.pair(PHONE, &token, 2, secs(t0, 1)), Turn::Retry { since } if since == t0)
        );
        assert_eq!(p.hear(1), Some(Told::Superseded));
        assert!(p.asks(question, secs(t0, 1)) && !p.asks(question, secs(t0, 120)));
        assert!(p.answer(question, kept(), secs(t0, 2)));
        assert_eq!(p.hear(1), None);
        assert_eq!(p.hear(2), Some(Told::Answer(kept())));
        // pair-retry-after-accept: the answer came while no connection waited.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        p.ended(1);
        assert!(p.answer(question, kept(), secs(t0, 1)));
        p.ended(1);
        assert!(matches!(
            p.pair(PHONE, &token, 2, secs(t0, 2)),
            Turn::Again { .. }
        ));
        assert_eq!(p.hear(1), None);
        // Forgotten since: the token no longer pairs it again.
        p.forget(&OTHER);
        assert!(matches!(
            p.pair(PHONE, &token, 3, secs(t0, 3)),
            Turn::Again { .. }
        ));
        p.forget(&PHONE);
        assert!(matches!(
            p.pair(PHONE, &token, 4, secs(t0, 4)),
            Turn::NoPairing
        ));

        // pair-two-devices: another key with the token, while the person is asked.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(matches!(p.pair(OTHER, &token, 2, t0), Turn::TwoDevices));
        assert_eq!(p.hear(1), Some(Told::TwoDevices));
        assert!(!p.is_open(t0) && !p.asks(question, t0));
        assert!(!p.answer(question, kept(), t0));
        assert!(matches!(p.pair(PHONE, &token, 3, t0), Turn::NoPairing));

        // The phone stops (bye, error): the question is withdrawn, the pairing stays open until
        // the code's own time runs out, and the phone may ask again.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, secs(t0, 100)) else {
            panic!("a question")
        };
        assert!(!p.withdraw(2, &OTHER));
        assert!(
            p.asks(question, secs(t0, 100)),
            "another connection's withdrawal"
        );
        assert!(!p.withdraw(1, &PHONE));
        assert!(!p.asks(question, secs(t0, 100)));
        assert!(!p.answer(question, kept(), secs(t0, 100)));
        assert_eq!(p.hear(1), None);
        assert!(p.is_open(secs(t0, 119)) && !p.is_open(secs(t0, 120)));
        assert!(matches!(
            p.pair(PHONE, &token, 2, secs(t0, 101)),
            Turn::Ask { .. }
        ));

        // The phone stops as the person accepts, before its connection heard the yes: the yes
        // is dropped, and the token no longer pairs it again (After goes with it), as no
        // `paired` reached the phone.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(p.answer(question, kept(), secs(t0, 1)));
        assert!(p.withdraw(1, &PHONE), "the yes undone");
        assert_eq!(p.hear(1), None);
        assert!(matches!(
            p.pair(PHONE, &token, 2, secs(t0, 2)),
            Turn::NoPairing
        ));
        // A no, or a yes heard already, is nothing to undo.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(p.answer(question, None, secs(t0, 1)));
        assert!(!p.withdraw(1, &PHONE));
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        assert!(p.answer(question, kept(), secs(t0, 1)));
        assert!(p.hear(1).is_some());
        assert!(!p.withdraw(1, &PHONE));

        // A new pairing, or the pairing closed, while the person is asked.
        let (mut p, token) = opened(t0);
        let _ = p.pair(PHONE, &token, 1, t0);
        p.offer(Offer::open(Vec::new(), 7816, PC).unwrap());
        assert_eq!(p.hear(1), Some(Told::Replaced));
        assert!(p.is_open(Instant::now()));
        p.close();
        assert_eq!(p.hear(1), None, "no question waited");
        let (mut p, token) = opened(t0);
        let _ = p.pair(PHONE, &token, 1, t0);
        p.close();
        assert_eq!(p.hear(1), Some(Told::Closed));
        assert!(!p.is_open(t0));

        // pair-wrong-while-asking: another device's third wrong token, while the person is
        // asked, stops the pairing.
        let (mut p, token) = opened(t0);
        let Turn::Ask { question, .. } = p.pair(PHONE, &token, 1, t0) else {
            panic!("a question")
        };
        let wrong = [0x91; 16];
        assert!(matches!(
            p.pair(OTHER, &wrong, 2, t0),
            Turn::Wrong { third: false }
        ));
        assert_eq!(p.hear(1), None);
        let _ = p.pair(OTHER, &wrong, 3, t0);
        assert!(matches!(
            p.pair(OTHER, &wrong, 4, t0),
            Turn::Wrong { third: true }
        ));
        assert_eq!(p.hear(1), Some(Told::WrongCodes));
        assert!(!p.is_open(t0) && !p.answer(question, kept(), t0));
    }

    /// A yes taken back: a phone kept before gets its earlier entry back, name, date and
    /// place; a new one goes.
    #[test]
    fn a_yes_is_taken_back_to_what_the_pc_kept_before() {
        let entry = |device: &str, b: u8, paired: &str| Paired {
            device: device.into(),
            fingerprint: Fingerprint([b; 32]),
            paired: paired.into(),
            last_linked: String::new(),
        };
        let kept = vec![
            entry("Pixel 6", 1, "2026-12-01"),
            entry("Pixel 7", 2, "2026-12-02"),
        ];
        let mut phones = kept.clone();
        let (name, before) = keep(&mut phones, "Pixel 6a", Fingerprint([1; 32]));
        assert_eq!(name, "Pixel 6a");
        assert_eq!(phones[1].device, "Pixel 6a", "moved, renamed, dated today");
        before.undo(&mut phones);
        assert_eq!(phones, kept);

        let (_, before) = keep(&mut phones, "Pixel 8", Fingerprint([3; 32]));
        assert_eq!(phones.len(), 3);
        before.undo(&mut phones);
        assert_eq!(phones, kept);
        Before::new_phone(Fingerprint([2; 32])).undo(&mut phones);
        assert_eq!(phones, [entry("Pixel 6", 1, "2026-12-01")]);
    }

    #[test]
    fn a_new_phone_gets_a_name_of_its_own() {
        let p = |n: &str| Paired {
            device: n.into(),
            fingerprint: Fingerprint([0; 32]),
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        };
        assert_eq!(unique_name("Pixel 6", &[]), "Pixel 6");
        assert_eq!(unique_name(" Pixel 6 ", &[p("Pixel 6")]), "Pixel 6 (2)");
        assert_eq!(
            unique_name("Pixel 6", &[p("Pixel 6"), p("Pixel 6 (2)")]),
            "Pixel 6 (3)"
        );
        assert_eq!(unique_name("  ", &[]), "");
        // Two names the cleaning emptied: "Phone (NFC)" and "Phone (2) (NFC)"; a model named
        // "Phone" is a name of its own, "Phone Phone (NFC)".
        let first = unique_name("\u{200B}", &[]);
        let second = unique_name("\u{FEFF}", &[p(&first)]);
        assert_eq!((first.as_str(), second.as_str()), ("", "(2)"));
        assert_eq!(super::super::reader_name(&first), "Phone (NFC)");
        assert_eq!(super::super::reader_name(&second), "Phone (2) (NFC)");
        let model = unique_name("Phone", &[p(&first), p(&second)]);
        assert_eq!(model, "Phone");
        assert_eq!(super::super::reader_name(&model), "Phone Phone (NFC)");
        // A phone named "(2)" beside them gets a name of its own.
        let named = unique_name("(2)", &[p(""), p("(2)")]);
        assert_eq!(named, "(2) (2)");
        assert_eq!(super::super::reader_name(&named), "Phone (2) (2) (NFC)");
        // The emptied ones are found by their shown names, "Phone" and "Phone (2)", or their
        // readers'.
        let paired = [p("Pixel 6"), p(""), p("(2)")];
        assert_eq!(find(&paired, "phone"), Some(1));
        assert_eq!(find(&paired, "Phone (NFC)"), Some(1));
        assert_eq!(find(&paired, "Phone (2)"), Some(2));
        assert_eq!(find(&paired, "phone (2)"), Some(2));
        assert_eq!(find(&paired, "Phone (2) (NFC)"), Some(2));
    }

    #[test]
    fn a_phone_paired_again_keeps_one_record_and_is_found_by_name_reader_or_number() {
        let mut paired = Vec::new();
        assert_eq!(add(&mut paired, "Pixel 6", Fingerprint([1; 32])), "Pixel 6");
        assert_eq!(
            add(&mut paired, "Pixel 6", Fingerprint([2; 32])),
            "Pixel 6 (2)"
        );
        // The first, paired again: the same certificate, one record, last.
        assert_eq!(add(&mut paired, "Pixel 6", Fingerprint([1; 32])), "Pixel 6");
        assert_eq!(paired.len(), 2);
        assert_eq!(paired[1].fingerprint, Fingerprint([1; 32]));
        assert_eq!(find(&paired, "Pixel 6 (2)"), Some(0));
        assert_eq!(find(&paired, "phone pixel 6 (nfc)"), None);
        assert_eq!(find(&paired, "Phone Pixel 6 (NFC)"), Some(1));
        assert_eq!(find(&paired, "pixel 6"), Some(1));
        assert_eq!(find(&paired, "2"), Some(1));
        assert_eq!(find(&paired, "3"), None);
        assert_eq!(find(&paired, "Galaxy"), None);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_806), (2026, 12, 19));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(today().len(), 10);
    }

    fn hex16(text: &str) -> [u8; 16] {
        let bytes: Vec<u8> = text
            .split(' ')
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        bytes.try_into().unwrap()
    }

    #[test]
    fn the_qr_code_vectors() {
        let all = link_vectors("pairing_qr");
        assert!(all.len() >= 3);
        for v in all {
            let offer = Offer {
                addresses: v["addresses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| a.as_str().unwrap().parse().unwrap())
                    .collect(),
                port: v["port"].as_u64().unwrap() as u16,
                pc: Fingerprint::parse(v["fingerprint"].as_str().unwrap()).unwrap(),
                token: hex16(v["token"].as_str().unwrap()),
                opened: Instant::now(),
            };
            assert_eq!(offer.code_text(), v["qr"].as_str().unwrap(), "{v}");
        }
    }

    #[test]
    fn the_comparison_vectors() {
        let all = link_vectors("comparison");
        assert!(all.len() >= 4);
        let fp = |v: &serde_json::Value, key: &str| {
            Fingerprint::of(&link_cert(v[key].as_str().unwrap())).unwrap()
        };
        for v in all {
            assert_eq!(
                comparison(
                    &hex16(v["token"].as_str().unwrap()),
                    &fp(&v, "pc_certificate"),
                    &fp(&v, "phone_certificate")
                ),
                v["value"].as_str().unwrap(),
                "{v}"
            );
        }
    }

    #[test]
    fn the_code_is_drawn_for_the_window_and_the_terminal() {
        let o = Offer::open(
            vec!["192.168.1.20".parse().unwrap(), "fe80::1".parse().unwrap()],
            7816,
            Fingerprint([0xA1; 32]),
        )
        .unwrap();
        let text = o.code_text();
        let (w, modules) = qr_modules(&text).expect("a code");
        assert_eq!(modules.len(), w * w);
        assert!(w >= 21, "{w}");
        let t = qr_terminal(&text).expect("a code");
        assert!(t.lines().count() >= w / 2, "{t}");
    }
}
