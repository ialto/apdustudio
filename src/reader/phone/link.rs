// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What a linked phone does for its reader, whatever carries it: the link's codec, over TLS
//! (`docs/phone-link.md`), or `--demo`'s simulated phone, in process. The reader
//! (`phone::PhoneCard`) asks; the phone answers and reports. Nothing here lets the phone start
//! a command.
//!
//! The phone reports its reader's state and the card it activated, each activation numbered
//! (§8.2): a connection is bound to an activation, and the number says whether the card is
//! still the one it was made to. Nothing here derives a behaviour from the card's technology:
//! the ATR is taken as the phone gives it (§8.3), and the lengths are judged by the
//! activation's own limits (§9.2).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The phone's limits for an activation, as its `card` gave them (§6.1, §9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest command the phone sends to this card, in bytes (Android's
    /// `IsoDep.getMaxTransceiveLength`).
    pub max_command: usize,
    /// Whether it sends extended APDUs to it (`IsoDep.isExtendedLengthApduSupported`).
    pub extended: bool,
}

/// The phone's reader, as it last reported it (§8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// Reader mode is on: a card laid on the phone is activated.
    Ready,
    /// The app left the screen: Android allows reader mode in the foreground only.
    Away,
    /// The phone's NFC is off.
    NfcOff,
    /// A call to the phone's NFC service didn't return in time.
    NfcStuck,
}

impl Reader {
    /// What connecting to the reader in this state says (§8.1); None when it is ready.
    pub fn unavailable(self) -> Option<&'static str> {
        match self {
            Reader::Ready => None,
            Reader::Away => Some("The phone's app left the screen: bring it back to go on."),
            Reader::NfcOff => Some("The phone's NFC is off: turn it on in the phone's settings."),
            Reader::NfcStuck => Some(NFC_STUCK),
        }
    }
}

/// What a phone whose NFC service doesn't answer says (§8.1, §10.1).
pub const NFC_STUCK: &str =
    "The phone's NFC isn't answering: turn NFC off and on in the phone's settings.";

/// A card the phone found, under the number of its activation (§8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activation {
    /// The `card` of the phone's messages: numbers don't repeat while the app runs.
    pub number: u64,
    pub kind: Kind,
    /// The card's identifier as Android gives it (`Tag.getId()`): a long command that fails
    /// says what went through with the same one (§9.2).
    pub uid: Vec<u8>,
    /// What the phone told of the card as it found it, for Card info; None from a phone that
    /// tells none of it (a test's). Boxed: a link holds its activation, and shows it seldom.
    pub facts: Option<Box<Facts>>,
}

/// What the phone told of a card as it found it (§6.1, `card`): Android's values, for Card
/// info and the log. Nothing derives a behaviour from them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub tag: super::codec::Tag,
    /// A type A card's historical bytes, all of them; None for type B or a card `other`.
    pub historical: Option<Vec<u8>>,
    /// What a type B card added to its answer to ATTRIB, when Android gave some.
    pub hi_layer_response: Option<Vec<u8>>,
}

/// What the card is to ApduStudio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A card that takes APDUs (ISO-DEP): the ATR the phone built (§8.3), and the limits of
    /// this activation.
    Apdu { atr: Vec<u8>, limits: Limits },
    /// A card that doesn't (§8.1): its technology as `tech` names it, "NFC-F".
    Other { tech: &'static str },
}

impl Kind {
    /// The ATR of a card that takes APDUs.
    pub fn atr(&self) -> Option<&[u8]> {
        match self {
            Kind::Apdu { atr, .. } => Some(atr),
            Kind::Other { .. } => None,
        }
    }
}

/// The phone as it last reported itself: its reader, and the card activated now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// None until the link's first `reader` (§5.3).
    pub reader: Option<Reader>,
    pub card: Option<Activation>,
    /// How many activations ended with their card gone (§8.2: `card` `out`, or another card
    /// found in its place) on this link; a reset isn't counted. A card in two looks, with
    /// another count, left between them.
    pub left: u32,
}

/// How an activation ended (§8.2): what a connection bound to it gives until it reconnects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The card left (`card` `out`), or the activation isn't known: `SCARD_W_REMOVED_CARD`.
    Removed,
    /// The phone activated the card again without `out` (`card` `in`, cause `reset`):
    /// `SCARD_W_RESET_CARD`.
    Reset,
}

pub use crate::reader::Origin;

/// ApduStudio's words for a command, for the phone's screen only: the app decodes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// The command's name ("SELECT", "VERIFY"); empty when ISO/IEC 7816-4 names none.
    pub name: String,
    /// Whether it only reads: the guard's decision for an agent's call; for another, by
    /// ISO/IEC 7816-4 and PC/SC alone (`mcp::guard`).
    pub reads: bool,
    /// Whether the person approved it in the window: an agent's command that doesn't read,
    /// for its call or for the session.
    pub approved: bool,
    /// Who sent it, when known.
    pub by: Option<Origin>,
    /// Its exchange's number, as ApduStudio lists it, when known (§9.5).
    pub exchange: Option<u64>,
}

/// A command for the card on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub apdu: Vec<u8>,
    /// How long the card may take (§9.3); the phone's NFC timeout adds the transfer's time
    /// (`nfc_timeout`).
    pub timeout: Duration,
    pub words: Words,
}

/// A connection's stop (§9.4): asked from the thread that waits for its call, seen by the
/// link, which sends no command once it is asked, and cancels the one in flight.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn ask(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn asked(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// The call it was asked for ended.
    pub fn clear(&self) {
        self.0.store(false, Ordering::SeqCst);
    }

    /// Whether `other` is this connection's stop.
    pub fn same(&self, other: &Stop) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The card's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub bytes: Vec<u8>,
    /// The phone's own measure of the exchange with the card, without the network.
    pub took: Duration,
}

/// Why a request got no answer (§9.6, §10.1, §11.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `lost`: the card left during the command.
    Lost,
    /// `timeout`: the card didn't answer within the command's timeout; the phone lost it. With
    /// the NFC timeout the phone used, when it gave the card less after a failed command
    /// (`nfc_timeout`, §9.3).
    Timeout(Option<Duration>),
    /// `failed`: the command failed with the card still there.
    Failed,
    /// `stale`, or `no_card` to a command: the activation the request named ended.
    CardGone,
    /// `no_card` to a reset: the card wasn't found again.
    NotFoundAgain,
    /// `too_long`: the phone found the command too long for this card.
    TooLong,
    /// `cancelled`: stopped before it reached the card.
    Cancelled,
    /// `interrupted`: stopped while the card had it.
    Interrupted,
    /// `nfc_stuck`: a call to the phone's NFC service didn't return in time.
    NfcStuck,
    /// No response by ApduStudio's deadline: it ended the link (§9.3).
    NoResponse,
    /// No link is up, or it hasn't begun: nothing was sent.
    NotLinked,
    /// The link ended while the request awaited its response, or before it went; the request
    /// isn't sent again (§11.2).
    Ended,
    /// The person at the phone stopped the link during the request (§11.2).
    StoppedOnPhone,
}

/// A linked phone. Each call blocks until the phone answers, or `wait` has passed since its
/// turn came: the calls to one phone take turns, each bounded by its own `wait`, so a session
/// never waits for ever, whatever the network does.
pub trait PhoneLink: Send + Sync {
    /// The phone's reader and card now.
    fn view(&self) -> View;
    /// How the activation `number` ended; `Gone::Removed` for one this link doesn't know.
    fn gone(&self, number: u64) -> Gone;
    /// Sends a command to the card of activation `card`, and waits for its answer; nothing is
    /// sent once `stop` is asked (`Failure::Cancelled`).
    fn transmit(
        &self,
        card: u64,
        command: &Command,
        wait: Duration,
        stop: &Stop,
    ) -> Result<Answer, Failure>;
    /// `stop` was asked: the command it was asked for, if in flight, is cancelled (§9.4), and
    /// its call ends as the phone's response says, within the time returned. Nothing for a
    /// link whose calls see the stop themselves.
    fn cancel(&self, _stop: &Stop) -> Duration {
        Duration::ZERO
    }
    /// Activates the card of activation `card` again (§10.2): Android has no reset, so the app
    /// turns reader mode off and on; whether the card lost its power, the phone doesn't tell.
    /// The number of the activation the reset brought.
    fn reset(&self, card: u64, wait: Duration) -> Result<u64, Failure>;
    /// Why the link ended, once it has.
    fn ended(&self) -> Option<String>;
}

/// A command's form as ISO/IEC 7816-4 lays out its cases (§9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    /// "1", "2S", "3S", "4S", "2E", "3E", "4E"; None for a command of none of them, sent as
    /// it is.
    pub case: Option<&'static str>,
    /// The data's length.
    pub nc: usize,
    /// The answer's length expected: 256 for a command of no case.
    pub ne: usize,
    /// In extended form.
    pub extended: bool,
}

/// The form of `apdu` (§9.2).
pub fn form(apdu: &[u8]) -> Form {
    let short = |b: u8| if b == 0 { 256 } else { usize::from(b) };
    let long = |hi: u8, lo: u8| match usize::from(hi) << 8 | usize::from(lo) {
        0 => 65_536,
        n => n,
    };
    let of = |case, nc, ne, extended| Form {
        case: Some(case),
        nc,
        ne,
        extended,
    };
    let n = apdu.len();
    match apdu {
        _ if n == 4 => of("1", 0, 0, false),
        [_, _, _, _, b5] => of("2S", 0, short(*b5), false),
        [_, _, _, _, b5, ..] if *b5 != 0 => {
            let nc = usize::from(*b5);
            if n == 5 + nc {
                of("3S", nc, 0, false)
            } else if n == 6 + nc {
                of("4S", nc, short(apdu[n - 1]), false)
            } else {
                none()
            }
        }
        [_, _, _, _, 0, hi, lo] => of("2E", 0, long(*hi, *lo), true),
        [_, _, _, _, 0, hi, lo, ..] => {
            let nc = usize::from(*hi) << 8 | usize::from(*lo);
            if nc == 0 {
                none()
            } else if n == 7 + nc {
                of("3E", nc, 0, true)
            } else if n == 9 + nc {
                of("4E", nc, long(apdu[n - 2], apdu[n - 1]), true)
            } else {
                none()
            }
        }
        _ => none(),
    }
}

fn none() -> Form {
    Form {
        case: None,
        nc: 0,
        ne: 256,
        extended: false,
    }
}

/// The phone's NFC timeout for `apdu` (§9.3): the card's `timeout` plus the transfer's time at
/// 4 KB/s, ⌈(n + Ne + 2) / 4⌉ ms.
pub fn nfc_timeout(apdu: &[u8], timeout: Duration) -> Duration {
    let bytes = apdu.len() + form(apdu).ne + 2;
    timeout + Duration::from_millis(bytes.div_ceil(4) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::phone::tls::tests::link_vectors;

    fn bytes(text: &str) -> Vec<u8> {
        text.split(' ')
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    #[test]
    fn the_apdu_vectors() {
        let all = link_vectors("apdu");
        assert!(all.len() >= 12);
        for v in all {
            let f = form(&bytes(v["apdu"].as_str().unwrap()));
            match v["case"].as_str().unwrap() {
                "none" => assert_eq!(f.case, None, "{v}"),
                case => {
                    assert_eq!(f.case, Some(case), "{v}");
                    assert_eq!(f.nc as u64, v["nc"].as_u64().unwrap(), "{v}");
                    assert_eq!(f.ne as u64, v["ne"].as_u64().unwrap(), "{v}");
                }
            }
            assert_eq!(f.extended, v["extended"].as_bool().unwrap(), "{v}");
        }
    }

    #[test]
    fn the_nfc_timeout_vectors() {
        let all = link_vectors("nfc_timeout");
        assert!(all.len() >= 7);
        for v in all {
            let t = nfc_timeout(
                &bytes(v["apdu"].as_str().unwrap()),
                Duration::from_millis(v["timeout"].as_u64().unwrap()),
            );
            assert_eq!(
                t.as_millis() as u64,
                v["nfc_timeout"].as_u64().unwrap(),
                "{v}"
            );
        }
    }
}
