// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A phone in process, as `--demo` shows one and the tests drive one: the app's part as the
//! study describes it (the ATR built per PC/SC part 3, GET DATA of class FF answered by the
//! phone, every other command passed to the card), over a card of the fake reader
//! (`reader::fake`), which scripts what the card answers, takes it away or puts it back. Its
//! card may be a storage card (phone link §8.3, §8.5): the fake card then answers the class FF
//! commands the phone would carry out, as its script says.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::codec::{StorageClass, Tag, Tech};
use super::link::{
    Activation, Answer, Command, Facts, Failure, Gone, Limits, PhoneLink, Reader, Stop, View, Words,
};
use crate::reader::fake::{FakeCard, FakeSystem};
use crate::reader::{CardLink, Disp, Error, Proto, Protocol, Share};

/// How often the phone's own time looks whether its command was stopped.
const STEP: Duration = Duration::from_millis(5);

/// The longest command the phones measured send (`IsoDep.getMaxTransceiveLength`).
pub const MAX_COMMAND: usize = 65_279;

/// The fake reader holding the phone's card.
pub const CARD_READER: &str = "phone";

/// A contactless card of type A, as the phone sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeA {
    /// Its identifier (`Tag.getId()`).
    pub uid: Vec<u8>,
    /// Its historical bytes, from its ATS (`IsoDep.getHistoricalBytes()`).
    pub historical: Vec<u8>,
}

impl TypeA {
    /// The ATR PC/SC part 3 gives a contactless card (3.1.3.2.3.1): 3B 8n 80 01, the n
    /// historical bytes, and the check byte, the XOR of the bytes after 3B.
    pub fn atr(&self) -> Vec<u8> {
        let n = self.historical.len().min(15);
        let mut atr = vec![0x3B, 0x80 | n as u8, 0x80, 0x01];
        atr.extend(&self.historical[..n]);
        let tck = atr[1..].iter().fold(0u8, |x, b| x ^ b);
        atr.push(tck);
        atr
    }
}

/// What the app answers itself (phone link §8.4, §8.5): GET DATA (PC/SC part 3, 3.2.2.1.3) for
/// any card, from what it told of it (`facts`); `6A 81` to any other class FF instruction for an
/// ISO-DEP card; `68 00` to a command of another class for a storage card, which takes no APDU.
/// For a storage card, `6A 81` to an instruction §8.5's table doesn't give for its class
/// (`refused`). None for any other command, which goes to the card: for a storage card, the
/// class FF commands the phone would carry out, which the fake card answers as its script says.
pub fn reader_answer(facts: &Facts, iso_dep: bool, apdu: &[u8]) -> Option<Vec<u8>> {
    let [0xFF, ins, ..] = apdu else {
        return (!iso_dep).then(|| vec![0x68, 0x00]);
    };
    if *ins != 0xCA && iso_dep {
        return Some(vec![0x6A, 0x81]);
    }
    if refused(facts, apdu) {
        return Some(vec![0x6A, 0x81]);
    }
    if *ins != 0xCA {
        return None;
    }
    // 5 bytes, no data and a short Le.
    let [_, _, p1, p2, le] = apdu else {
        return Some(vec![0x67, 0x00]);
    };
    if *p2 != 0x00 || !matches!(p1, 0x00 | 0x01 | 0xF0..=0xF8) {
        return Some(vec![0x6B, 0x00]);
    }
    let tag = &facts.tag;
    let data: Option<Vec<u8>> = match (*p1, &tag.tech) {
        (0x00, _) => Some(tag.uid.clone()),
        (0x01, Tech::A { .. }) if iso_dep => facts.historical.clone(),
        (0xF0, Tech::A { atqa, .. }) => Some(atqa.to_vec()),
        (0xF1, Tech::A { sak, .. }) => Some(vec![*sak]),
        (
            0xF2,
            Tech::B {
                application_data, ..
            },
        ) => Some(application_data.to_vec()),
        (0xF3, Tech::B { protocol_info, .. }) => Some(protocol_info.clone()),
        (0xF4, Tech::F { pmm, .. }) => Some(pmm.to_vec()),
        (0xF5, Tech::F { system_code, .. }) => Some(system_code.to_vec()),
        (0xF6, Tech::V { dsfid, .. }) => Some(vec![*dsfid]),
        (0xF7, Tech::V { response_flags, .. }) => Some(vec![*response_flags]),
        (0xF8, Tech::B { .. }) if iso_dep => facts.hi_layer_response.clone(),
        _ => None,
    };
    let Some(mut data) = data.filter(|d| !d.is_empty()) else {
        return Some(vec![0x6A, 0x81]);
    };
    // Le 00 or the data's length: all of it; longer: all of it, and the end came first; shorter:
    // the length to ask for (ISO/IEC 7816-4's 6C xx).
    let le = usize::from(*le);
    let n = data.len();
    match le {
        0 => data.extend([0x90, 0x00]),
        _ if le == n => data.extend([0x90, 0x00]),
        _ if le > n => data.extend([0x62, 0x82]),
        _ => return Some(vec![0x6C, u8::try_from(n).unwrap_or(0)]),
    }
    Some(data)
}

/// A class FF command §8.5's table doesn't give a storage card of its class: the first class
/// the phone told (`MifareClassic`, `MifareUltralight`), else its technology's (`NfcA`, `NfcB`,
/// `NfcF`, `NfcV`). LOAD KEYS and GET DATA go for every class, and the transparent exchange
/// (`FF C2 00 00`, `FF C2 00 01`) for each but `MifareClassic`, which takes `FF C2 00 00` only;
/// READ BINARY and UPDATE BINARY go for `MifareClassic`, `MifareUltralight` and `NfcV`; GENERAL
/// AUTHENTICATE for `MifareClassic` only. Any other instruction is refused.
fn refused(facts: &Facts, apdu: &[u8]) -> bool {
    let class = facts.tag.storage_classes.first().copied();
    let classic = class == Some(StorageClass::MifareClassic);
    let blocks = class.is_some() || matches!(facts.tag.tech, Tech::V { .. });
    match apdu {
        [_, 0xCA | 0x82, ..] => false,
        [_, 0xB0 | 0xD6, ..] => !blocks,
        [_, 0x86, ..] => !classic,
        [_, 0xC2, 0x00, 0x01, ..] => classic,
        [_, 0xC2, ..] => false,
        _ => true,
    }
}

/// A simulated phone holding a card of a fake reader: an ISO-DEP card of type A, unless told
/// otherwise (`type_b`, `storage`).
pub struct Simulated {
    limits: Limits,
    /// What the phone tells of its card when it isn't type A (`type_b`, `storage`).
    told: Option<Tech>,
    /// A storage card's longest frame and its name in the ATR (NN NN, §8.3); None for an
    /// ISO-DEP card.
    storage: Option<(usize, [u8; 2])>,
    /// The card on the phone, or the one last laid on it (`lay_another`).
    card: Mutex<TypeA>,
    /// The fake reader `CARD_READER`, which holds the card.
    reader: FakeSystem,
    /// The phone's connection to the card, and the reader's count of cards in and out then:
    /// held during a command, apart from `state`, which the reader's state reads meanwhile.
    conn: Mutex<Option<(Box<dyn CardLink>, u64)>>,
    state: Mutex<State>,
    /// How long the phone takes on each command (a real one takes a few milliseconds), before
    /// the card has it: outside its measure, as the network is.
    pub delay: Duration,
    /// The measure it gives each command the card answers (`us`, §6), in place of the time the
    /// fake card took: a test's, far from the time the command takes.
    pub measure: Option<Duration>,
}

#[derive(Default)]
struct State {
    /// The activation now: its number, and the reader's count of cards in and out then.
    current: Option<(u64, u64)>,
    /// The last activation's number: the next is one more (§8.2).
    last: u64,
    /// How the activations that ended did.
    ended: HashMap<u64, Gone>,
    /// The person at the phone stopped the link (`stop`).
    stopped: Option<String>,
    /// The phone's app left the screen (`away`): reader mode is off.
    away: bool,
    /// Reads of the phone's state that find its reader not there, its card's activation kept
    /// (`missing_once`).
    missing: u32,
    /// The words of the commands it took, for its screen (§9.5).
    heard: Vec<Words>,
    /// The time each command it took gave the card (§9.3).
    times: Vec<Duration>,
}

impl Simulated {
    /// A phone with `card`, answering as `reader` scripts it: `reader`'s first reader must be
    /// `CARD_READER` (`reader_for`).
    pub fn new(card: TypeA, reader: FakeSystem) -> Simulated {
        Simulated {
            limits: Limits {
                max_command: MAX_COMMAND,
                extended: true,
            },
            told: None,
            storage: None,
            card: Mutex::new(card),
            reader,
            conn: Mutex::new(None),
            state: Mutex::new(State {
                // The first activation's number: the app draws it at random (§8.2); the demo's
                // is made up.
                last: FIRST_ACTIVATION - 1,
                ..State::default()
            }),
            delay: Duration::ZERO,
            measure: None,
        }
    }

    /// A fake reader for a phone's card: `CARD_READER`, holding `card`; unknown commands get
    /// 6D 00.
    pub fn reader_for(card: &TypeA) -> FakeSystem {
        FakeSystem::with_card(CARD_READER, &card.atr())
    }

    /// The phone's limits for its card.
    pub fn with_limits(mut self, limits: Limits) -> Simulated {
        self.limits = limits;
        self
    }

    /// The phone tells its card a type B card (ISO/IEC 14443-3) with this application data and
    /// protocol information, which `card`'s historical bytes hold, as PC/SC part 3 builds a
    /// type B card's ATR from them; its answer to ATTRIB added nothing.
    pub fn type_b(mut self, application_data: [u8; 4], protocol_info: Vec<u8>) -> Simulated {
        self.told = Some(Tech::B {
            application_data,
            protocol_info,
        });
        self
    }

    /// The phone tells its card a storage card of technology `tech`, its identifier `card`'s
    /// UID, the class that serves it sending frames of `max_frame` bytes at most and naming it
    /// `name` (NN NN) in the ATR it builds (§8.3). It takes commands of `max_frame` + 30 bytes
    /// for it, in extended form too (§6.1), and answers GET DATA itself; the fake card answers
    /// the other class FF commands, as its script says.
    pub fn storage(mut self, tech: Tech, max_frame: usize, name: [u8; 2]) -> Simulated {
        self.told = Some(tech);
        self.storage = Some((max_frame, name));
        self.limits = Limits {
            max_command: max_frame + 30,
            extended: true,
        };
        self
    }

    /// The ATR the phone builds for its card (§8.3): a storage card's, 20 bytes, its standard
    /// (SS) by its technology; else an ISO-DEP card's.
    pub fn atr(&self) -> Vec<u8> {
        let Some((_, name)) = self.storage else {
            return self.card().atr();
        };
        let ss = match &self.told {
            Some(Tech::B { .. }) => 0x07,
            Some(Tech::F { .. }) => 0x11,
            Some(Tech::V { .. }) => 0x0B,
            _ => 0x03,
        };
        let mut atr = vec![0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C];
        atr.extend([0xA0, 0x00, 0x00, 0x03, 0x06, ss, name[0], name[1]]);
        atr.extend([0x00; 4]);
        let tck = atr[1..].iter().fold(0u8, |x, b| x ^ b);
        atr.push(tck);
        atr
    }

    /// What the phone tells of its card (§6.1, `card`).
    fn facts(&self) -> Facts {
        Facts {
            tag: Tag {
                uid: self.card().uid,
                tech: self.tech(),
                storage_classes: Vec::new(),
            },
            historical: self.historical(),
            hi_layer_response: None,
        }
    }

    /// What the phone tells of its card's technology: type A, made up for ApduStudio as
    /// ISO/IEC 14443-3 codes it (a UID of 4 bytes, a card that follows ISO/IEC 14443-4, or a
    /// storage card that doesn't), unless told otherwise.
    fn tech(&self) -> Tech {
        match (&self.told, self.storage) {
            (Some(tech), _) => tech.clone(),
            (None, None) => Tech::A {
                atqa: [0x04, 0x00],
                sak: 0x20,
            },
            (None, Some(_)) => Tech::A {
                atqa: [0x44, 0x00],
                sak: 0x00,
            },
        }
    }

    /// An ISO-DEP card of type A's historical bytes; None for another card.
    fn historical(&self) -> Option<Vec<u8>> {
        (self.told.is_none() && self.storage.is_none()).then(|| self.card().historical)
    }

    /// The card on the phone, or the one last laid on it.
    fn card(&self) -> TypeA {
        self.card
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Takes the card away (false) or lays it back (true).
    pub fn lay(&self, on: bool) {
        self.reader.set_card(on.then(|| FakeCard {
            atr: self.card().atr(),
            protocol: Protocol::T1,
        }));
    }

    /// Takes the card away, and lays another on the phone: its commands go to the same fake
    /// reader, as `reader_for` scripted it.
    #[cfg(test)]
    pub fn lay_another(&self, card: TypeA) {
        self.lay(false);
        *self.card.lock().unwrap_or_else(PoisonError::into_inner) = card;
        self.lay(true);
    }

    /// The person at the phone stops the link.
    pub fn stop(&self, why: &str) {
        self.lock().stopped = Some(why.to_string());
    }

    /// The phone links again, its card activated as it was (§8.2: the same number while it
    /// stayed on the phone).
    pub fn link_again(&self) {
        self.lock().stopped = None;
    }

    /// The phone's app leaves the screen (true), the link staying up, or comes back (false).
    /// Reader mode stops, and the card's activation with it: the phone sends `card` `out`,
    /// then `reader` `away` (§8.2). Back, it activates the card still on it under a new number.
    pub fn away(&self, away: bool) {
        self.lock().away = away;
    }

    /// The next read of the phone's state finds its reader not there, and the one after it
    /// back, the card's activation kept: a link that drops and comes back with the same card
    /// between two reads (§8.2).
    pub fn missing_once(&self) {
        self.lock().missing = 1;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The words of the commands it took, in order: what a phone's screen would show.
    pub fn heard(&self) -> Vec<Words> {
        self.lock().heard.clone()
    }

    /// How many times it reset a card (§10.2): its field off and on.
    pub fn resets(&self) -> usize {
        self.lock()
            .ended
            .values()
            .filter(|g| **g == Gone::Reset)
            .count()
    }

    /// The time each command it took gave the card, in order.
    pub fn times(&self) -> Vec<Duration> {
        self.lock().times.clone()
    }

    fn conn(&self) -> MutexGuard<'_, Option<(Box<dyn CardLink>, u64)>> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reader's count of cards in and out, and whether a card is there.
    fn reader_card(&self) -> (u64, bool) {
        let s = self
            .reader
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        s.readers
            .first()
            .map(|r| (r.inserted, r.card.is_some()))
            .unwrap_or((0, false))
    }

    /// The activation now, as the phone would have reported it: a card that left ended its
    /// activation (`card` `out`), a card laid starts one.
    fn activation(&self) -> Option<u64> {
        let (count, there) = self.reader_card();
        let mut s = self.lock();
        if let Some((n, at)) = s.current {
            if s.away || !there || at != count {
                s.ended.insert(n, Gone::Removed);
                s.current = None;
            }
        }
        if s.current.is_none() && there && !s.away {
            s.last += 1;
            s.current = Some((s.last, count));
        }
        s.current.map(|(n, _)| n)
    }

    /// Whether `card` is the activation now: `stale` or `no_card` otherwise (§9.1).
    fn current(&self, card: u64) -> Result<(), Failure> {
        match self.activation() {
            Some(n) if n == card => Ok(()),
            _ => Err(Failure::CardGone),
        }
    }
}

/// The demo's first activation number (§8.2): made up.
pub const FIRST_ACTIVATION: u64 = 1041;

impl PhoneLink for Simulated {
    fn view(&self) -> View {
        let card = self.activation().map(|number| Activation {
            number,
            atr: self.atr(),
            limits: self.limits,
            max_frame: self.storage.map(|(frame, _)| frame),
            uid: self.card().uid,
            facts: Some(Box::new(self.facts())),
        });
        let left = self
            .lock()
            .ended
            .values()
            .filter(|g| **g == Gone::Removed)
            .count();
        let away = {
            let mut s = self.lock();
            let missing = s.missing > 0;
            s.missing = s.missing.saturating_sub(1);
            s.away || missing
        };
        View {
            reader: Some(if away { Reader::Away } else { Reader::Ready }),
            card,
            left: u32::try_from(left).unwrap_or(u32::MAX),
        }
    }

    fn gone(&self, number: u64) -> Gone {
        self.lock()
            .ended
            .get(&number)
            .copied()
            .unwrap_or(Gone::Removed)
    }

    fn transmit(
        &self,
        card: u64,
        command: &Command,
        _wait: Duration,
        stop: &Stop,
    ) -> Result<Answer, Failure> {
        if self.lock().stopped.is_some() {
            return Err(Failure::Ended);
        }
        let t = Instant::now();
        self.current(card)?;
        {
            let mut state = self.lock();
            state.heard.push(command.words.clone());
            state.times.push(command.timeout);
        }
        // The phone's own time, before the card has the command: a stop meanwhile drops it,
        // and nothing reaches the card (§9.4).
        let until = t + self.delay;
        while !stop.asked() && Instant::now() < until {
            std::thread::sleep(until.saturating_duration_since(Instant::now()).min(STEP));
        }
        if stop.asked() {
            return Err(Failure::Cancelled);
        }
        if let Some(bytes) = reader_answer(&self.facts(), self.storage.is_none(), &command.apdu) {
            return Ok(Answer {
                bytes,
                took: Duration::ZERO,
            });
        }
        let (count, _) = self.reader_card();
        let mut conn = self.conn();
        // A card that came since the last command: the phone connects to it, as the app does
        // when a card is found.
        if conn.as_ref().is_some_and(|(_, at)| *at != count) {
            *conn = None;
        }
        if conn.is_none() {
            let mut system = (self.reader.raw_opener())().map_err(|_| Failure::Failed)?;
            let link = system
                .connect(CARD_READER, Share::Exclusive, Proto::T1)
                .map_err(|_| Failure::Lost)?;
            *conn = Some((link, count));
        }
        let (link, _) = conn.as_mut().expect("connected");
        // The phone's measure: the card's exchange alone (§6, `us`).
        let at = Instant::now();
        match link.transmit(&command.apdu, 65_538) {
            Ok(bytes) => Ok(Answer {
                bytes,
                took: self.measure.unwrap_or_else(|| at.elapsed()),
            }),
            Err(Error::RemovedCard | Error::NoSmartcard) => {
                *conn = None;
                Err(Failure::Lost)
            }
            Err(Error::Timeout) => Err(Failure::Timeout(None)),
            Err(_) => Err(Failure::Failed),
        }
    }

    fn reset(&self, card: u64, _wait: Duration) -> Result<u64, Failure> {
        if self.lock().stopped.is_some() {
            return Err(Failure::Ended);
        }
        match self.activation() {
            Some(n) if n == card => {}
            Some(_) => return Err(Failure::CardGone),
            None => return Err(Failure::NotFoundAgain),
        }
        let mut conn = self.conn();
        if let Some((mut link, at)) = conn.take() {
            // The field off and on: the card starts again.
            if link
                .reconnect(Share::Exclusive, Proto::T1, Disp::Reset)
                .is_ok()
            {
                *conn = Some((link, at));
            }
        }
        drop(conn);
        let mut s = self.lock();
        s.ended.insert(card, Gone::Reset);
        s.last += 1;
        let next = s.last;
        if let Some((n, _)) = s.current.as_mut() {
            *n = next;
        }
        Ok(next)
    }

    fn ended(&self) -> Option<String> {
        self.lock().stopped.clone()
    }
}
