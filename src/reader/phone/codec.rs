// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The phone link's messages (`docs/phone-link.md`, §5 and §6): one JSON object per line, read
//! strictly (`json`), each field checked against its type and range, and written back in the
//! link's form. A line that isn't a message from the end that sent it is a protocol error,
//! whose words go in the `error` `protocol` that ends the connection, and to the log. When each
//! message may come, and what it does, is the connection's to judge (§5.3), not this module's.
//!
//! A field this end doesn't know is ignored, whatever its value, and so is one that doesn't
//! apply to the message's case (a `card` `out` with an `atr`), so that a later edition of
//! version 2 can add optional fields (§5.1). Version 2 alone is spoken: version 1, which served
//! ISO-DEP cards only, was never released (§7). A card is an ISO-DEP card or a storage card, the
//! second told by its `max_frame` (§6.1); its technology stays its own (`Tech`).

use std::fmt;
use std::io;
use std::ops::RangeInclusive;

use super::json::{self, Value, INT_MAX};
use super::link::{Limits, Origin};

/// The longest line, its line feed included (§5.1).
pub const LINE_MAX: usize = 262_144;

/// The versions of the link this ApduStudio speaks (§7).
pub const VERSIONS: &[u64] = &[2];

/// The longest command: 65,535 bytes of data in extended form, with the header and both
/// lengths (§6.1, §6.2).
pub const COMMAND_MAX: usize = 65_544;

/// A storage card's longest frame, `max_frame` (§6.1).
pub const FRAME_MAX: usize = 65_514;

/// The longest answer: 65,536 bytes and the status word (§6.1).
pub const ANSWER_MAX: usize = 65_538;

/// The longest `text` of `meaning` and `error`, in code points (§5.2).
pub const TEXT_MAX: usize = 500;

/// The longest `timeout` a command may give the card, in ms (§6.2).
pub const TIMEOUT_MAX: u32 = 600_000;

/// The longest name of a command for the phone's screen, in code points (§9.5).
pub const NAME_MAX: usize = 64;

/// The longest `app`, the program's version, in code points (§5.2).
pub const APP_MAX: usize = 32;

/// The longest `pc`, the PC's name, in code points (§5.2).
pub const PC_MAX: usize = 64;

/// The longest `device`, the phone's model, in code points (§5.2).
pub const DEVICE_MAX: usize = 40;

/// The longest open word, in characters (§5.2).
const OPEN_WORD_MAX: usize = 32;

/// Whether a text has an open word's form (§5.2): 1 to 32 characters among lower-case ASCII
/// letters, digits and `_`.
fn open_word(w: &str) -> bool {
    (1..=OPEN_WORD_MAX).contains(&w.len())
        && w.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A line that is no message from the end that sent it (§5.1): what was wrong, in English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolError(pub String);

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProtocolError {}

// The framing (§5.1).

/// What `Lines::read` found on the connection.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// A line, without its line feed.
    Line(Vec<u8>),
    /// The connection ended; bytes after the last line feed, if any, are no message.
    Closed,
    /// A line of more than `LINE_MAX` bytes: a protocol error, found once the limit is passed,
    /// with no more of the line kept.
    TooLong,
}

/// The lines of a connection, as they come. A read that fails, a time limit passed, keeps what
/// was read: the next call goes on from there.
#[derive(Debug, Default)]
pub struct Lines {
    kept: Vec<u8>,
    /// How much of `kept` holds no line feed.
    scanned: usize,
}

impl Lines {
    /// The next line from `from`, reading as much as it needs and no more than `LINE_MAX`
    /// bytes of a line.
    pub fn read(&mut self, from: &mut impl io::Read) -> io::Result<Next> {
        loop {
            if let Some(i) = self.kept[self.scanned..].iter().position(|&b| b == b'\n') {
                let end = self.scanned + i;
                let line = self.kept[..end].to_vec();
                self.kept.drain(..=end);
                self.scanned = 0;
                return Ok(Next::Line(line));
            }
            self.scanned = self.kept.len();
            // As many bytes with no line feed as a line may hold, its line feed included: the
            // line is longer than that, whatever comes next.
            if self.kept.len() >= LINE_MAX {
                return Ok(Next::TooLong);
            }
            let mut chunk = [0; 16_384];
            let room = chunk.len().min(LINE_MAX - self.kept.len());
            match from.read(&mut chunk[..room]) {
                Ok(0) => return Ok(Next::Closed),
                Ok(n) => self.kept.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

// The messages (§6).

/// A message from the phone (§6.1, §6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phone {
    /// The first message of a pairing connection: `hello`'s fields and the QR code's token.
    Pair {
        hello: Hello,
        token: [u8; 16],
    },
    /// The first message of a link.
    Hello(Hello),
    /// The reader's state.
    Reader(ReaderState),
    /// A card came, left, or was activated again.
    Card(Card),
    /// The end of a request.
    Response(Response),
    Pong,
    Bye(Bye),
    Error(LinkError),
}

/// A message from the PC (§6.2, §6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pc {
    /// The answer to the phone's `hello`: the link starts.
    Hello(Welcome),
    /// The answer to `pair` once the person accepted: the link starts.
    Paired(Welcome),
    Command(Command),
    /// Stop the command of this `id` (§9.4).
    Cancel {
        id: u64,
    },
    /// Activate the card again (§10.2): a request, numbered as a command is.
    Reset {
        id: u64,
        card: u64,
    },
    /// ApduStudio's words for the status word of the command `id`'s `ok` response.
    Meaning {
        id: u64,
        text: String,
    },
    Ping,
    Bye(Bye),
    Error(LinkError),
}

/// The phone's `pair` and `hello`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The versions of the link it speaks, 1 to 16 of them.
    pub versions: Vec<u64>,
    /// The app's version.
    pub app: String,
    /// The phone's model as Android gives it, as sent: clean it before it reaches a person.
    pub device: String,
    /// The phone's limits, once it knows them (its first ISO-DEP card).
    pub limits: Option<Limits>,
}

/// The PC's `hello` and `paired`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    /// The version chosen (§7).
    pub version: u64,
    /// ApduStudio's version.
    pub app: String,
    /// The PC's name, its host name.
    pub pc: String,
    /// The port it listens on.
    pub port: u16,
    /// Its local IPv4 addresses now, the likeliest first: 1 to 4.
    pub addresses: Vec<String>,
}

/// The reader's state (§6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderState {
    /// Reader mode is on: cards may come.
    Ready,
    /// The app left the screen: reader mode is off.
    Away,
    /// NFC is off in the phone's settings.
    NfcOff,
    /// The phone's NFC service doesn't answer.
    NfcStuck,
}

/// A `card` message (§6.1, §8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// A card activated: an ISO-DEP card, of type A or B, or a storage card, of any type.
    In {
        card: u64,
        cause: Cause,
        tag: Tag,
        /// The ATR as the phone built it (§8.3).
        atr: Vec<u8>,
        /// An ISO-DEP card of type A's historical bytes, all of them; None for another card.
        historical: Option<Vec<u8>>,
        limits: Limits,
        /// What an ISO-DEP card of type B adds to its answer to ATTRIB, when Android gives some
        /// (`hi_layer_response`, optional); None for another card.
        hi_layer_response: Option<Vec<u8>>,
        /// A storage card's longest frame (`max_frame`), whose presence says that the card is
        /// one; None for an ISO-DEP card.
        max_frame: Option<usize>,
    },
    /// The card of that number left, or its activation ended.
    Out { card: u64 },
}

/// Why a card is `in`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// It came into the field, came back after a loss, or is on the phone as a link starts.
    Arrived,
    /// The phone activated it again without it leaving.
    Reset,
}

/// What Android tells of a card: its identifier, and its technology's own fields. For showing,
/// logs and scripts only (`reader::Contactless`): the ATR is what ApduStudio decodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    /// `Tag.getId()`: a type A card's UID, a type B card's PUPI, an NFC-F card's IDm, an NFC-V
    /// card's UID.
    pub uid: Vec<u8>,
    pub tech: Tech,
    /// The classes for the card's memory that Android offers for it on this phone
    /// (`storage_classes`, optional), those this ApduStudio knows, in the order the phone gave
    /// them. Empty when it offers none. They say what the phone can reach, not what the card is.
    pub storage_classes: Vec<StorageClass>,
}

/// A class for a card's memory that Android offers for a tag (§6.1): an open word, so a class
/// this ApduStudio doesn't know is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageClass {
    /// `MifareClassic`.
    MifareClassic,
    /// `MifareUltralight`.
    MifareUltralight,
}

impl StorageClass {
    /// Its name, as Android names the class: `MifareClassic`, `MifareUltralight`.
    pub fn name(self) -> &'static str {
        match self {
            StorageClass::MifareClassic => "MifareClassic",
            StorageClass::MifareUltralight => "MifareUltralight",
        }
    }

    /// The class of Android that `name` names; None for one this ApduStudio doesn't know.
    pub fn named(name: &str) -> Option<StorageClass> {
        [StorageClass::MifareClassic, StorageClass::MifareUltralight]
            .into_iter()
            .find(|c| c.name() == name)
    }
}

/// A card's technology, with the fields Android's public API gives of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tech {
    /// ISO/IEC 14443 type A (NFC-A): the ATQA in the order Android gives it, and the SAK.
    A { atqa: [u8; 2], sak: u8 },
    /// ISO/IEC 14443 type B (NFC-B): the ATQB's application data and protocol information.
    B {
        application_data: [u8; 4],
        protocol_info: Vec<u8>,
    },
    /// NFC-F, the FeliCa family (JIS X 6319-4): the PMm and the system code. A storage card.
    F { pmm: [u8; 8], system_code: [u8; 2] },
    /// NFC-V (ISO/IEC 15693): the DSFID and the response flags. A storage card.
    V { dsfid: u8, response_flags: u8 },
}

impl Tech {
    /// The technology's name: NFC-A, NFC-B, NFC-F or NFC-V.
    pub fn name(&self) -> &'static str {
        match self {
            Tech::A { .. } => "NFC-A",
            Tech::B { .. } => "NFC-B",
            Tech::F { .. } => "NFC-F",
            Tech::V { .. } => "NFC-V",
        }
    }

    fn letter(&self) -> &'static str {
        match self {
            Tech::A { .. } => "A",
            Tech::B { .. } => "B",
            Tech::F { .. } => "F",
            Tech::V { .. } => "V",
        }
    }
}

/// The end of a request (§6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub id: u64,
    pub outcome: Outcome,
    /// The answer, its status word included: with an `ok` to a command. A reset's `ok` has
    /// none, which the connection, knowing the request, judges.
    pub answer: Option<Vec<u8>>,
    /// The phone's own measure, in microseconds, without the network.
    pub us: u64,
    /// With a `timeout`: the NFC timeout the phone used, in ms, when it was less than the one
    /// both ends compute (§9.3): a reading command after a failed one.
    pub nfc_timeout: Option<u64>,
}

/// How a request ended (§9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Lost,
    Timeout,
    Failed,
    Stale,
    NoCard,
    TooLong,
    Cancelled,
    Interrupted,
    NfcStuck,
}

/// Why a link ends normally (§6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bye {
    /// The person pressed Stop on the phone. From the phone only.
    Stopped,
    /// The listener was turned off, ApduStudio ends, or the app ends.
    Closing,
    /// The person forgot the other end.
    Forgotten,
    /// A new link from the same phone takes this one's place. From the PC only.
    Replaced,
    /// Nothing came for 12 s.
    Silent,
}

/// An `error`: the connection ends on it (§6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError {
    pub code: Code,
    /// What happened, in English: for the receiver's log only, cleaned.
    pub text: String,
    /// With `version` only: the versions the PC speaks.
    pub versions: Option<Vec<u64>>,
}

impl LinkError {
    /// An error of `code`, its words cut to `TEXT_MAX` code points.
    pub fn new(code: Code, text: &str) -> LinkError {
        LinkError {
            code,
            text: text.chars().take(TEXT_MAX).collect(),
            versions: (code == Code::Version).then(|| VERSIONS.to_vec()),
        }
    }
}

/// The `code` of an `error` (§6.3). The phone sends `protocol` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Version,
    NotPaired,
    NoPairing,
    WrongCode,
    PairingStopped,
    Refused,
    NoAnswer,
    NoResponse,
    Protocol,
}

/// A `command` (§6.2, §9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: u64,
    /// The activation the command is for.
    pub card: u64,
    pub apdu: Vec<u8>,
    /// How long the card may take, in ms: 1 to 600,000.
    pub timeout: u64,
    /// The command only reads, by ApduStudio's guard: after a failed command the phone may
    /// give it less time (§9.1, §9.3). Written only when true.
    pub reading: bool,
    pub show: Show,
}

/// What ApduStudio's window shows of a command, for the phone's screen only (§9.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Show {
    /// ApduStudio's name for it; empty when it has none. 64 code points at most.
    pub name: String,
    /// Whether ApduStudio's guard counts it as a reading command.
    pub reads: bool,
    pub from: Origin,
    /// An agent's command that isn't a reading command, approved by the person in the window.
    pub approved: bool,
    /// ApduStudio's number for the exchange: the window's id for the call's first command, from
    /// 0, gaps allowed; a program without a window counts from 1.
    pub exchange: u64,
}

/// Which side the person must update when the ends speak no version in common (§7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    ApduStudio,
    App,
}

/// The version of the link to speak: the highest both ends list. With none in common, the
/// side to update is the one whose highest version is the lower (§7).
pub fn choose_version(phone: &[u64], pc: &[u64]) -> Result<u64, Update> {
    match phone.iter().filter(|v| pc.contains(v)).max() {
        Some(&v) => Ok(v),
        None if phone.iter().max() > pc.iter().max() => Err(Update::ApduStudio),
        None => Err(Update::App),
    }
}

// The words of each field's list, and who may send each.

const READER_STATES: &[(&str, ReaderState)] = &[
    ("ready", ReaderState::Ready),
    ("away", ReaderState::Away),
    ("nfc_off", ReaderState::NfcOff),
    ("nfc_stuck", ReaderState::NfcStuck),
];

#[derive(Clone, Copy, PartialEq)]
enum State {
    In,
    Out,
}

const CARD_STATES: &[(&str, State)] = &[("in", State::In), ("out", State::Out)];

const CAUSES: &[(&str, Cause)] = &[("arrived", Cause::Arrived), ("reset", Cause::Reset)];

const STORAGE_CLASSES: &[(&str, StorageClass)] = &[
    ("mifare_classic", StorageClass::MifareClassic),
    ("mifare_ultralight", StorageClass::MifareUltralight),
];

#[derive(Clone, Copy, PartialEq)]
enum Letter {
    A,
    B,
    F,
    V,
}

const TECHS: &[(&str, Letter)] = &[
    ("A", Letter::A),
    ("B", Letter::B),
    ("F", Letter::F),
    ("V", Letter::V),
];

const OUTCOMES: &[(&str, Outcome)] = &[
    ("ok", Outcome::Ok),
    ("lost", Outcome::Lost),
    ("timeout", Outcome::Timeout),
    ("failed", Outcome::Failed),
    ("stale", Outcome::Stale),
    ("no_card", Outcome::NoCard),
    ("too_long", Outcome::TooLong),
    ("cancelled", Outcome::Cancelled),
    ("interrupted", Outcome::Interrupted),
    ("nfc_stuck", Outcome::NfcStuck),
];

const ORIGINS: &[(&str, Origin)] = &[
    ("person", Origin::Person),
    ("script", Origin::Script),
    ("agent", Origin::Agent),
];

/// The reasons of `bye` the phone sends.
const PHONE_BYES: &[(&str, Bye)] = &[
    ("stopped", Bye::Stopped),
    ("closing", Bye::Closing),
    ("forgotten", Bye::Forgotten),
    ("silent", Bye::Silent),
];

/// The reasons of `bye` the PC sends.
const PC_BYES: &[(&str, Bye)] = &[
    ("closing", Bye::Closing),
    ("forgotten", Bye::Forgotten),
    ("replaced", Bye::Replaced),
    ("silent", Bye::Silent),
];

/// The codes of `error` the phone sends.
const PHONE_CODES: &[(&str, Code)] = &[("protocol", Code::Protocol)];

/// The codes of `error` the PC sends.
const PC_CODES: &[(&str, Code)] = &[
    ("version", Code::Version),
    ("not_paired", Code::NotPaired),
    ("no_pairing", Code::NoPairing),
    ("wrong_code", Code::WrongCode),
    ("pairing_stopped", Code::PairingStopped),
    ("refused", Code::Refused),
    ("no_answer", Code::NoAnswer),
    ("no_response", Code::NoResponse),
    ("protocol", Code::Protocol),
];

/// The types of message only the PC sends, and only the phone.
const PC_ONLY: &[&str] = &["paired", "command", "cancel", "reset", "meaning", "ping"];
const PHONE_ONLY: &[&str] = &["pair", "reader", "card", "response", "pong"];

/// "1 byte", "2 bytes": a count for the words of an error.
fn counted(n: usize, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// The word of `value` in `list`.
fn word<T: Copy + PartialEq>(list: &[(&'static str, T)], value: T) -> &'static str {
    list.iter()
        .find(|(_, v)| *v == value)
        .map_or("", |(w, _)| w)
}

// Reading.

/// What the PC reads of a `pair` or `hello` before the rest (§7): the versions the phone lists,
/// and the name it gives, when that is a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub versions: Vec<u64>,
    /// `device`, as sent: clean it before it reaches a person. None when it isn't a text of 1
    /// to 40 code points.
    pub device: Option<String>,
}

/// Reads `type` and `versions` of a `pair` or `hello`, and nothing else that must be right
/// (§7): a phone of a later version may write the rest otherwise, and must still hear that no
/// version is in common, and which side to update. None for a line that isn't a JSON object
/// whose `type` is `pair` or `hello` with `versions` as version 2 writes them: `decode_phone`
/// then says what is wrong.
pub fn opening(line: &[u8]) -> Option<Opening> {
    let members = object(line).ok()?;
    let f = Fields::of(&members).ok()?;
    if !matches!(f.name, "pair" | "hello") {
        return None;
    }
    Some(Opening {
        versions: f.ints("versions", 1..=16, 1..=INT_MAX).ok()?,
        device: f.text("device", 1..=DEVICE_MAX).ok().map(str::to_string),
    })
}

/// Reads a line, without its line feed, as a message from the phone.
pub fn decode_phone(line: &[u8]) -> Result<Phone, ProtocolError> {
    let members = object(line)?;
    let f = Fields::of(&members)?;
    Ok(match f.name {
        "pair" => Phone::Pair {
            hello: hello(&f)?,
            token: f.array("token")?,
        },
        "hello" => Phone::Hello(hello(&f)?),
        "reader" => Phone::Reader(f.word("state", READER_STATES)?),
        "card" => Phone::Card(card(&f)?),
        "response" => Phone::Response(response(&f)?),
        "pong" => Phone::Pong,
        "bye" => Phone::Bye(f.word("reason", PHONE_BYES)?),
        "error" => Phone::Error(link_error(&f, PHONE_CODES)?),
        ty if PC_ONLY.contains(&ty) => return Err(wrong_end(ty, "the PC", "the phone")),
        ty => return Err(unknown(ty)),
    })
}

/// Reads a line, without its line feed, as a message from the PC.
pub fn decode_pc(line: &[u8]) -> Result<Pc, ProtocolError> {
    let members = object(line)?;
    let f = Fields::of(&members)?;
    Ok(match f.name {
        "hello" => Pc::Hello(welcome(&f)?),
        "paired" => Pc::Paired(welcome(&f)?),
        "command" => Pc::Command(command(&f)?),
        "cancel" => Pc::Cancel {
            id: f.int("id", 0..=INT_MAX)?,
        },
        "reset" => Pc::Reset {
            id: f.int("id", 1..=INT_MAX)?,
            card: f.int("card", 0..=INT_MAX)?,
        },
        "meaning" => Pc::Meaning {
            id: f.int("id", 0..=INT_MAX)?,
            text: f.text("text", 0..=TEXT_MAX)?.into(),
        },
        "ping" => Pc::Ping,
        "bye" => Pc::Bye(f.word("reason", PC_BYES)?),
        "error" => Pc::Error(link_error(&f, PC_CODES)?),
        ty if PHONE_ONLY.contains(&ty) => return Err(wrong_end(ty, "the phone", "the PC")),
        ty => return Err(unknown(ty)),
    })
}

fn wrong_end(ty: &str, by: &str, not: &str) -> ProtocolError {
    ProtocolError(format!("{ty}: a message {by} sends, not {not}."))
}

fn unknown(ty: &str) -> ProtocolError {
    ProtocolError(format!("type: {} isn't a message.", json::shown(ty)))
}

/// The line as a JSON object (§5.1).
fn object(line: &[u8]) -> Result<Vec<(String, Value)>, ProtocolError> {
    let fail = |what: &str| Err(ProtocolError(format!("{what}.")));
    if line.contains(&b'\r') {
        return fail("a carriage return in the line");
    }
    if line.contains(&b'\n') {
        return fail("a line feed inside the line");
    }
    let Ok(text) = std::str::from_utf8(line) else {
        return fail("bytes that aren't UTF-8");
    };
    match json::parse(text) {
        Ok(Value::Object(members)) => Ok(members),
        Ok(v) => fail(&format!("a line that holds {}, not an object", v.kind())),
        Err(e) => fail(&format!("a line that isn't JSON: {e}")),
    }
}

/// A message's fields, or an object's inside it, read by name.
struct Fields<'a> {
    /// The message's type: the words of an error start with it.
    name: &'a str,
    /// Where the fields are, for the words of an error: "" for the message, "show." inside.
    path: &'static str,
    members: &'a [(String, Value)],
}

impl<'a> Fields<'a> {
    fn of(members: &'a [(String, Value)]) -> Result<Fields<'a>, ProtocolError> {
        match members.iter().find(|(k, _)| k == "type") {
            None => Err(ProtocolError("a message without a type.".into())),
            Some((_, Value::Str(name))) => Ok(Fields {
                name,
                path: "",
                members,
            }),
            Some((_, v)) => Err(ProtocolError(format!(
                "type: {} where a word belongs.",
                v.kind()
            ))),
        }
    }

    fn err(&self, key: &str, what: impl fmt::Display) -> ProtocolError {
        ProtocolError(format!("{} {}{key}: {what}.", self.name, self.path))
    }

    fn has(&self, key: &str) -> bool {
        self.members.iter().any(|(k, _)| k == key)
    }

    fn need(&self, key: &str) -> Result<&'a Value, ProtocolError> {
        self.members
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| self.err(key, "missing"))
    }

    fn wrong(&self, key: &str, v: &Value, belongs: &str) -> ProtocolError {
        self.err(key, format!("{} where {belongs} belongs", v.kind()))
    }

    fn int(&self, key: &str, range: RangeInclusive<u64>) -> Result<u64, ProtocolError> {
        match self.need(key)? {
            Value::Int(n) if range.contains(n) => Ok(*n),
            Value::Int(n) => Err(self.err(
                key,
                format!(
                    "{n} is out of its range, {} to {}",
                    range.start(),
                    range.end()
                ),
            )),
            v => Err(self.wrong(key, v, "an integer")),
        }
    }

    fn boolean(&self, key: &str) -> Result<bool, ProtocolError> {
        match self.need(key)? {
            Value::Bool(b) => Ok(*b),
            v => Err(self.wrong(key, v, "a boolean")),
        }
    }

    /// A text of `range` code points, once JSON's escapes are read (§5.2).
    fn text(&self, key: &str, range: RangeInclusive<usize>) -> Result<&'a str, ProtocolError> {
        match self.need(key)? {
            Value::Str(s) => {
                let n = s.chars().count();
                if range.contains(&n) {
                    Ok(s)
                } else {
                    Err(self.err(
                        key,
                        format!(
                            "{}, where {} to {} belong",
                            counted(n, "character"),
                            range.start(),
                            range.end()
                        ),
                    ))
                }
            }
            v => Err(self.wrong(key, v, "a text")),
        }
    }

    fn word<T: Copy>(&self, key: &str, list: &[(&str, T)]) -> Result<T, ProtocolError> {
        let words = || list.iter().map(|(w, _)| *w).collect::<Vec<_>>().join(", ");
        match self.need(key)? {
            Value::Str(s) => list
                .iter()
                .find(|(w, _)| w == s)
                .map(|(_, v)| *v)
                .ok_or_else(|| self.err(key, format!("not one of {}", words()))),
            v => Err(self.wrong(key, v, "a word")),
        }
    }

    /// Bytes in the link's form, `range` of them (§5.2).
    fn bytes(&self, key: &str, range: RangeInclusive<usize>) -> Result<Vec<u8>, ProtocolError> {
        match self.need(key)? {
            Value::Str(s) => {
                let bytes = from_hex(s).ok_or_else(|| {
                    self.err(
                        key,
                        "the bytes aren't upper-case hex pairs separated by single spaces",
                    )
                })?;
                if range.contains(&bytes.len()) {
                    Ok(bytes)
                } else if range.start() == range.end() {
                    Err(self.err(
                        key,
                        format!(
                            "{}, where {} belong",
                            counted(bytes.len(), "byte"),
                            range.start()
                        ),
                    ))
                } else {
                    Err(self.err(
                        key,
                        format!(
                            "{}, where {} to {} belong",
                            counted(bytes.len(), "byte"),
                            range.start(),
                            range.end()
                        ),
                    ))
                }
            }
            v => Err(self.wrong(key, v, "bytes")),
        }
    }

    fn array<const N: usize>(&self, key: &str) -> Result<[u8; N], ProtocolError> {
        let bytes = self.bytes(key, N..=N)?;
        bytes.try_into().map_err(|_| self.err(key, "a length"))
    }

    fn items(&self, key: &str, count: RangeInclusive<usize>) -> Result<&'a [Value], ProtocolError> {
        match self.need(key)? {
            Value::Array(items) if count.contains(&items.len()) => Ok(items),
            Value::Array(items) => Err(self.err(
                key,
                format!(
                    "{}, where {} to {} belong",
                    counted(items.len(), "item"),
                    count.start(),
                    count.end()
                ),
            )),
            v => Err(self.wrong(key, v, "an array")),
        }
    }

    fn ints(
        &self,
        key: &str,
        count: RangeInclusive<usize>,
        each: RangeInclusive<u64>,
    ) -> Result<Vec<u64>, ProtocolError> {
        self.items(key, count)?
            .iter()
            .map(|v| match v {
                Value::Int(n) if each.contains(n) => Ok(*n),
                Value::Int(n) => Err(self.err(
                    key,
                    format!(
                        "{n} is out of its range, {} to {}",
                        each.start(),
                        each.end()
                    ),
                )),
                v => Err(self.wrong(key, v, "an integer")),
            })
            .collect()
    }

    /// An array of open words (§5.2), none twice: those of `list`, in the array's order; a word
    /// of the right form that isn't in it is left out.
    fn open_words<T: Copy>(
        &self,
        key: &str,
        count: RangeInclusive<usize>,
        list: &[(&str, T)],
    ) -> Result<Vec<T>, ProtocolError> {
        let mut seen: Vec<&str> = Vec::new();
        let mut known = Vec::new();
        for v in self.items(key, count)? {
            let Value::Str(w) = v else {
                return Err(self.wrong(key, v, "a word"));
            };
            if !open_word(w) {
                return Err(self.err(
                    key,
                    format!(
                        "{} isn't a word of 1 to {OPEN_WORD_MAX} lower-case letters, digits and _",
                        json::shown(w)
                    ),
                ));
            }
            if seen.contains(&w.as_str()) {
                return Err(self.err(key, format!("{} given twice", json::shown(w))));
            }
            seen.push(w);
            if let Some((_, t)) = list.iter().find(|(known, _)| known == w) {
                known.push(*t);
            }
        }
        Ok(known)
    }

    fn texts(&self, key: &str, count: RangeInclusive<usize>) -> Result<Vec<String>, ProtocolError> {
        self.items(key, count)?
            .iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s.clone()),
                v => Err(self.wrong(key, v, "a text")),
            })
            .collect()
    }

    fn object(&self, key: &str, path: &'static str) -> Result<Fields<'a>, ProtocolError> {
        match self.need(key)? {
            Value::Object(members) => Ok(Fields {
                name: self.name,
                path,
                members,
            }),
            v => Err(self.wrong(key, v, "an object")),
        }
    }
}

/// `max_command` and `extended` (§6.1, §9.2).
fn limits(f: &Fields) -> Result<Limits, ProtocolError> {
    Ok(Limits {
        max_command: f.int("max_command", 4..=COMMAND_MAX as u64)? as usize,
        extended: f.boolean("extended")?,
    })
}

fn hello(f: &Fields) -> Result<Hello, ProtocolError> {
    let limits = match (f.has("max_command"), f.has("extended")) {
        (false, false) => None,
        (true, true) => Some(limits(f)?),
        _ => {
            return Err(ProtocolError(format!(
                "{}: max_command and extended come both, or neither.",
                f.name
            )))
        }
    };
    Ok(Hello {
        versions: f.ints("versions", 1..=16, 1..=INT_MAX)?,
        app: f.text("app", 1..=APP_MAX)?.into(),
        device: f.text("device", 1..=DEVICE_MAX)?.into(),
        limits,
    })
}

fn card(f: &Fields) -> Result<Card, ProtocolError> {
    let card = f.int("card", 1..=INT_MAX)?;
    Ok(match f.word("state", CARD_STATES)? {
        State::Out => Card::Out { card },
        State::In => {
            let letter = f.word("tech", TECHS)?;
            // Its presence says a storage card; an NFC-F or NFC-V card is always one (§6.1).
            let max_frame = if f.has("max_frame") || matches!(letter, Letter::F | Letter::V) {
                Some(f.int("max_frame", 1..=FRAME_MAX as u64)? as usize)
            } else {
                None
            };
            let iso_dep = max_frame.is_none();
            Card::In {
                card,
                cause: f.word("cause", CAUSES)?,
                tag: tag(f, letter)?,
                atr: f.bytes("atr", 5..=20)?,
                historical: match letter {
                    Letter::A if iso_dep => Some(f.bytes("historical", 0..=usize::MAX)?),
                    _ => None,
                },
                limits: limits(f)?,
                // Optional; for an ISO-DEP card of type B only, ignored on another (§5.1).
                hi_layer_response: match letter {
                    Letter::B if iso_dep && f.has("hi_layer_response") => {
                        Some(f.bytes("hi_layer_response", 1..=usize::MAX)?)
                    }
                    _ => None,
                },
                max_frame,
            }
        }
    })
}

fn tag(f: &Fields, letter: Letter) -> Result<Tag, ProtocolError> {
    let (uid, tech) = match letter {
        Letter::A => (
            f.bytes("uid", 0..=10)?,
            Tech::A {
                atqa: f.array("atqa")?,
                sak: f.array::<1>("sak")?[0],
            },
        ),
        Letter::B => (
            f.bytes("uid", 0..=10)?,
            Tech::B {
                application_data: f.array("application_data")?,
                protocol_info: f.bytes("protocol_info", 3..=usize::MAX)?,
            },
        ),
        Letter::F => (
            f.bytes("uid", 8..=8)?,
            Tech::F {
                pmm: f.array("pmm")?,
                system_code: f.array("system_code")?,
            },
        ),
        Letter::V => (
            f.bytes("uid", 8..=8)?,
            Tech::V {
                dsfid: f.array::<1>("dsfid")?[0],
                response_flags: f.array::<1>("response_flags")?[0],
            },
        ),
    };
    Ok(Tag {
        uid,
        tech,
        storage_classes: if f.has("storage_classes") {
            f.open_words("storage_classes", 1..=8, STORAGE_CLASSES)?
        } else {
            Vec::new()
        },
    })
}

fn response(f: &Fields) -> Result<Response, ProtocolError> {
    let outcome = f.word("outcome", OUTCOMES)?;
    Ok(Response {
        id: f.int("id", 0..=INT_MAX)?,
        outcome,
        answer: match outcome {
            Outcome::Ok if f.has("answer") => Some(f.bytes("answer", 2..=ANSWER_MAX)?),
            _ => None,
        },
        us: f.int("us", 0..=INT_MAX)?,
        nfc_timeout: match outcome {
            Outcome::Timeout if f.has("nfc_timeout") => Some(f.int("nfc_timeout", 1..=INT_MAX)?),
            _ => None,
        },
    })
}

fn link_error(f: &Fields, codes: &[(&str, Code)]) -> Result<LinkError, ProtocolError> {
    let code = f.word("code", codes)?;
    Ok(LinkError {
        code,
        text: f.text("text", 0..=TEXT_MAX)?.into(),
        versions: match code {
            Code::Version => Some(f.ints("versions", 0..=usize::MAX, 0..=INT_MAX)?),
            _ => None,
        },
    })
}

fn welcome(f: &Fields) -> Result<Welcome, ProtocolError> {
    Ok(Welcome {
        version: f.int("version", 0..=INT_MAX)?,
        app: f.text("app", 1..=APP_MAX)?.into(),
        pc: f.text("pc", 1..=PC_MAX)?.into(),
        port: f.int("port", 1..=u64::from(u16::MAX))? as u16,
        addresses: f.texts("addresses", 1..=4)?,
    })
}

fn command(f: &Fields) -> Result<Command, ProtocolError> {
    let show = f.object("show", "show.")?;
    Ok(Command {
        id: f.int("id", 1..=INT_MAX)?,
        card: f.int("card", 0..=INT_MAX)?,
        apdu: f.bytes("apdu", 4..=COMMAND_MAX)?,
        timeout: f.int("timeout", 1..=u64::from(TIMEOUT_MAX))?,
        reading: f.has("reading") && f.boolean("reading")?,
        show: Show {
            name: show.text("name", 0..=NAME_MAX)?.into(),
            reads: show.boolean("reads")?,
            from: show.word("from", ORIGINS)?,
            approved: show.boolean("approved")?,
            exchange: show.int("exchange", 0..=INT_MAX)?,
        },
    })
}

/// Bytes in the link's form: upper-case hex pairs separated by one space, nothing before or
/// after; empty for no bytes (§5.2).
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let b = text.as_bytes();
    if b.is_empty() {
        return Some(Vec::new());
    }
    // Pairs and their spaces, the last pair without one: "90 00", never "90 00 ".
    if b.len() % 3 != 2 {
        return None;
    }
    b.chunks(3)
        .map(|pair| match pair {
            [hi, lo] | [hi, lo, b' '] => Some(digit(*hi)? << 4 | digit(*lo)?),
            _ => None,
        })
        .collect()
}

/// Bytes in the link's form.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{b:02X}"));
    }
    out
}

// Writing.

/// A JSON object as the link writes it: compact, its fields in the order given.
struct Out(String);

impl Out {
    fn message(ty: &str) -> Out {
        let mut out = Out(String::from("{"));
        out.text("type", ty);
        out
    }

    fn key(&mut self, key: &str) {
        if self.0.len() > 1 {
            self.0.push(',');
        }
        json::quote(&mut self.0, key);
        self.0.push(':');
    }

    fn text(&mut self, key: &str, value: &str) {
        self.key(key);
        json::quote(&mut self.0, value);
    }

    fn int(&mut self, key: &str, value: u64) {
        self.key(key);
        self.0.push_str(&value.to_string());
    }

    fn boolean(&mut self, key: &str, value: bool) {
        self.key(key);
        self.0.push_str(if value { "true" } else { "false" });
    }

    fn bytes(&mut self, key: &str, value: &[u8]) {
        self.key(key);
        self.0.push('"');
        self.0.push_str(&to_hex(value));
        self.0.push('"');
    }

    fn ints(&mut self, key: &str, values: &[u64]) {
        self.key(key);
        let values: Vec<String> = values.iter().map(u64::to_string).collect();
        self.0.push_str(&format!("[{}]", values.join(",")));
    }

    fn texts(&mut self, key: &str, values: &[String]) {
        self.key(key);
        self.0.push('[');
        for (i, v) in values.iter().enumerate() {
            if i > 0 {
                self.0.push(',');
            }
            json::quote(&mut self.0, v);
        }
        self.0.push(']');
    }

    fn object(&mut self, key: &str, value: Out) {
        self.key(key);
        self.0.push_str(&value.0);
        self.0.push('}');
    }

    fn limits(&mut self, limits: &Limits) {
        self.int("max_command", limits.max_command as u64);
        self.boolean("extended", limits.extended);
    }

    fn hello(&mut self, hello: &Hello) {
        self.ints("versions", &hello.versions);
        self.text("app", &hello.app);
        self.text("device", &hello.device);
        if let Some(limits) = &hello.limits {
            self.limits(limits);
        }
    }

    fn welcome(&mut self, welcome: &Welcome) {
        self.int("version", welcome.version);
        self.text("app", &welcome.app);
        self.text("pc", &welcome.pc);
        self.int("port", u64::from(welcome.port));
        self.texts("addresses", &welcome.addresses);
    }

    fn tag(&mut self, tag: &Tag) {
        self.text("tech", tag.tech.letter());
        self.bytes("uid", &tag.uid);
        match &tag.tech {
            Tech::A { atqa, sak } => {
                self.bytes("atqa", atqa);
                self.bytes("sak", &[*sak]);
            }
            Tech::B {
                application_data,
                protocol_info,
            } => {
                self.bytes("application_data", application_data);
                self.bytes("protocol_info", protocol_info);
            }
            Tech::F { pmm, system_code } => {
                self.bytes("pmm", pmm);
                self.bytes("system_code", system_code);
            }
            Tech::V {
                dsfid,
                response_flags,
            } => {
                self.bytes("dsfid", &[*dsfid]);
                self.bytes("response_flags", &[*response_flags]);
            }
        }
        // Left out rather than sent empty (§6.1).
        if !tag.storage_classes.is_empty() {
            let words: Vec<String> = tag
                .storage_classes
                .iter()
                .map(|c| word(STORAGE_CLASSES, *c).to_string())
                .collect();
            self.texts("storage_classes", &words);
        }
    }

    fn link_error(&mut self, e: &LinkError, codes: &[(&'static str, Code)]) {
        self.text("code", word(codes, e.code));
        self.text("text", &e.text);
        if let (Code::Version, Some(versions)) = (e.code, &e.versions) {
            self.ints("versions", versions);
        }
    }

    fn line(mut self) -> Vec<u8> {
        self.0.push_str("}\n");
        self.0.into_bytes()
    }
}

impl Outcome {
    /// The outcome's word: "ok", "lost"...
    pub fn word(self) -> &'static str {
        word(OUTCOMES, self)
    }
}

impl Phone {
    /// The message's `type`: "pair", "hello", "reader"...
    pub fn word(&self) -> &'static str {
        match self {
            Phone::Pair { .. } => "pair",
            Phone::Hello(_) => "hello",
            Phone::Reader(_) => "reader",
            Phone::Card(_) => "card",
            Phone::Response(_) => "response",
            Phone::Pong => "pong",
            Phone::Bye(_) => "bye",
            Phone::Error(_) => "error",
        }
    }

    /// The message as a line, its line feed included. Its values must be within their fields'
    /// ranges: `decode_phone` reads back what this writes.
    pub fn encode(&self) -> Vec<u8> {
        let mut o;
        match self {
            Phone::Pair { hello, token } => {
                o = Out::message("pair");
                o.hello(hello);
                o.bytes("token", token);
            }
            Phone::Hello(hello) => {
                o = Out::message("hello");
                o.hello(hello);
            }
            Phone::Reader(state) => {
                o = Out::message("reader");
                o.text("state", word(READER_STATES, *state));
            }
            Phone::Card(card) => {
                o = Out::message("card");
                match card {
                    Card::In {
                        card,
                        cause,
                        tag,
                        atr,
                        historical,
                        limits,
                        hi_layer_response,
                        max_frame,
                    } => {
                        o.text("state", "in");
                        o.int("card", *card);
                        o.text("cause", word(CAUSES, *cause));
                        o.tag(tag);
                        o.bytes("atr", atr);
                        if let Some(historical) = historical {
                            o.bytes("historical", historical);
                        }
                        o.limits(limits);
                        if let Some(hi) = hi_layer_response.as_deref().filter(|h| !h.is_empty()) {
                            o.bytes("hi_layer_response", hi);
                        }
                        if let Some(max_frame) = max_frame {
                            o.int("max_frame", *max_frame as u64);
                        }
                    }
                    Card::Out { card } => {
                        o.text("state", "out");
                        o.int("card", *card);
                    }
                }
            }
            Phone::Response(r) => {
                o = Out::message("response");
                o.int("id", r.id);
                o.text("outcome", word(OUTCOMES, r.outcome));
                if let (Outcome::Ok, Some(answer)) = (r.outcome, &r.answer) {
                    o.bytes("answer", answer);
                }
                o.int("us", r.us);
                if let (Outcome::Timeout, Some(ms)) = (r.outcome, r.nfc_timeout) {
                    o.int("nfc_timeout", ms);
                }
            }
            Phone::Pong => o = Out::message("pong"),
            Phone::Bye(reason) => {
                o = Out::message("bye");
                o.text("reason", word(PHONE_BYES, *reason));
            }
            Phone::Error(e) => {
                o = Out::message("error");
                o.link_error(e, PHONE_CODES);
            }
        }
        o.line()
    }
}

impl Pc {
    /// The message as a line, its line feed included. Its values must be within their fields'
    /// ranges: `decode_pc` reads back what this writes.
    pub fn encode(&self) -> Vec<u8> {
        let mut o;
        match self {
            Pc::Hello(w) => {
                o = Out::message("hello");
                o.welcome(w);
            }
            Pc::Paired(w) => {
                o = Out::message("paired");
                o.welcome(w);
            }
            Pc::Command(c) => {
                o = Out::message("command");
                o.int("id", c.id);
                o.int("card", c.card);
                o.bytes("apdu", &c.apdu);
                o.int("timeout", c.timeout);
                if c.reading {
                    o.boolean("reading", true);
                }
                let mut show = Out(String::from("{"));
                show.text("name", &c.show.name);
                show.boolean("reads", c.show.reads);
                show.text("from", word(ORIGINS, c.show.from));
                show.boolean("approved", c.show.approved);
                show.int("exchange", c.show.exchange);
                o.object("show", show);
            }
            Pc::Cancel { id } => {
                o = Out::message("cancel");
                o.int("id", *id);
            }
            Pc::Reset { id, card } => {
                o = Out::message("reset");
                o.int("id", *id);
                o.int("card", *card);
            }
            Pc::Meaning { id, text } => {
                o = Out::message("meaning");
                o.int("id", *id);
                o.text("text", text);
            }
            Pc::Ping => o = Out::message("ping"),
            Pc::Bye(reason) => {
                o = Out::message("bye");
                o.text("reason", word(PC_BYES, *reason));
            }
            Pc::Error(e) => {
                o = Out::message("error");
                o.link_error(e, PC_CODES);
            }
        }
        o.line()
    }
}

#[cfg(test)]
mod tests;
