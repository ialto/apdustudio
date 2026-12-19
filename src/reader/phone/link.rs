// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What a linked phone does for its reader, whatever carries it: the link's codec, over TLS
//! (`docs/phone-link.md`), or `--demo`'s simulated phone, in process. The reader
//! (`phone::PhoneCard`) asks; the phone answers and reports. Nothing here lets the phone start
//! a command.

use std::time::Duration;

/// The phone's limits, as it gave them when it linked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest command the phone sends, in bytes (Android's
    /// `IsoDep.getMaxTransceiveLength`).
    pub max_command: usize,
    /// Whether it sends extended APDUs (`IsoDep.isExtendedLengthApduSupported`).
    pub extended: bool,
}

/// The card on the phone, as the phone last reported it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// The ATR the app built for the card (PC/SC part 3's, for a contactless card); None while
    /// no card is on the phone.
    pub atr: Option<Vec<u8>>,
    /// How many times a card came since the link began: a connection to an earlier card
    /// answers that the card was removed, as PC/SC's does, until it reconnects.
    pub arrivals: u64,
}

/// Who sent a command, for the phone's screen: the person holding the card sees who acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Typed or chosen in the window, or sent by `apdustudio-cli send`.
    Person,
    /// A `.apdu` or JavaScript script's run.
    Script,
    /// An agent's call: a reading command, or one the person approved in the window.
    Agent,
}

/// ApduStudio's words for a command, for the phone's screen only: the app decodes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// The command's name ("SELECT", "VERIFY"); empty when ISO/IEC 7816-4 names none.
    pub name: String,
    /// Whether it only reads (`mcp::guard`'s judgement).
    pub reads: bool,
    /// Who sent it, when known.
    pub by: Option<Origin>,
}

/// A command for the card on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub apdu: Vec<u8>,
    /// How long the phone lets the card take (Android's `IsoDep.setTimeout`, which bounds the
    /// whole command).
    pub timeout: Duration,
    pub words: Words,
}

/// The card's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub bytes: Vec<u8>,
    /// The phone's own measure of the exchange with the card, without the network.
    pub took: Duration,
}

/// Why a phone gave no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The card left the field, or came back between two commands (a stale tag object).
    CardGone,
    /// No card is on the phone.
    NoCard,
    /// The card didn't answer within the command's timeout.
    Timeout,
    /// The exchange failed with the card still there.
    Failed,
    /// The phone takes no such command (a CCID escape command, say).
    Unsupported,
    /// The link ended: the person at the phone stopped it, the app left the screen, the
    /// network. The words say which.
    Ended(String),
    /// The phone didn't answer within ApduStudio's own deadline.
    NoAnswer,
}

/// A linked phone. Each call blocks until the phone answers, or `wait` has passed: a session
/// never waits for ever, whatever the network does.
pub trait PhoneLink: Send + Sync {
    /// The phone's limits.
    fn limits(&self) -> Limits;
    /// The card on the phone now.
    fn card(&self) -> Card;
    /// Sends a command to the card and waits for its answer.
    fn transmit(&self, command: &Command, wait: Duration) -> Result<Answer, Failure>;
    /// Activates the card again (Android has no reset: the app turns reader mode off and on,
    /// which the phones measured did; whether the card lost its power, the phone doesn't tell).
    fn reset(&self, wait: Duration) -> Result<(), Failure>;
    /// Why the link ended, once it has.
    fn ended(&self) -> Option<String>;
}
