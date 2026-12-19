// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A phone in process, as `--demo` shows one and the tests drive one: the app's part as the
//! study describes it (the ATR built per PC/SC part 3, GET DATA of class FF answered by the
//! phone, every other command passed to the card), over a card of the fake reader
//! (`reader::fake`), which scripts what the card answers, takes it away or puts it back.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::link::{Answer, Card, Command, Failure, Limits, PhoneLink};
use crate::reader::fake::{FakeCard, FakeSystem};
use crate::reader::{CardLink, Disp, Error, Proto, Protocol, Share};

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
    /// Activations again (resets): each is a card come again.
    resets: u64,
    /// The person at the phone stopped the link (`stop`).
    ended: Option<String>,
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
            card,
            reader,
            conn: Mutex::new(None),
            state: Mutex::new(State::default()),
            delay: Duration::ZERO,
        }
    }

    /// A fake reader for a phone's card: `CARD_READER`, holding `card`; unknown commands get
    /// 6D 00.
    pub fn reader_for(card: &TypeA) -> FakeSystem {
        FakeSystem::with_card(CARD_READER, &card.atr())
    }

    /// The phone's limits.
    pub fn with_limits(mut self, limits: Limits) -> Simulated {
        self.limits = limits;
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
        self.lock().ended = Some(why.to_string());
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
}

impl PhoneLink for Simulated {
    fn limits(&self) -> Limits {
        self.limits
    }

    fn card(&self) -> Card {
        let (count, there) = self.reader_card();
        Card {
            atr: there.then(|| self.card.atr()),
            arrivals: count + self.lock().resets,
        }
    }

    fn transmit(&self, command: &Command, _wait: Duration) -> Result<Answer, Failure> {
        if let Some(why) = self.lock().ended.clone() {
            return Err(Failure::Ended(why));
        }
        let t = Instant::now();
        let (count, there) = self.reader_card();
        if !there {
            return Err(Failure::NoCard);
        }
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        if let Some(bytes) = reader_answer(&self.card, &command.apdu) {
            return Ok(Answer {
                bytes,
                took: Duration::ZERO,
            });
        }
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
                .map_err(|_| Failure::CardGone)?;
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
                Err(Failure::CardGone)
            }
            Err(Error::Timeout) => Err(Failure::Timeout),
            Err(_) => Err(Failure::Failed),
        }
    }

    fn reset(&self, _wait: Duration) -> Result<(), Failure> {
        if let Some(why) = self.lock().ended.clone() {
            return Err(Failure::Ended(why));
        }
        if !self.reader_card().1 {
            return Err(Failure::NoCard);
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
        self.lock().resets += 1;
        Ok(())
    }

    fn ended(&self) -> Option<String> {
        self.lock().ended.clone()
    }
}
