// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Access to smart card readers behind two traits, so the window can work with the real PC/SC
//! service, with phones linked over the local network (`phone`), or with a fake reader (the
//! tests, and `--demo`'s simulated readers).
//!
//! Errors stay `pcsc::Error`: the texts and return codes shown to the person come from it
//! (see `card::error_text`), whichever implementation produced them. A connection may have
//! words of its own for its last error (`CardLink::explain`): a phone's say what to do with it.
//!
//! The openers wrap the service (`stall::opener`): a connection makes its calls on a thread of
//! its own, so a call that is stopped stops waiting for a reader that doesn't answer.

pub mod phone;
pub mod stall;

use std::ffi::CString;
use std::sync::Arc;
use std::time::Duration;

pub use pcsc::{Attribute, Error, Protocol, State, Status};

/// How the card is shared with other programs (Card Connect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Share {
    Shared,
    Exclusive,
    Direct,
}

/// Which protocol the card may use (Card Connect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proto {
    T0,
    T1,
    Any,
}

/// What happens to the card on disconnection (Card Disconnect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disp {
    PowerDown,
    Reset,
    Leave,
    Eject,
}

// One vocabulary for the three settings: the words the command line, JavaScript and agents
// write and read (`FromStr`, any case; `Display`), and the labels the window shows (`label`).

impl Share {
    /// The window's label: "Shared", "Exclusive", "Direct".
    pub fn label(self) -> &'static str {
        match self {
            Share::Shared => "Shared",
            Share::Exclusive => "Exclusive",
            Share::Direct => "Direct",
        }
    }
}

impl std::fmt::Display for Share {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Share::Shared => "shared",
            Share::Exclusive => "exclusive",
            Share::Direct => "direct",
        })
    }
}

impl std::str::FromStr for Share {
    type Err = String;

    /// "shared", "exclusive" or "direct", in any case.
    fn from_str(s: &str) -> Result<Share, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "shared" => Ok(Share::Shared),
            "exclusive" => Ok(Share::Exclusive),
            "direct" => Ok(Share::Direct),
            _ => Err(format!("share is shared, exclusive or direct: {s}")),
        }
    }
}

impl Proto {
    /// The window's label: "T0", "T1", "T0 | T1".
    pub fn label(self) -> &'static str {
        match self {
            Proto::T0 => "T0",
            Proto::T1 => "T1",
            Proto::Any => "T0 | T1",
        }
    }
}

impl std::fmt::Display for Proto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Proto::T0 => "t0",
            Proto::T1 => "t1",
            Proto::Any => "any",
        })
    }
}

impl std::str::FromStr for Proto {
    type Err = String;

    /// "any", "t0" or "t1", in any case ("T1", "t=1" too).
    fn from_str(s: &str) -> Result<Proto, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "any" => Ok(Proto::Any),
            "t0" | "t=0" => Ok(Proto::T0),
            "t1" | "t=1" => Ok(Proto::T1),
            _ => Err(format!("protocol is any, t0 or t1: {s}")),
        }
    }
}

impl Disp {
    /// The window's label: "Power down", "Reset", "Leave", "Eject".
    pub fn label(self) -> &'static str {
        match self {
            Disp::PowerDown => "Power down",
            Disp::Reset => "Reset",
            Disp::Leave => "Leave",
            Disp::Eject => "Eject",
        }
    }
}

impl std::fmt::Display for Disp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Disp::PowerDown => "unpower",
            Disp::Reset => "reset",
            Disp::Leave => "leave",
            Disp::Eject => "eject",
        })
    }
}

impl std::str::FromStr for Disp {
    type Err = String;

    /// "leave", "reset" or "unpower" ("power down", the window's word, too), in any case.
    /// Eject, which few readers can, is the window's only.
    fn from_str(s: &str) -> Result<Disp, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "leave" => Ok(Disp::Leave),
            "reset" => Ok(Disp::Reset),
            "unpower" | "power down" | "power-down" | "powerdown" => Ok(Disp::PowerDown),
            _ => Err(format!("disposition is leave, reset or unpower: {s}")),
        }
    }
}

/// One reader as seen by Get Status.
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderStatus {
    pub name: String,
    pub state: State,
    pub atr: Vec<u8>,
    /// How many times a card went in or out, as the reader's service counts them: a card in
    /// two looks, with another count, was taken out and put back between them. PC/SC keeps
    /// the count in the state's high 16 bits; a phone counts the cards that left it.
    pub events: u32,
}

/// The connected card as seen by Card State.
#[derive(Clone, Debug, PartialEq)]
pub struct CardStatus {
    pub status: Status,
    pub protocol: Option<Protocol>,
    pub atr: Vec<u8>,
}

/// The most readers one SCardGetStatusChange call takes on Windows (MAXIMUM_SMARTCARD_READERS);
/// more fail with SCARD_E_INVALID_VALUE.
pub const STATUS_BATCH: usize = 10;

/// The smart card service: lists readers and opens connections.
pub trait CardSystem: Send {
    /// Reader names in the order the service gives them.
    fn readers(&mut self) -> Result<Vec<String>, Error>;
    /// The current state of at most `STATUS_BATCH` named readers, without waiting for a change.
    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error>;
    /// The current state of each named reader, however many: asks `STATUS_BATCH` at a time.
    fn reader_states(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        let mut out = Vec::with_capacity(names.len());
        for batch in names.chunks(STATUS_BATCH) {
            out.extend(self.status_batch(batch)?);
        }
        Ok(out)
    }
    /// Connects to the card in `reader` (or to the reader itself with `Share::Direct`).
    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error>;
    /// The commands ApduStudio stopped waiting for that their readers haven't answered yet
    /// (`stall`).
    fn stalls(&self) -> Vec<stall::Stall> {
        Vec::new()
    }
    /// Those the readers answered at last since the last time asked, each once.
    fn answered_late(&mut self) -> Vec<stall::Late> {
        Vec::new()
    }
    /// Those of `stalls` the readers answered at last, each once: the window takes those it
    /// stopped waiting for, and leaves an agent's to the agent.
    fn answered_late_of(&mut self, _stalls: &[stall::Stall]) -> Vec<stall::Late> {
        Vec::new()
    }
    /// One look at the stalled commands: those the readers haven't answered yet, and those of
    /// `which` they answered at last, each once. Read at once, a command answered meanwhile is
    /// in one list or the other: never in both, nor in neither.
    fn look_at_stalls(
        &mut self,
        _which: &dyn Fn(&stall::Stall) -> bool,
    ) -> (Vec<stall::Stall>, Vec<stall::Late>) {
        (self.stalls(), Vec::new())
    }
    /// Words beyond the service's for a connection to `reader` that failed with `e`: a phone's
    /// reader says what to do (`card::connect_error_text`). None for a PC/SC reader.
    fn explain_connect(&self, _reader: &str, _e: Error) -> Option<String> {
        None
    }

    /// Card info as a reader beyond PC/SC knows it: a phone's reader gives what the phone told
    /// of the card it activated, decoded (ISO/IEC 14443-3). None for a PC/SC reader, whose card
    /// info is its ATR and the UID that GET DATA asks it for (PC/SC part 3).
    fn card_info(&self, _reader: &str) -> Option<Info> {
        None
    }

    /// What `reader` told of the card on it now (`Contactless`), with no connection to it:
    /// None for a PC/SC reader, or with no card.
    fn contactless(&self, _reader: &str) -> Option<Contactless> {
        None
    }

    /// In words, the state of a reader whose state tells no card in or out: a phone's
    /// "paired, not linked", or why its reader isn't ready. None for a PC/SC reader.
    fn state_note(&self, _reader: &str) -> Option<String> {
        None
    }

    /// The paired phones `readers` leaves out because ApduStudio isn't listening for them.
    fn unlisted_phones(&self) -> usize {
        0
    }
}

/// What a reader told of a contactless card as it found it, beyond the ATR it built: a phone's
/// reader tells it (phone link §6.1, `card`); PC/SC passes on the ATR alone, which part 3
/// builds from some of it. Nothing is sent to the card for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contactless {
    /// Android's values: the card's identifier, its technology's fields and the classes
    /// Android offers for its memory, with a type A card's historical bytes or a type B
    /// card's higher-layer response.
    pub facts: phone::link::Facts,
    /// A storage card: the phone sends it frames of its own family, and carries out PC/SC's
    /// class FF commands for it (phone link §6.1, `max_frame`); else a card that takes APDUs
    /// (ISO/IEC 14443-4).
    pub storage: bool,
}

/// Card info as a reader beyond PC/SC tells it (a phone's): a line that says what the card is,
/// what the reader told of it, decoded, and the ATR it built, which has a decoding of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// "Card info, Phone Pixel 6 (NFC): a type A card that takes APDUs, UID 08 A1 23 45.", or
    /// why there is nothing to tell: "Card info, ...: no card is on the phone."
    pub line: String,
    /// What the fields are: "As the phone gives it". Empty with no fields.
    pub title: String,
    /// The fields, each placed in `source`, one after another.
    pub fields: Vec<crate::decode::Field>,
    pub source: Vec<u8>,
    /// The ATR the reader built for the card.
    pub atr: Option<Vec<u8>>,
}

impl Info {
    /// Card info that is only a line: why there is nothing to tell.
    pub fn said(line: String) -> Info {
        Info {
            line,
            title: String::new(),
            fields: Vec::new(),
            source: Vec::new(),
            atr: None,
        }
    }

    /// As text, for the log: the line, the fields under their title, then the ATR decoded.
    pub fn text(&self) -> String {
        use crate::decode;
        let mut t = self.line.clone();
        if !self.fields.is_empty() {
            t.push_str(&format!(
                " {}:\n{}",
                self.title,
                decode::to_text(&self.fields, &self.source)
            ));
        }
        if let Some(atr) = &self.atr {
            if !t.ends_with('\n') {
                t.push('\n');
            }
            t.push_str(&format!(
                "ATR {}\n{}",
                crate::scenario::hex_spaced(atr),
                decode::to_text(&decode::atr(atr), atr)
            ));
        }
        t
    }
}

/// An open connection to a card (or to a reader, in direct mode).
pub trait CardLink: Send {
    fn status(&self) -> Result<CardStatus, Error>;
    /// A Direct connection: to the reader, which takes control codes, not the card's commands.
    fn direct(&self) -> bool;
    /// Sends an APDU (SCardTransmit); the answer is at most `max_response` bytes.
    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error>;
    /// Sends a control code to the reader (SCardControl).
    fn control(&mut self, code: u32, data: &[u8], max_response: usize) -> Result<Vec<u8>, Error>;
    /// Reads one of the reader's attributes (SCardGetAttrib), as the driver gives it.
    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error>;
    /// Ends the connection. On failure the connection is handed back with the error.
    fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)>;
    /// Connects again (SCardReconnect), the card left, reset or unpowered first, with this
    /// share mode and protocol.
    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error>;
    /// The command ApduStudio stopped waiting for, while the reader hasn't answered it: the
    /// connection's calls answer `stall::STALLED` meanwhile.
    fn stall(&self) -> Option<stall::Stall> {
        None
    }
    /// Words of the connection's own for its last error, when it was `e`: what a phone says of
    /// a card lost, a command too long. None: the service's text says it all.
    fn explain(&self, _e: Error) -> Option<String> {
        None
    }
    /// Why this connection takes no CCID escape command, when it takes none (a phone's): an
    /// agent's escape command is then refused before the person is asked to approve it.
    fn refuses_escape(&self) -> Option<String> {
        None
    }
    /// A number that tells this connection from every other the program made (`stall` gives
    /// one to each), None for a link that has none. What the person allows an agent for the
    /// session holds for that connection only: a PC/SC connection ends with its card (taken
    /// out, it answers SCARD_W_REMOVED_CARD), so another card, even of the same ATR, needs
    /// another connection, and is asked again.
    fn id(&self) -> Option<u64> {
        None
    }
    /// What the reader told of the connection's card as it found it (`Contactless`), nothing
    /// sent: None for a PC/SC reader. The connection's card, never one laid since: once it
    /// left, the error `status` gives. A Direct connection, bound to no card, gives the card
    /// there now, if any.
    fn contactless(&self) -> Result<Option<Contactless>, Error> {
        Ok(None)
    }
    /// The reader's own measure of the last `transmit`'s exchange with the card, without the
    /// time it took to reach the reader: a phone's `us` (phone link §6), zero when the phone
    /// answered alone. None for a PC/SC reader, which measures nothing, or after a `transmit`
    /// that failed: the PC's clock then tells the time.
    fn measured(&self) -> Option<Duration> {
        None
    }
    /// What stops this connection's call in flight from another thread, when its link can be
    /// told to stop: a phone's sends `cancel` (phone link §9.4). `stall` then waits for the
    /// end the link gives the call, as long as the link says it may take, before giving it up.
    /// None for a PC/SC reader: PC/SC documents no way to end an SCardTransmit (`stall`).
    fn stopper(&self) -> Option<Arc<dyn Stopper>> {
        None
    }
    /// Who sends the commands that follow, for a reader that shows them: a phone shows them
    /// on its screen (phone link §9.5). A PC/SC reader shows nothing, and ignores it. Told
    /// before each call: the commands of one call (GET RESPONSE after 61xx) share it.
    fn sent_by(&mut self, _sender: Sender) {}
}

/// Who sent a command, for a reader that shows it: the person holding the card sees who acts
/// on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Typed or chosen in the window or its console, or sent by `apdustudio-cli send`.
    Person,
    /// A `.apdu` or JavaScript script's run.
    Script,
    /// An agent's call: `Sender::cleared` says how the guard let each command go.
    Agent,
}

/// How the guard let an agent's command go, as it decided for the call (phone link §9.5,
/// `reads` and `approved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clearance {
    /// It only reads: by ISO/IEC 7816-4 or PC/SC, or by a library's declaration the person
    /// trusted.
    Reads,
    /// The person approved it in the window, for this call or for the session.
    Approved,
    /// Neither: `mcp --allow` or `--dangerously-allow-all-commands` let it go.
    Allowed,
}

/// Who sends a call's commands, the number of its exchange as the program lists it
/// (`runner::Numbers`): the window's exchanges, or a count from 1 without a window; and the
/// time its caller gives a command at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sender {
    pub origin: Origin,
    pub exchange: u64,
    /// The run's time limit (`--timeout`) or an agent's for its call; None: none. A reader
    /// that gives the card a time of its own gives it no more (phone link §9.3).
    pub within: Option<std::time::Duration>,
    /// How the guard let an agent's command go; None for a command no guard judged (a
    /// person's, a script's).
    pub cleared: Option<Clearance>,
}

/// Stops a connection's call in flight, from the thread that waits for it
/// (`CardLink::stopper`).
pub trait Stopper: Send + Sync {
    /// The person or an agent stopped the call: the link stops it, and the call ends as the
    /// link then says, within the time returned.
    fn stop(&self) -> Duration;
    /// The call ended: a stop asked as it ended doesn't reach the next.
    fn over(&self);
}

/// True for the errors of a service context that no longer works: the service stopped
/// (Windows stops it when its last reader goes, and starts it again with the next) or
/// restarted. A new context may work.
pub fn stale_context(e: Error) -> bool {
    matches!(
        e,
        Error::ServiceStopped | Error::NoService | Error::InvalidHandle
    )
}

/// Whether a card is in the reader, as far as its state tells: None while the state can't be
/// read (SCARD_STATE_UNAVAILABLE: Windows says so while a Direct connection holds the reader).
pub fn card_present(state: State) -> Option<bool> {
    if state.contains(State::PRESENT) {
        Some(true)
    } else if state.contains(State::EMPTY) {
        Some(false)
    } else {
        None
    }
}

/// Opens the smart card service; called at start and again when the service was not running.
pub type SystemOpener = Box<dyn Fn() -> Result<Box<dyn CardSystem>, Error> + Send>;

// ------------------------------------------------------------------------------- PC/SC

/// The Windows smart card service (WinSCard) or pcsc-lite, through the `pcsc` crate.
pub struct PcscSystem {
    ctx: pcsc::Context,
    /// The readers' names as PC/SC gives them, by the name shown: on Windows they are in the
    /// system's code page, and a name with an accent is only found again by its bytes.
    names: std::collections::HashMap<String, CString>,
}

impl PcscSystem {
    pub fn establish() -> Result<Self, Error> {
        Ok(PcscSystem {
            ctx: pcsc::Context::establish(pcsc::Scope::User)?,
            names: std::collections::HashMap::new(),
        })
    }

    /// The name PC/SC knows for the reader shown as `name`.
    fn c_name(&self, name: &str) -> Result<CString, Error> {
        match self.names.get(name) {
            Some(c) => Ok(c.clone()),
            None => CString::new(name).map_err(|_| Error::UnknownReader),
        }
    }

    /// The opener the app uses outside tests, without phones.
    pub fn opener() -> SystemOpener {
        stall::opener(PcscSystem::raw_opener())
    }

    /// The opener of the service as it is, for `stall::opener` or `phone::opener` to wrap.
    pub fn raw_opener() -> SystemOpener {
        Box::new(|| Ok(Box::new(PcscSystem::establish()?) as Box<dyn CardSystem>))
    }
}

/// A reader's name as shown: PC/SC's bytes read in the system's code page on Windows (its
/// ANSI API), as UTF-8 elsewhere.
fn shown(c: &std::ffi::CStr) -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
        let b = c.to_bytes();
        if b.is_ascii() {
            return String::from_utf8_lossy(b).into_owned();
        }
        let Ok(len) = i32::try_from(b.len()) else {
            return c.to_string_lossy().into_owned();
        };
        let mut wide = vec![0u16; b.len()];
        let n = unsafe { MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), len, wide.as_mut_ptr(), len) };
        if n > 0 {
            return String::from_utf16_lossy(&wide[..n as usize]);
        }
    }
    c.to_string_lossy().into_owned()
}

impl CardSystem for PcscSystem {
    fn readers(&mut self) -> Result<Vec<String>, Error> {
        let mut names = Vec::new();
        for c in self.ctx.list_readers_owned()? {
            let name = shown(&c);
            self.names.insert(name.clone(), c);
            names.push(name);
        }
        Ok(names)
    }

    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        let mut states = names
            .iter()
            .map(|n| Ok(pcsc::ReaderState::new(self.c_name(n)?, State::UNAWARE)))
            .collect::<Result<Vec<_>, Error>>()?;
        self.ctx.get_status_change(Duration::ZERO, &mut states)?;
        Ok(states
            .iter()
            .map(|s| ReaderStatus {
                name: shown(s.name()),
                state: s.event_state(),
                atr: s.atr().to_vec(),
                events: s.event_count(),
            })
            .collect())
    }

    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error> {
        let (mode, protos) = pcsc_modes(share, proto);
        let card = self.ctx.connect(&self.c_name(reader)?, mode, protos)?;
        Ok(Box::new(PcscLink {
            card: Some(card),
            direct: share == Share::Direct,
        }))
    }
}

/// The share mode and protocols to ask PC/SC for: Direct asks for no protocol.
fn pcsc_modes(share: Share, proto: Proto) -> (pcsc::ShareMode, pcsc::Protocols) {
    let protos = match proto {
        Proto::T0 => pcsc::Protocols::T0,
        Proto::T1 => pcsc::Protocols::T1,
        Proto::Any => pcsc::Protocols::ANY,
    };
    match share {
        Share::Shared => (pcsc::ShareMode::Shared, protos),
        Share::Exclusive => (pcsc::ShareMode::Exclusive, protos),
        Share::Direct => (pcsc::ShareMode::Direct, pcsc::Protocols::UNDEFINED),
    }
}

fn pcsc_disposition(disp: Disp) -> pcsc::Disposition {
    match disp {
        Disp::PowerDown => pcsc::Disposition::UnpowerCard,
        Disp::Reset => pcsc::Disposition::ResetCard,
        Disp::Leave => pcsc::Disposition::LeaveCard,
        Disp::Eject => pcsc::Disposition::EjectCard,
    }
}

struct PcscLink {
    /// Some until it disconnects.
    card: Option<pcsc::Card>,
    /// Connected in Direct mode, with no protocol: pcsc's transmit would panic.
    direct: bool,
}

impl PcscLink {
    fn card(&self) -> &pcsc::Card {
        self.card
            .as_ref()
            .expect("a link has its card until it disconnects")
    }
}

/// A link dropped without a disconnect (a failed call's) leaves the card as it is: pcsc's own
/// drop would reset it, and lose what was selected and the security state.
impl Drop for PcscLink {
    fn drop(&mut self) {
        if let Some(card) = self.card.take() {
            let _ = card.disconnect(pcsc::Disposition::LeaveCard);
        }
    }
}

impl CardLink for PcscLink {
    fn status(&self) -> Result<CardStatus, Error> {
        let s = self.card().status2_owned()?;
        Ok(CardStatus {
            status: s.status(),
            // Windows gives the protocol the card was last used with: a Direct connection
            // uses none (SCARD_PROTOCOL_UNDEFINED).
            protocol: s.protocol2().filter(|_| !self.direct),
            atr: s.atr().to_vec(),
        })
    }

    fn direct(&self) -> bool {
        self.direct
    }

    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        if self.direct {
            // card::transmit says why first; this only keeps pcsc from panicking.
            return Err(Error::ProtoMismatch);
        }
        let mut buf = vec![0u8; max_response];
        Ok(self.card().transmit(apdu, &mut buf)?.to_vec())
    }

    fn control(&mut self, code: u32, data: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        let mut buf = vec![0u8; max_response];
        // DWORD is u32 on Windows and macOS, and unsigned long (u64) on 64-bit Linux.
        #[allow(clippy::useless_conversion)]
        let code = pcsc::ffi::DWORD::from(code);
        Ok(self.card().control(code, data, &mut buf)?.to_vec())
    }

    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
        self.card().get_attribute_owned(attr)
    }

    fn disconnect(mut self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
        let direct = self.direct;
        let Some(card) = self.card.take() else {
            return Ok(());
        };
        card.disconnect(pcsc_disposition(disp))
            .map_err(|(card, e)| {
                let link = PcscLink {
                    card: Some(card),
                    direct,
                };
                (Box::new(link) as Box<dyn CardLink>, e)
            })
    }

    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
        let (mode, protos) = pcsc_modes(share, proto);
        self.card
            .as_mut()
            .expect("a link has its card until it disconnects")
            .reconnect(mode, protos, pcsc_disposition(disp))?;
        self.direct = share == Share::Direct;
        Ok(())
    }
}

#[cfg(test)]
mod fake_tests {
    use super::*;
    use fake::{FakeCard, FakeSystem, Op};

    const CHALLENGE: [u8; 5] = [0x00, 0x84, 0x00, 0x00, 0x08];
    const ANSWER: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00];

    fn card() -> FakeCard {
        FakeCard {
            atr: vec![0x3B, 0x00],
            protocol: Protocol::T1,
        }
    }

    /// The words read back as written, in any case; the window has its own labels.
    #[test]
    fn the_settings_words_read_back_as_written() {
        for s in [Share::Shared, Share::Exclusive, Share::Direct] {
            assert_eq!(s.to_string().parse::<Share>(), Ok(s));
            assert_eq!(s.to_string().to_uppercase().parse::<Share>(), Ok(s));
        }
        for p in [Proto::Any, Proto::T0, Proto::T1] {
            assert_eq!(p.to_string().parse::<Proto>(), Ok(p));
            assert_eq!(p.to_string().to_uppercase().parse::<Proto>(), Ok(p));
        }
        for d in [Disp::Leave, Disp::Reset, Disp::PowerDown] {
            assert_eq!(d.to_string().parse::<Disp>(), Ok(d));
            assert_eq!(d.label().parse::<Disp>(), Ok(d));
        }
        assert_eq!("T=1".parse::<Proto>(), Ok(Proto::T1));
        assert_eq!(Proto::Any.label(), "T0 | T1");
        assert_eq!(
            "eject".parse::<Disp>(),
            Err("disposition is leave, reset or unpower: eject".into())
        );
        assert_eq!(
            "t2".parse::<Proto>(),
            Err("protocol is any, t0 or t1: t2".into())
        );
    }

    /// As PC/SC: a connection whose card went out answers RemovedCard, even once a card is
    /// back, until it reconnects.
    #[test]
    fn a_fake_card_taken_out_answers_removed_until_reconnected() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer(&CHALLENGE, &ANSWER);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        assert_eq!(l.transmit(&CHALLENGE, 256), Ok(ANSWER.to_vec()));
        f.set_card(None);
        assert_eq!(l.transmit(&CHALLENGE, 256), Err(Error::RemovedCard));
        assert_eq!(l.status().err(), Some(Error::RemovedCard));
        assert_eq!(
            l.reconnect(Share::Shared, Proto::Any, Disp::Leave),
            Err(Error::NoSmartcard)
        );
        f.set_card(Some(card()));
        assert_eq!(l.transmit(&CHALLENGE, 256), Err(Error::RemovedCard));
        l.reconnect(Share::Shared, Proto::Any, Disp::Leave)
            .expect("the card that is in now");
        assert_eq!(l.transmit(&CHALLENGE, 256), Ok(ANSWER.to_vec()));
    }

    /// A card that answers once, fails once or computes its answer: what a test of a counter,
    /// a reset or an error needs.
    #[test]
    fn a_fake_answers_once_fails_once_and_computes() {
        let verify = [0x00, 0x20, 0x00, 0x80, 0x02, 0x12, 0x34];
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer_once(&verify, &[0x63, 0xC2])
            .answer_once(&verify, &[0x63, 0xC1])
            .answer(&verify, &[0x69, 0x83])
            .respond(|c| (c.first() == Some(&0x80)).then(|| vec![c[1], 0x90, 0x00]));
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        let answers: Vec<_> = (0..3).map(|_| l.transmit(&verify, 256)).collect();
        assert_eq!(
            answers,
            [
                Ok(vec![0x63, 0xC2]),
                Ok(vec![0x63, 0xC1]),
                Ok(vec![0x69, 0x83])
            ]
        );
        assert_eq!(
            l.transmit(&[0x80, 0x60, 0, 0], 256),
            Ok(vec![0x60, 0x90, 0x00])
        );
        assert_eq!(l.transmit(&[0x00, 0x60, 0, 0], 256), Ok(vec![0x6D, 0x00]));

        f.fail_next(Op::Transmit, Error::ResetCard);
        assert_eq!(l.transmit(&verify, 256), Err(Error::ResetCard));
        assert_eq!(l.transmit(&verify, 256), Ok(vec![0x69, 0x83]), "once only");
        f.fail_next(Op::Status, Error::ReaderUnavailable)
            .fail_next(Op::Control, Error::InvalidParameter)
            .fail_next(Op::Reconnect, Error::SharingViolation);
        assert_eq!(l.status().err(), Some(Error::ReaderUnavailable));
        assert_eq!(l.control(1, &[], 16), Err(Error::InvalidParameter));
        assert_eq!(
            l.reconnect(Share::Exclusive, Proto::Any, Disp::Leave),
            Err(Error::SharingViolation)
        );
        f.fail_next(Op::Disconnect, Error::InvalidHandle);
        let Err((l, e)) = l.disconnect(Disp::Leave) else {
            panic!("the disconnection should fail");
        };
        assert_eq!(e, Error::InvalidHandle);
        assert!(l.disconnect(Disp::Leave).is_ok());
        f.fail_next(Op::Connect, Error::SharingViolation);
        assert_eq!(
            s.connect("R", Share::Exclusive, Proto::Any).err(),
            Some(Error::SharingViolation)
        );
    }
}

/// Taken by each live test: they share the real readers, and a direct connection held by one
/// keeps another from reading the card (SCARD_E_SHARING_VIOLATION). The tests run in parallel
/// by default, so they wait for each other here.
#[cfg(test)]
pub(crate) fn live_test() -> std::sync::MutexGuard<'static, ()> {
    static LIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LIVE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod live {
    use super::*;

    /// Talks to the real smart card service; run with `cargo test -- --ignored`.
    /// Without a reader the service answers "no readers" (or isn't running at all).
    #[test]
    #[ignore]
    fn the_real_service_answers() {
        let _live = live_test();
        match PcscSystem::establish() {
            Err(e) => assert!(
                matches!(e, Error::NoService | Error::ServiceStopped),
                "unexpected: {e:?}"
            ),
            Ok(mut s) => match s.readers() {
                Ok(names) => {
                    let states = s.reader_states(&names).expect("reader states");
                    assert_eq!(states.len(), names.len());
                    eprintln!("readers: {states:?}");
                }
                Err(e) => assert_eq!(e, Error::NoReadersAvailable),
            },
        }
    }

    /// A direct connection, which needs no card, to the first reader reconnects (the card,
    /// if any, left as it is) and disconnects. Without a reader there is nothing to do.
    /// "real" in its name: `cargo test real -- --ignored` runs it with the others.
    #[test]
    #[ignore]
    fn a_real_direct_connection_reconnects() {
        let _live = live_test();
        let Ok(mut s) = PcscSystem::establish() else {
            return;
        };
        let Some(name) = s.readers().ok().and_then(|n| n.into_iter().next()) else {
            return;
        };
        let mut link = s
            .connect(&name, Share::Direct, Proto::Any)
            .expect("a direct connection");
        link.reconnect(Share::Direct, Proto::Any, Disp::Leave)
            .expect("reconnect");
        eprintln!("{name}: reconnected");
        link.disconnect(Disp::Leave)
            .map_err(|(_, e)| e)
            .expect("disconnect");
    }
}

// -------------------------------------------------------------------------------- fake

/// A scripted reader for the tests and `--demo` (see `demo.rs`): no hardware needed.
///
/// `FakeSystem` is a cheap handle to shared state, so a test keeps one copy to script answers
/// and read back what the app sent, while the app owns the others.
#[cfg_attr(not(test), allow(dead_code))]
pub mod fake {
    use super::*;
    use std::sync::{Arc, Mutex, PoisonError};

    /// A card sitting in a fake reader.
    #[derive(Clone, Debug)]
    pub struct FakeCard {
        pub atr: Vec<u8>,
        pub protocol: Protocol,
    }

    #[derive(Clone, Debug)]
    pub struct FakeReader {
        pub name: String,
        pub card: Option<FakeCard>,
        /// Counts the cards put in or taken out: a connection made before answers
        /// `RemovedCard`, as PC/SC does, until it reconnects.
        pub inserted: u64,
    }

    /// An operation of a connection, for `fail_next`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Op {
        Connect,
        Transmit,
        Control,
        Status,
        Reconnect,
        Disconnect,
    }

    /// An answer computed from the command (`respond`): None leaves it to the next.
    pub type Responder = Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send>;

    /// Something the app sent, in order.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Sent {
        Connect {
            reader: String,
            share: Share,
            proto: Proto,
        },
        Transmit(Vec<u8>),
        Control(u32, Vec<u8>),
        Attribute(Attribute),
        Disconnect(Disp),
        Reconnect {
            share: Share,
            proto: Proto,
            disp: Disp,
        },
    }

    #[derive(Default)]
    pub struct FakeState {
        pub readers: Vec<FakeReader>,
        /// Error returned when the app opens the service (e.g. `Error::NoService`).
        pub open_error: Option<Error>,
        /// Answers to APDUs, matched on the exact bytes sent.
        pub answers: Vec<(Vec<u8>, Vec<u8>)>,
        /// Answers of the card in one reader, before `answers`: (reader, APDU, answer).
        pub reader_answers: Vec<(String, Vec<u8>, Vec<u8>)>,
        /// Each APDU sent, with the reader it went to.
        pub routed: Vec<(String, Vec<u8>)>,
        /// Answers to control codes, matched on code and data.
        pub control_answers: Vec<(u32, Vec<u8>, Vec<u8>)>,
        /// The reader's attributes; any other is "not supported", as many drivers answer.
        pub attributes: Vec<(Attribute, Vec<u8>)>,
        /// Answer to an APDU that has no script ("instruction not supported").
        pub default_answer: Vec<u8>,
        /// How long each APDU takes to answer (a slow card).
        pub delay: Duration,
        /// How many APDUs reached the reader, answered or not yet (`sent` holds the answered).
        pub begun: usize,
        /// APDUs the fake panics on, as a driver's bug would.
        pub panics: Vec<Vec<u8>>,
        /// APDUs the reader doesn't answer until `release` (`hang_on`).
        pub hangs: Vec<Vec<u8>>,
        /// How many times `release` was called.
        pub released: u64,
        /// How many commands a hang holds now (`holding`).
        pub held: usize,
        /// Readers a Direct connection holds: their state can't be read meanwhile, as on Windows.
        pub held_direct: Vec<String>,
        /// How many times the service stopped: a context opened before fails.
        pub stops: u32,
        /// Answers used once each, in order, before the others: (APDU, answer).
        pub once: Vec<(Vec<u8>, Vec<u8>)>,
        /// Answers computed from the command, after the fixed ones.
        pub responders: Vec<Responder>,
        /// The next operations to fail, each once: (operation, error).
        pub failures: Vec<(Op, Error)>,
        pub sent: Vec<Sent>,
        /// Who the links were told sent their next commands (`CardLink::sent_by`).
        pub senders: Vec<Sender>,
    }

    #[derive(Clone, Default)]
    pub struct FakeSystem {
        pub state: Arc<Mutex<FakeState>>,
        /// The service's `stops` when this context was opened.
        opened_at: u32,
    }

    impl FakeSystem {
        /// One reader with a T=1 card in it.
        pub fn with_card(reader: &str, atr: &[u8]) -> Self {
            let f = FakeSystem::default();
            {
                let mut s = f.state.lock().unwrap_or_else(PoisonError::into_inner);
                s.default_answer = vec![0x6D, 0x00];
                s.readers.push(FakeReader {
                    name: reader.to_string(),
                    card: Some(FakeCard {
                        atr: atr.to_vec(),
                        protocol: Protocol::T1,
                    }),
                    inserted: 0,
                });
            }
            f
        }

        /// Adds a reader with a T=1 card in it.
        pub fn add_reader(&self, reader: &str, atr: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .push(FakeReader {
                    name: reader.to_string(),
                    card: Some(FakeCard {
                        atr: atr.to_vec(),
                        protocol: Protocol::T1,
                    }),
                    inserted: 0,
                });
            self
        }

        /// The card in `reader` answers `response` whenever `apdu` is sent to it.
        pub fn answer_in(&self, reader: &str, apdu: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .reader_answers
                .push((reader.to_string(), apdu.to_vec(), response.to_vec()));
            self
        }

        /// The APDUs sent to `reader`, in order.
        pub fn sent_to(&self, reader: &str) -> Vec<Vec<u8>> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .routed
                .iter()
                .filter(|(r, _)| r == reader)
                .map(|(_, a)| a.clone())
                .collect()
        }

        /// Panics whenever `apdu` is sent, as a bug would (what survives it).
        pub fn panic_on(&self, apdu: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .panics
                .push(apdu.to_vec());
            self
        }

        /// The reader doesn't answer `apdu`: its SCardTransmit waits until `release`, or until
        /// the card is taken out, which ends it with SCARD_F_INTERNAL_ERROR, as a contactless
        /// reader did.
        pub fn hang_on(&self, apdu: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hangs
                .push(apdu.to_vec());
            self
        }

        /// How many commands the reader holds now (`hang_on`): sent, not answered. `sent` lists
        /// a command once it is answered only.
        pub fn holding(&self) -> usize {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .held
        }

        /// The reader answers the commands it held (`hang_on`), and the next ones at once.
        pub fn release(&self) {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            s.hangs.clear();
            s.released += 1;
        }

        /// Answers `response` the next time `apdu` is sent, before the other answers: several
        /// for the same command go in order (63 C2, then 63 C1).
        pub fn answer_once(&self, apdu: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .once
                .push((apdu.to_vec(), response.to_vec()));
            self
        }

        /// Answers what `f` gives for a command no fixed answer matches (a VERIFY with any
        /// PIN, say).
        pub fn respond(&self, f: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .responders
                .push(Box::new(f));
            self
        }

        /// The next `op` of a connection fails with `e`, once.
        pub fn fail_next(&self, op: Op, e: Error) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .failures
                .push((op, e));
            self
        }

        /// Err(the error) when `op` is to fail now.
        fn failing(&self, op: Op) -> Result<(), Error> {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            match s.failures.iter().position(|(o, _)| *o == op) {
                Some(i) => Err(s.failures.remove(i).1),
                None => Ok(()),
            }
        }

        /// Answers `response` whenever `apdu` is sent.
        pub fn answer(&self, apdu: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .answers
                .push((apdu.to_vec(), response.to_vec()));
            self
        }

        pub fn answer_control(&self, code: u32, data: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .control_answers
                .push((code, data.to_vec(), response.to_vec()));
            self
        }

        /// Gives the reader the attribute `attr` with this value.
        pub fn attribute(&self, attr: Attribute, value: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .attributes
                .push((attr, value.to_vec()));
            self
        }

        /// Takes the card out of (None) or puts one into the first reader. A connection to it
        /// then answers `RemovedCard` until it reconnects.
        pub fn set_card(&self, card: Option<FakeCard>) {
            if let Some(r) = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .first_mut()
            {
                r.card = card;
                r.inserted += 1;
            }
        }

        /// How many APDUs reached the reader, those it hasn't answered yet included.
        pub fn begun(&self) -> usize {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .begun
        }

        pub fn sent(&self) -> Vec<Sent> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .clone()
        }

        /// Who the links were told sent their next commands, in order.
        pub fn senders(&self) -> Vec<Sender> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .senders
                .clone()
        }

        /// The opener to hand to the app: as the real one's, its connections make their calls
        /// on a thread of their own (`stall`).
        pub fn opener(&self) -> SystemOpener {
            stall::opener(self.raw_opener())
        }

        /// The opener as it is, for `stall::opener` or `phone::opener` to wrap.
        pub fn raw_opener(&self) -> SystemOpener {
            let me = self.clone();
            Box::new(move || {
                let s = me.state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(e) = s.open_error {
                    return Err(e);
                }
                let opened = FakeSystem {
                    state: me.state.clone(),
                    opened_at: s.stops,
                };
                Ok(Box::new(opened) as Box<dyn CardSystem>)
            })
        }

        /// The service stops and starts again, as Windows' does when its readers go and come:
        /// the contexts opened before fail (SCARD_E_SERVICE_STOPPED).
        pub fn stop_service(&self) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .stops += 1;
        }

        /// The service is down (no reader: Windows keeps it stopped), or up again.
        pub fn service_down(&self, down: bool) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .open_error = down.then_some(Error::NoService);
        }

        /// Err once the service stopped since this context was opened.
        fn alive(&self) -> Result<(), Error> {
            let stops = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .stops;
            if stops == self.opened_at {
                Ok(())
            } else {
                Err(Error::ServiceStopped)
            }
        }

        /// A Direct connection holds `reader` (true) or lets it go.
        fn hold(&self, reader: &str, held: bool) {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if held {
                s.held_direct.push(reader.to_string());
            } else if let Some(i) = s.held_direct.iter().position(|r| r == reader) {
                s.held_direct.remove(i);
            }
        }

        /// The card in `reader`, and how many cards went in or out of it so far.
        fn card_and_count(&self, reader: &str) -> Result<(Option<FakeCard>, u64), Error> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .iter()
                .find(|r| r.name == reader)
                .map(|r| (r.card.clone(), r.inserted))
                .ok_or(Error::UnknownReader)
        }
    }

    impl CardSystem for FakeSystem {
        fn readers(&mut self) -> Result<Vec<String>, Error> {
            self.alive()?;
            let names: Vec<String> = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .iter()
                .map(|r| r.name.clone())
                .collect();
            if names.is_empty() {
                Err(Error::NoReadersAvailable)
            } else {
                Ok(names)
            }
        }

        fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
            // Like Windows: more than STATUS_BATCH readers in one call is refused.
            if names.len() > STATUS_BATCH {
                return Err(Error::InvalidValue);
            }
            self.alive()?;
            names
                .iter()
                .map(|n| {
                    let (card, count) = self.card_and_count(n)?;
                    let held = self
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .held_direct
                        .contains(n);
                    Ok(ReaderStatus {
                        name: n.clone(),
                        state: if held {
                            State::UNAVAILABLE
                        } else if card.is_some() {
                            State::PRESENT
                        } else {
                            State::EMPTY
                        },
                        atr: card.map(|c| c.atr).unwrap_or_default(),
                        events: u32::try_from(count).unwrap_or(u32::MAX),
                    })
                })
                .collect()
        }

        fn connect(
            &mut self,
            reader: &str,
            share: Share,
            proto: Proto,
        ) -> Result<Box<dyn CardLink>, Error> {
            self.alive()?;
            let (card, inserted) = self.card_and_count(reader)?;
            self.failing(Op::Connect)?;
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Connect {
                    reader: reader.to_string(),
                    share,
                    proto,
                });
            let direct = share == Share::Direct;
            if direct {
                self.hold(reader, true);
            }
            match (card, share) {
                (Some(card), _) => Ok(Box::new(FakeLink {
                    system: self.clone(),
                    reader: reader.to_string(),
                    card: Some(card),
                    direct,
                    inserted,
                })),
                (None, Share::Direct) => Ok(Box::new(FakeLink {
                    system: self.clone(),
                    reader: reader.to_string(),
                    card: None,
                    direct,
                    inserted,
                })),
                (None, _) => Err(Error::NoSmartcard),
            }
        }
    }

    struct FakeLink {
        system: FakeSystem,
        reader: String,
        card: Option<FakeCard>,
        direct: bool,
        /// The reader's count of cards in and out when this link connected.
        inserted: u64,
    }

    impl Drop for FakeLink {
        fn drop(&mut self) {
            if self.direct {
                self.system.hold(&self.reader, false);
            }
        }
    }

    impl FakeLink {
        /// RemovedCard when the card it connected to went out since (another may be in now).
        fn same_card(&self) -> Result<(), Error> {
            let (_, now) = self.system.card_and_count(&self.reader)?;
            if self.card.is_some() && now != self.inserted {
                Err(Error::RemovedCard)
            } else {
                Ok(())
            }
        }

        fn fits(resp: Vec<u8>, max_response: usize) -> Result<Vec<u8>, Error> {
            if resp.len() > max_response {
                Err(Error::InsufficientBuffer)
            } else {
                Ok(resp)
            }
        }
    }

    impl CardLink for FakeLink {
        fn status(&self) -> Result<CardStatus, Error> {
            self.system.failing(Op::Status)?;
            self.same_card()?;
            match &self.card {
                Some(c) => Ok(CardStatus {
                    status: Status::PRESENT | Status::POWERED | Status::SPECIFIC,
                    protocol: (!self.direct).then_some(c.protocol),
                    atr: c.atr.clone(),
                }),
                None => Ok(CardStatus {
                    status: Status::ABSENT,
                    protocol: None,
                    atr: Vec::new(),
                }),
            }
        }

        fn direct(&self) -> bool {
            self.direct
        }

        fn sent_by(&mut self, sender: Sender) {
            self.system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .senders
                .push(sender);
        }

        fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
            if self.direct {
                // As PcscLink: card::transmit refuses first.
                return Err(Error::ProtoMismatch);
            }
            if self.card.is_none() {
                return Err(Error::NoSmartcard);
            }
            self.same_card()?;
            self.system.failing(Op::Transmit)?;
            let (delay, panics, hangs, released) = {
                let mut s = self
                    .system
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                s.begun += 1;
                (
                    s.delay,
                    s.panics.iter().any(|a| a == apdu),
                    s.hangs.iter().any(|a| a == apdu),
                    s.released,
                )
            };
            if panics {
                panic!(
                    "a fake driver's bug on {}",
                    crate::scenario::hex_spaced(apdu)
                );
            }
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            if hangs {
                /// Counts the command held while it is, however the hang ends.
                struct Held<'a>(&'a Mutex<FakeState>);
                impl Drop for Held<'_> {
                    fn drop(&mut self) {
                        self.0.lock().unwrap_or_else(PoisonError::into_inner).held -= 1;
                    }
                }
                self.system
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .held += 1;
                let _held = Held(&self.system.state);
                loop {
                    if self.same_card().is_err() {
                        return Err(Error::InternalError);
                    }
                    let now = self
                        .system
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .released;
                    if now != released {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Transmit(apdu.to_vec()));
            s.routed.push((self.reader.clone(), apdu.to_vec()));
            let once = s
                .once
                .iter()
                .position(|(a, _)| a == apdu)
                .map(|i| s.once.remove(i).1);
            let own = s
                .reader_answers
                .iter()
                .find(|(r, a, _)| *r == self.reader && a == apdu)
                .map(|(_, _, r)| r.clone());
            let resp = once
                .or(own)
                .or_else(|| {
                    s.answers
                        .iter()
                        .find(|(a, _)| a == apdu)
                        .map(|(_, r)| r.clone())
                })
                .or_else(|| s.responders.iter().find_map(|f| f(apdu)))
                .unwrap_or_else(|| s.default_answer.clone());
            Self::fits(resp, max_response)
        }

        fn control(
            &mut self,
            code: u32,
            data: &[u8],
            max_response: usize,
        ) -> Result<Vec<u8>, Error> {
            self.system.failing(Op::Control)?;
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Control(code, data.to_vec()));
            let resp = s
                .control_answers
                .iter()
                .find(|(c, d, _)| *c == code && d == data)
                .map(|(_, _, r)| r.clone())
                .ok_or(Error::InvalidParameter)?;
            Self::fits(resp, max_response)
        }

        fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Attribute(attr));
            s.attributes
                .iter()
                .find(|(a, _)| *a == attr)
                .map(|(_, v)| v.clone())
                .ok_or(Error::UnsupportedFeature)
        }

        fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
            if let Err(e) = self.system.failing(Op::Disconnect) {
                return Err((self, e));
            }
            self.system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Disconnect(disp));
            Ok(())
        }

        fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
            self.system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Reconnect { share, proto, disp });
            self.system.failing(Op::Reconnect)?;
            // The card as it is now: taken out, put back or changed since the connection. A
            // reconnection that fails leaves the link as it was.
            let (card, inserted) = self.system.card_and_count(&self.reader)?;
            if card.is_none() && share != Share::Direct {
                return Err(Error::NoSmartcard);
            }
            let direct = share == Share::Direct;
            if direct != self.direct {
                self.system.hold(&self.reader, direct);
            }
            self.card = card;
            self.inserted = inserted;
            self.direct = direct;
            Ok(())
        }
    }
}
