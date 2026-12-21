// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A phone in process, as `--demo` shows one and the tests drive one: the app's part as the
//! study describes it (the ATR built per PC/SC part 3, GET DATA of class FF answered by the
//! phone, every other command passed to the card), over a card of the fake reader
//! (`reader::fake`), which scripts what the card answers, takes it away or puts it back.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::codec::{Tag, Tech};
use super::link::{
    Activation, Answer, Command, Facts, Failure, Gone, Kind, Limits, PhoneLink, Reader, Stop, View,
    Words,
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

/// What the app answers itself to PC/SC part 3's GET DATA (FF CA, 3.2.2.1.3): P1 00 the UID,
/// P1 01 the historical bytes; 6A 81 for what it doesn't support, 6C xx for the length to ask
/// for. None for any other command, which goes to the card.
pub fn reader_answer(card: &TypeA, apdu: &[u8]) -> Option<Vec<u8>> {
    let [0xFF, 0xCA, p1, p2, rest @ ..] = apdu else {
        return None;
    };
    let data = match (*p1, *p2) {
        (0x00, 0x00) => &card.uid,
        (0x01, 0x00) => &card.historical,
        _ => return Some(vec![0x6A, 0x81]),
    };
    // Le: 00 asks for all of it; another length must be the one there is.
    match rest {
        [] | [0x00] => {}
        [le] if usize::from(*le) == data.len() => {}
        [_] => return Some(vec![0x6C, u8::try_from(data.len()).unwrap_or(0)]),
        _ => return Some(vec![0x6A, 0x81]),
    }
    let mut out = data.clone();
    out.extend([0x90, 0x00]);
    Some(out)
}

/// A simulated phone holding a type A card of a fake reader.
pub struct Simulated {
    limits: Limits,
    /// What the phone tells of its card when it isn't type A (`type_b`, `nfc_f`).
    told: Option<Tech>,
    card: TypeA,
    /// The fake reader `CARD_READER`, which holds the card.
    reader: FakeSystem,
    /// The phone's connection to the card, and the reader's count of cards in and out then:
    /// held during a command, apart from `state`, which the reader's state reads meanwhile.
    conn: Mutex<Option<(Box<dyn CardLink>, u64)>>,
    state: Mutex<State>,
    /// How long the phone takes on each command (a real one takes a few milliseconds).
    pub delay: Duration,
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
            card,
            reader,
            conn: Mutex::new(None),
            state: Mutex::new(State {
                // The first activation's number: the app draws it at random (§8.2); the demo's
                // is made up.
                last: FIRST_ACTIVATION - 1,
                ..State::default()
            }),
            delay: Duration::ZERO,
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

    /// The phone tells its card an NFC-F card (JIS X 6319-4) with this PMm and system code, its
    /// IDm `card`'s UID: a card that takes no APDUs, which no command reaches through a phone.
    pub fn nfc_f(mut self, pmm: [u8; 8], system_code: [u8; 2]) -> Simulated {
        self.told = Some(Tech::F { pmm, system_code });
        self
    }

    /// Takes the card away (false) or lays it back (true).
    pub fn lay(&self, on: bool) {
        self.reader.set_card(on.then(|| FakeCard {
            atr: self.card.atr(),
            protocol: Protocol::T1,
        }));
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
            kind: match &self.told {
                Some(Tech::F { .. }) => Kind::Other { tech: "NFC-F" },
                _ => Kind::Apdu {
                    atr: self.card.atr(),
                    limits: self.limits,
                },
            },
            uid: self.card.uid.to_vec(),
            // Made up for ApduStudio, as ISO/IEC 14443-3 codes them: a UID of 4 bytes, a card
            // that follows ISO/IEC 14443-4.
            facts: Some(Box::new(match &self.told {
                None => Facts {
                    tag: Tag {
                        uid: self.card.uid.to_vec(),
                        tech: Tech::A {
                            atqa: [0x04, 0x00],
                            sak: 0x20,
                        },
                        storage_classes: Vec::new(),
                    },
                    historical: Some(self.card.historical.clone()),
                    hi_layer_response: None,
                },
                Some(tech) => Facts {
                    tag: Tag {
                        uid: self.card.uid.to_vec(),
                        tech: tech.clone(),
                        storage_classes: Vec::new(),
                    },
                    historical: None,
                    hi_layer_response: None,
                },
            })),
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
        if let Some(bytes) = reader_answer(&self.card, &command.apdu) {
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
        match link.transmit(&command.apdu, 65_538) {
            Ok(bytes) => Ok(Answer {
                bytes,
                took: t.elapsed(),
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
