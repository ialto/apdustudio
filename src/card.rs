// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Exchanges with the card (SCardTransmit) and the reader (standard control codes,
//! SCardGetAttrib), and the texts shown for the answers. Only PC/SC: no code of one maker.

use std::fmt;
use std::time::{Duration, Instant};

use crate::decode::{field, Field, Span};
use crate::reader::{Attribute, CardLink, Error, State, Status};

/// Why an exchange with the card failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeError {
    /// No card connection is open.
    NoCard,
    /// The connection is Direct: to the reader, not the card.
    Direct,
    /// The reader or the card refused: the smart card service's error.
    Reader(Error),
    /// The same, with the connection's own words for it (`CardLink::explain`: a phone's say
    /// what happened and what to do).
    Said(Error, String),
    /// The reader didn't answer, and ApduStudio stopped waiting when asked to (an agent's call
    /// stopped, the person's Stop or Esc: `reader::stall`): this command (`earlier` false), or
    /// an earlier one the reader still hasn't answered, asked `waited` ago.
    Stalled { waited: Duration, earlier: bool },
}

impl ExchangeError {
    /// The service's error, when it ended the connection: each command after it fails at once,
    /// until the connection is made again. PC/SC gives these when the card was taken out, reset
    /// (by another program, say) or left without power, when the reader or the service went
    /// away, or the system ended the service's work (shutting down, logging off); a phone, when
    /// its card left or was activated again, or its link ended. An unresponsive card and a
    /// failed talk with the service or the reader aren't clearly final: left out.
    pub fn ended(&self) -> Option<Error> {
        use Error::*;
        match self {
            ExchangeError::Reader(e) | ExchangeError::Said(e, _) => matches!(
                e,
                RemovedCard
                    | ResetCard
                    | UnpoweredCard
                    | NoSmartcard
                    | ReaderUnavailable
                    | UnknownReader
                    | NoReadersAvailable
                    | InvalidHandle
                    | NoService
                    | ServiceStopped
                    | Shutdown
                    | SystemCancelled
            )
            .then_some(*e),
            _ => None,
        }
    }
}

/// Why a command can't go out: no connection is open.
pub const NO_CONNECTION: &str = "No card connection: connect first.";

/// Why a command can't go to the card: the connection is Direct (pcsc would panic).
pub const DIRECT: &str = "A Direct connection reaches the reader, not the card: connect \
    Shared or Exclusive to send to the card. In Direct, the reader takes CCID escape commands.";

impl fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExchangeError::NoCard => f.write_str(NO_CONNECTION),
            ExchangeError::Direct => f.write_str(DIRECT),
            ExchangeError::Reader(e) => f.write_str(&error_text(*e)),
            ExchangeError::Said(e, words) => f.write_str(&said_text(*e, words)),
            ExchangeError::Stalled {
                waited,
                earlier: false,
            } => write!(
                f,
                "The reader didn't answer in {}, and ApduStudio stopped waiting, as it was \
                 asked to. The command may still be in the reader: taking the card out, or \
                 unplugging the reader, ends it.",
                waited_text(*waited)
            ),
            ExchangeError::Stalled {
                waited,
                earlier: true,
            } => write!(
                f,
                "The reader is still busy: it hasn't answered an earlier command, sent {} ago, \
                 that ApduStudio stopped waiting for. Take the card out, or unplug the reader, \
                 to end it, then connect again.",
                waited_text(*waited)
            ),
        }
    }
}

/// A connection's error `e`, as an exchange's: the stall it stands for when ApduStudio stopped
/// waiting for the reader (`reader::stall`), for this command (asked at `asked`) or an
/// earlier one.
pub fn exchange_error(link: &dyn CardLink, e: Error, asked: Instant) -> ExchangeError {
    match link.stall() {
        Some(s) if e == crate::reader::stall::STALLED => ExchangeError::Stalled {
            waited: s.since.elapsed(),
            earlier: s.since < asked,
        },
        _ => match link.explain(e) {
            Some(words) => ExchangeError::Said(e, words),
            None => ExchangeError::Reader(e),
        },
    }
}

/// A connection's error with its own words for it (`CardLink::explain`), and the service's
/// code: "The phone lost the card. ... then Reconnect (SCARD_W_REMOVED_CARD, 0x80100069)".
pub fn said_text(e: Error, words: &str) -> String {
    // The code ends the last sentence, as in `error_text`'s: its full stop goes.
    let words = words.trim_end().trim_end_matches('.');
    let code = e as u32;
    match error_name(e) {
        ("", _) => format!("{words} (0x{code:08X})"),
        (name, _) => format!("{words} ({name}, 0x{code:08X})"),
    }
}

/// A failed connection to `reader`'s text: the system's own words for it when it has some (a
/// phone's reader says what to do), else the service's.
pub fn connect_error_text(
    system: &dyn crate::reader::CardSystem,
    reader: &str,
    e: Error,
) -> String {
    match system.explain_connect(reader, e) {
        Some(words) => said_text(e, &words),
        None => error_text(e),
    }
}

/// `e`'s text, or the connection's own words for it when it has some.
pub fn link_error_text(link: &dyn CardLink, e: Error) -> String {
    match link.explain(e) {
        Some(words) => said_text(e, &words),
        None => error_text(e),
    }
}

/// How long ApduStudio waited, as the person reads it: "0.6 s", "45 s", "2 min 5 s",
/// "1 h 3 min".
pub fn waited_text(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=9 => format!("{:.1} s", d.as_secs_f64()),
        10..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// What the person or the agent reads of a command ApduStudio stopped waiting for: which
/// reader, which command, and what ends it. `when` says why it stopped waiting: "when the run
/// was stopped".
pub fn stall_note(s: &crate::reader::stall::Stall, when: &str) -> String {
    format!(
        "{reader} hasn't answered {what}, sent {waited} ago: ApduStudio stopped waiting {when}. \
         The reader may still be working on it, or be stuck: taking the card out, or unplugging \
         the reader, ends it.",
        reader = s.reader,
        what = s.what,
        waited = waited_text(s.since.elapsed()),
    )
}

/// What the person or the agent reads of a command ApduStudio stopped waiting for, that the
/// reader answered at last.
pub fn late_note(l: &crate::reader::stall::Late) -> String {
    let answer = match &l.answer {
        Ok(Some(b)) if b.len() >= 2 && l.stall.what.starts_with("the command") => format!(
            "an answer ending with the status word {:02X}{:02X}",
            b[b.len() - 2],
            b[b.len() - 1]
        ),
        Ok(Some(b)) => format!("an answer of {} bytes", b.len()),
        Ok(None) => "done".into(),
        Err(e) => error_text(*e),
    };
    format!(
        "{reader} answered at last {what}, which ApduStudio had stopped waiting for, {after} \
         after it was sent: {answer}. Its answer isn't in the exchanges; the reader is free \
         again.",
        reader = l.stall.reader,
        what = l.stall.what,
        after = waited_text(l.after),
    )
}

/// The protocol a card uses, as the window, the API and agents write it: "T0", "T1", or
/// "undefined" when there is none (a Direct connection) or it can't be read.
pub fn protocol_name(p: Option<crate::reader::Protocol>) -> String {
    p.map_or_else(|| "undefined".into(), |p| format!("{p:?}"))
}

/// What a connection is, as the window, its log and agents say it: "Connected to R (Shared,
/// protocol T1)".
pub fn connection_text(reader: &str, share: crate::reader::Share, protocol: &str) -> String {
    format!(
        "Connected to {reader} ({}, protocol {protocol})",
        share.label()
    )
}

/// An answer and its times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    pub reply: Vec<u8>,
    /// How long the card took: the reader's own measure when it gives one (a phone's, without
    /// the network; zero when the phone answered alone), else the PC's clock, the reader's time
    /// included.
    pub took: Duration,
    /// Through a reader that measures, the PC's clock: the whole way there and back, the
    /// network included. None through a PC/SC reader, whose time is `took`.
    pub round_trip: Option<Duration>,
}

/// Sends an APDU with SCardTransmit. Returns the answer and how long the card took, with the
/// round trip when the reader measured the card's time itself (phone link §6, `us`).
pub fn transmit_timed(
    link: &mut dyn CardLink,
    apdu: &[u8],
    response_buffer: usize,
) -> Result<Timed, ExchangeError> {
    if link.direct() {
        return Err(ExchangeError::Direct);
    }
    let t = Instant::now();
    match link.transmit(apdu, response_buffer + 2) {
        Ok(reply) => {
            let elapsed = t.elapsed();
            Ok(match link.measured() {
                Some(took) => Timed {
                    reply,
                    took,
                    round_trip: Some(elapsed),
                },
                None => Timed {
                    reply,
                    took: elapsed,
                    round_trip: None,
                },
            })
        }
        Err(e) => Err(exchange_error(link, e, t)),
    }
}

/// One command sent to the card and its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub sent: Vec<u8>,
    pub reply: Vec<u8>,
    /// How long the card took (`Timed::took`).
    pub took: Duration,
    /// The round trip, through a reader that measures (`Timed::round_trip`).
    pub round_trip: Option<Duration>,
}

/// Most commands sent for one when following 61xx and 6Cxx: a card that keeps asking stops here.
pub const MAX_LEGS: usize = 32;

/// A command and the ones sent after it for 61xx and 6Cxx.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Followed {
    /// Every command sent, in order (the first is the one asked for).
    pub legs: Vec<Leg>,
    /// The whole answer (every leg's data, then the last status word) and the total time, or
    /// why the last command failed.
    pub answer: Result<(Vec<u8>, Duration), ExchangeError>,
}

impl Followed {
    /// The legs' round trips together, through a reader that measures the card's time; None
    /// through a PC/SC reader, or with no answer.
    pub fn round_trip(&self) -> Option<Duration> {
        self.legs
            .iter()
            .filter_map(|l| l.round_trip)
            .reduce(Duration::saturating_add)
    }
}

/// The class of a GET RESPONSE that follows a command of class `cla` (ISO/IEC 7816-4): the same
/// logical channel, without secure messaging or chaining. A proprietary class gets 00, as GET
/// RESPONSE is an interindustry command.
pub fn get_response_class(cla: u8) -> u8 {
    match cla {
        0x00..=0x1F => cla & 0x03,
        0x40..=0x7F => 0x40 | (cla & 0x0F),
        _ => 0x00,
    }
}

/// The command `apdu` again with Le = `le` (for 6Cxx): only a short command that expects data
/// or has none (cases 1, 2 and 4); None otherwise.
pub fn with_le(apdu: &[u8], le: u8) -> Option<Vec<u8>> {
    let c = crate::iso::parse_command(apdu)?;
    if c.extended || (c.lc.is_some() && c.le.is_none()) {
        return None;
    }
    let mut out = apdu.to_vec();
    if c.le.is_some() {
        *out.last_mut()? = le;
    } else {
        out.push(le);
    }
    Some(out)
}

/// Sends `apdu`; with `follow`, then sends GET RESPONSE while the card answers 61xx, and the
/// command again with the right Le when it answers 6Cxx (ISO/IEC 7816-3 and 7816-4), up to
/// `MAX_LEGS` commands and `response_buffer` bytes of data.
pub fn transmit_following(
    link: &mut dyn CardLink,
    apdu: &[u8],
    response_buffer: usize,
    follow: bool,
) -> Followed {
    let mut legs = Vec::new();
    let mut data = Vec::new();
    let mut total = Duration::ZERO;
    let mut sent = apdu.to_vec();
    loop {
        let Timed {
            reply,
            took,
            round_trip,
        } = match transmit_timed(link, &sent, response_buffer) {
            Ok(x) => x,
            Err(e) => {
                return Followed {
                    legs,
                    answer: Err(e),
                }
            }
        };
        total = total.saturating_add(took);
        let (body, sw) = match reply.split_last_chunk::<2>() {
            Some((b, sw)) => (b.to_vec(), Some(*sw)),
            None => (reply.clone(), None),
        };
        legs.push(Leg {
            sent: sent.clone(),
            reply,
            took,
            round_trip,
        });
        data.extend_from_slice(&body);
        let room = legs.len() < MAX_LEGS && data.len() <= response_buffer;
        let next = match sw {
            Some([0x61, n]) if follow && room => Some(vec![
                get_response_class(apdu.first().copied().unwrap_or(0)),
                0xC0,
                0x00,
                0x00,
                n,
            ]),
            // A card that asks again for the Le just sent would be asked forever: no.
            Some([0x6C, n]) if follow && room && body.is_empty() => {
                with_le(&sent, n).filter(|again| *again != sent)
            }
            _ => None,
        };
        match next {
            Some(cmd) => sent = cmd,
            None => {
                if let Some(sw) = sw {
                    data.extend_from_slice(&sw);
                }
                return Followed {
                    legs,
                    answer: Ok((data, total)),
                };
            }
        }
    }
}

/// SCARD_CTL_CODE(n), the SCardControl code of function `n`, as one system builds it:
/// `0x00310000 | n << 2` on Windows (winscard), `0x42000000 + n` with pcsc-lite (Linux, macOS).
pub const fn ctl_code_for(windows: bool, n: u32) -> u32 {
    if windows {
        0x0031_0000 | (n << 2)
    } else {
        0x4200_0000 + n
    }
}

/// SCARD_CTL_CODE(n) on the system ApduStudio was built for.
pub const fn ctl_code(n: u32) -> u32 {
    ctl_code_for(cfg!(windows), n)
}

/// CM_IOCTL_GET_FEATURE_REQUEST, SCARD_CTL_CODE(3400) (PC/SC part 10): the reader lists the
/// features it supports, each with the control code that runs it.
pub const IOCTL_GET_FEATURE_REQUEST: u32 = ctl_code(3400);
/// PC/SC part 10 feature tag of the CCID escape command (FEATURE_CCID_ESC_COMMAND).
pub const FEATURE_CCID_ESC_COMMAND: u8 = 0x13;
/// The CCID escape code when the reader doesn't list FEATURE_CCID_ESC_COMMAND: on Windows,
/// IOCTL_CCID_ESCAPE, SCARD_CTL_CODE(3500) (0x3136B0), from Windows' CCID driver; with
/// pcsc-lite, IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE, SCARD_CTL_CODE(1), from its CCID driver.
pub const IOCTL_CCID_ESCAPE: u32 = if cfg!(windows) {
    ctl_code(3500)
} else {
    ctl_code(1)
};

/// Where the CCID escape code came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeCode {
    /// The reader listed FEATURE_CCID_ESC_COMMAND with this code.
    Reported(u32),
    /// The reader listed no such feature: the system's default, IOCTL_CCID_ESCAPE.
    Default(u32),
}

impl EscapeCode {
    pub fn code(self) -> u32 {
        match self {
            EscapeCode::Reported(c) | EscapeCode::Default(c) => c,
        }
    }

    /// One line for the exchanges: which code and why.
    pub fn describe(self) -> String {
        match self {
            EscapeCode::Reported(c) => format!(
                "CCID escape: control code 0x{c:08X}, the reader's FEATURE_CCID_ESC_COMMAND (PC/SC part 10)"
            ),
            EscapeCode::Default(c) => format!(
                "CCID escape: control code 0x{c:08X}, {} (the reader lists no FEATURE_CCID_ESC_COMMAND)",
                if cfg!(windows) {
                    "IOCTL_CCID_ESCAPE, Windows' code"
                } else {
                    "IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE, the code of pcsc-lite's CCID driver"
                }
            ),
        }
    }
}

/// The features of a GET_FEATURE_REQUEST reply: tag and control code, from its TLV list
/// (tag, length 4, code big-endian). Stops at the first malformed entry.
pub fn features(reply: &[u8]) -> Vec<(u8, u32)> {
    let mut out = Vec::new();
    let mut rest = reply;
    while let [tag, 4, a, b, c, d, tail @ ..] = rest {
        out.push((*tag, u32::from_be_bytes([*a, *b, *c, *d])));
        rest = tail;
    }
    out
}

/// The code to send a CCID escape command with: the one the reader lists for
/// FEATURE_CCID_ESC_COMMAND, or else the system's default.
pub fn escape_code(link: &mut dyn CardLink) -> EscapeCode {
    link.control(IOCTL_GET_FEATURE_REQUEST, &[], 256)
        .ok()
        .and_then(|r| {
            features(&r)
                .into_iter()
                .find(|(tag, _)| *tag == FEATURE_CCID_ESC_COMMAND)
        })
        .map(|(_, c)| EscapeCode::Reported(c))
        .unwrap_or(EscapeCode::Default(IOCTL_CCID_ESCAPE))
}

/// What to check when the reader refuses an escape command.
pub const ESCAPE_HINT: &str = if cfg!(windows) {
    "Windows' own CCID driver accepts escape commands only for readers whose EscapeCommandEnable value (a DWORD), in the reader's WUDFUsbccidDriver registry key, is non-zero; a reader maker's driver may have its own setting."
} else if cfg!(target_os = "macos") {
    "Apple's own CCID driver accepts only the few escape commands it lets through by itself, and can't be set to accept others; a reader maker's driver may have its own setting."
} else {
    "pcsc-lite's CCID driver accepts escape commands only when ifdDriverOptions in its Info.plist has DRIVER_OPTION_CCID_EXCHANGE_AUTHORIZED (0x0001); a reader maker's driver may have its own setting."
};
/// Most readers listed. The reader states are read in batches (`reader::STATUS_BATCH`), so
/// this only bounds the list.
pub const MAX_READERS: usize = 64;

/// The PC/SC name of an error: "SCARD_E_TIMEOUT".
pub(crate) fn error_code(e: Error) -> &'static str {
    error_name(e).0
}

/// The PC/SC name of an error and what it means, in a few words.
fn error_name(e: Error) -> (&'static str, &'static str) {
    use Error::*;
    match e {
        Cancelled => ("SCARD_E_CANCELLED", "Cancelled before the end"),
        CantDispose => (
            "SCARD_E_CANT_DISPOSE",
            "The reader can't do that with the card (power down, reset, eject)",
        ),
        CardUnsupported => ("SCARD_E_CARD_UNSUPPORTED", "This card isn't supported"),
        DuplicateReader => ("SCARD_E_DUPLICATE_READER", "Two readers have the same name"),
        InsufficientBuffer => (
            "SCARD_E_INSUFFICIENT_BUFFER",
            "The answer is longer than the buffer kept for it (see --response-buffer)",
        ),
        InvalidAtr => ("SCARD_E_INVALID_ATR", "The ATR given isn't valid"),
        InvalidHandle => (
            "SCARD_E_INVALID_HANDLE",
            "The connection is no longer valid: connect again",
        ),
        InvalidParameter => (
            "SCARD_E_INVALID_PARAMETER",
            "The service refused a parameter of the call",
        ),
        InvalidTarget => (
            "SCARD_E_INVALID_TARGET",
            "The service's start-up settings are missing or wrong",
        ),
        InvalidValue => (
            "SCARD_E_INVALID_VALUE",
            "The service refused a value given to the call",
        ),
        NotReady => ("SCARD_E_NOT_READY", "The reader or the card isn't ready"),
        NotTransacted => ("SCARD_E_NOT_TRANSACTED", "No transaction was open"),
        NoMemory => ("SCARD_E_NO_MEMORY", "The service ran out of memory"),
        NoService => ("SCARD_E_NO_SERVICE", "The smart card service isn't running"),
        NoSmartcard => ("SCARD_E_NO_SMARTCARD", "The reader has no card"),
        PciTooSmall => (
            "SCARD_E_PCI_TOO_SMALL",
            "The protocol information buffer is too small",
        ),
        ProtoMismatch => (
            "SCARD_E_PROTO_MISMATCH",
            "The card doesn't use the protocol asked for",
        ),
        ReaderUnavailable => (
            "SCARD_E_READER_UNAVAILABLE",
            "The reader can't be used right now",
        ),
        ReaderUnsupported => (
            "SCARD_E_READER_UNSUPPORTED",
            "The service doesn't support this reader's driver",
        ),
        ServiceStopped => ("SCARD_E_SERVICE_STOPPED", "The smart card service stopped"),
        SharingViolation => (
            "SCARD_E_SHARING_VIOLATION",
            "Another program holds the card: close it, or connect in shared mode",
        ),
        SystemCancelled => (
            "SCARD_E_SYSTEM_CANCELLED",
            "The system cancelled the action (logging off or shutting down)",
        ),
        Timeout => ("SCARD_E_TIMEOUT", "The time allowed ran out"),
        UnknownCard => ("SCARD_E_UNKNOWN_CARD", "The service doesn't know this card"),
        UnknownReader => ("SCARD_E_UNKNOWN_READER", "No reader has this name"),
        CommError => (
            "SCARD_F_COMM_ERROR",
            "Talking to the service or the reader failed",
        ),
        InternalError => (
            "SCARD_F_INTERNAL_ERROR",
            "The service failed one of its own checks",
        ),
        UnknownError => (
            "SCARD_F_UNKNOWN_ERROR",
            "The service failed and doesn't say why, or gave a code ApduStudio doesn't know (a Windows error, say)",
        ),
        WaitedTooLong => (
            "SCARD_F_WAITED_TOO_LONG",
            "One of the service's own timers ran out",
        ),
        Shutdown => ("SCARD_P_SHUTDOWN", "The service is shutting down"),
        // pcsc has this one on Windows only.
        #[cfg(windows)]
        Unexpected => (
            "SCARD_E_UNEXPECTED",
            "The service met something it didn't expect",
        ),
        CommDataLost => (
            "SCARD_E_COMM_DATA_LOST",
            "Data was lost on the way to or from the card",
        ),
        ServerTooBusy => ("SCARD_E_SERVER_TOO_BUSY", "The service is too busy"),
        RemovedCard => ("SCARD_W_REMOVED_CARD", "The card was taken out"),
        ResetCard => (
            "SCARD_W_RESET_CARD",
            "The card was reset since the connection opened",
        ),
        UnpoweredCard => ("SCARD_W_UNPOWERED_CARD", "The card has no power"),
        UnresponsiveCard => (
            "SCARD_W_UNRESPONSIVE_CARD",
            "The card doesn't answer its reset",
        ),
        UnsupportedCard => (
            "SCARD_W_UNSUPPORTED_CARD",
            "The reader can't talk to this card (its ATR)",
        ),
        NoReadersAvailable => ("SCARD_E_NO_READERS_AVAILABLE", "No reader is connected"),
        UnsupportedFeature => (
            "SCARD_E_UNSUPPORTED_FEATURE",
            "The reader or its driver doesn't support this",
        ),
        _ => ("", "The smart card service returned an error"),
    }
}

/// What a connection's call or a connection gives while its reader hasn't answered a command
/// ApduStudio stopped waiting for (`reader::stall::STALLED`).
pub const STALLED_TEXT: &str = "The reader is still busy with a command it hasn't answered, \
    that ApduStudio stopped waiting for: take the card out, or unplug the reader, to end it";

/// An error of the smart card service as the person reads it: "The reader has no card
/// (SCARD_E_NO_SMARTCARD, 0x8010000C)".
pub fn error_text(e: Error) -> String {
    if e == crate::reader::stall::STALLED {
        // ApduStudio never calls SCardCancel, so the service never gives SCARD_E_CANCELLED:
        // the code stands for ApduStudio's own stop (`reader::stall`), and isn't shown.
        return STALLED_TEXT.into();
    }
    let code = e as u32;
    match error_name(e) {
        ("", text) => format!("{text} (0x{code:08X})"),
        (name, text) => format!("{text} ({name}, 0x{code:08X})"),
    }
}

/// Card State text (SCardStatus).
pub fn status_text(s: Status) -> &'static str {
    if s.contains(Status::SPECIFIC) {
        "A card is in, powered, with its protocol chosen."
    } else if s.contains(Status::NEGOTIABLE) {
        "A card is in and reset; its protocol isn't chosen yet."
    } else if s.contains(Status::POWERED) {
        "A card is in and powered; its mode isn't known."
    } else if s.contains(Status::SWALLOWED) {
        "A card is in place, without power."
    } else if s.contains(Status::PRESENT) {
        "A card is in."
    } else {
        "The reader has no card."
    }
}

/// The SCARD_* names of a card status (SCardStatus), e.g. "SCARD_PRESENT | SCARD_SPECIFIC".
pub fn status_names(s: Status) -> String {
    let names: Vec<&str> = [
        (Status::ABSENT, "SCARD_ABSENT"),
        (Status::PRESENT, "SCARD_PRESENT"),
        (Status::SWALLOWED, "SCARD_SWALLOWED"),
        (Status::POWERED, "SCARD_POWERED"),
        (Status::NEGOTIABLE, "SCARD_NEGOTIABLE"),
        (Status::SPECIFIC, "SCARD_SPECIFIC"),
    ]
    .into_iter()
    .filter(|(flag, _)| s.contains(*flag))
    .map(|(_, n)| n)
    .collect();
    if names.is_empty() {
        "SCARD_UNKNOWN".into()
    } else {
        names.join(" | ")
    }
}

/// GET DATA, UID (PC/SC part 3, §3.2.2.1): the reader answers the contactless card's UID.
pub const GET_UID: [u8; 5] = [0xFF, 0xCA, 0x00, 0x00, 0x00];

/// What the answer to `GET_UID` says.
pub fn uid_text(resp: &[u8]) -> String {
    match resp {
        [uid @ .., 0x90, 0x00] if !uid.is_empty() => {
            let hex: Vec<String> = uid.iter().map(|b| format!("{b:02X}")).collect();
            format!(
                "UID ({} bytes, PC/SC part 3 GET DATA): {}",
                uid.len(),
                hex.join(" ")
            )
        }
        [.., 0x6A, 0x81] => "UID: the reader supports GET DATA, not for this card (6A81).".into(),
        [.., 0x6E, 0x00] | [.., 0x68, 0x00] | [.., 0x6D, 0x00] => {
            "UID: the command reached the card, which refused class FF: not a contactless reader implementing PC/SC part 3.".into()
        }
        _ => format!(
            "UID: no UID in the answer ({}).",
            resp.iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>()
        ),
    }
}

/// The flags of a reader's state (SCardGetStatusChange) that are set, each with what it says.
pub fn reader_state_flags(s: State) -> Vec<(&'static str, &'static str)> {
    let pairs: [(State, &str, &str); 11] = [
        (
            State::UNKNOWN,
            "SCARD_STATE_UNKNOWN",
            "the service doesn't know this reader",
        ),
        (
            State::UNAVAILABLE,
            "SCARD_STATE_UNAVAILABLE",
            "its state can't be read",
        ),
        (
            State::IGNORE,
            "SCARD_STATE_IGNORE",
            "the service says to leave it aside",
        ),
        (State::CHANGED, "SCARD_STATE_CHANGED", "its state changed"),
        (State::EMPTY, "SCARD_STATE_EMPTY", "no card"),
        (State::PRESENT, "SCARD_STATE_PRESENT", "a card is in"),
        (
            State::ATRMATCH,
            "SCARD_STATE_ATRMATCH",
            "the card's ATR is one asked for",
        ),
        (
            State::EXCLUSIVE,
            "SCARD_STATE_EXCLUSIVE",
            "another program holds the card alone",
        ),
        (
            State::INUSE,
            "SCARD_STATE_INUSE",
            "other programs use the card; sharing it is possible",
        ),
        (State::MUTE, "SCARD_STATE_MUTE", "the card doesn't answer"),
        (
            State::UNPOWERED,
            "SCARD_STATE_UNPOWERED",
            "the card has no power",
        ),
    ];
    pairs
        .into_iter()
        .filter(|(flag, _, _)| s.contains(*flag))
        .map(|(_, name, text)| (name, text))
        .collect()
}

/// What Readers' state shows in the detail for each reader: its state's value and flags, its
/// card's ATR, and `busy` when it hasn't answered (as plain text the values didn't line up, and
/// a wrapped line read as a new one).
pub fn reader_states_fields(
    states: &[crate::reader::ReaderStatus],
    busy: impl Fn(&str) -> Option<String>,
) -> Vec<Field> {
    states
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let mut f = field(
                Span::None,
                format!("Reader {}", i + 1),
                format!("{}: 0x{:X}", st.name, st.state.bits()),
                "",
            );
            f.children = reader_state_flags(st.state)
                .into_iter()
                .map(|(name, text)| field(Span::None, name, text, ""))
                .collect();
            if !st.atr.is_empty() {
                let atr = crate::scenario::hex_spaced(&st.atr);
                f.children.push(field(
                    Span::None,
                    "ATR",
                    format!("{atr}: decoded below"),
                    "",
                ));
            }
            if let Some(b) = busy(&st.name) {
                f.children.push(field(Span::None, "Busy", b, ""));
            }
            f
        })
        .collect()
}

/// What Card state shows in the detail (SCardStatus): the card's state in words, its status's
/// value and flags, its protocol and its ATR, which is decoded below it.
pub fn card_state_fields(s: Status, protocol: &str, atr: &[u8]) -> Vec<Field> {
    let mut fields = vec![
        field(Span::None, "State", status_text(s), ""),
        field(
            Span::None,
            "Status",
            format!("0x{:X}: {}", s.bits(), status_names(s)),
            "",
        ),
        field(Span::None, "Protocol", protocol, ""),
    ];
    // SCardStatus gives the ATR too: named here, so that Save and Find hold it.
    if !atr.is_empty() {
        let atr = crate::scenario::hex_spaced(atr);
        fields.push(field(
            Span::None,
            "ATR",
            format!("{atr}: decoded below"),
            "",
        ));
    }
    fields
}

// ----------------------------------------------------------------- reader info

/// How an attribute's bytes read (PC/SC part 3, SCardGetAttrib).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrKind {
    /// Text, possibly ending with NUL bytes (UTF-16 from some Windows drivers).
    Text,
    /// A DWORD 0xMMmmbbbb: major, minor and build (SCARD_ATTR_VENDOR_IFD_VERSION).
    Version,
    /// A DWORD whose high word is the reader's connection (SCARD_ATTR_CHANNEL_ID).
    Channel,
    /// A DWORD of protocol bits: 1 is T=0, 2 is T=1.
    Protocols,
    /// A DWORD in kHz.
    KHz,
    /// A DWORD in bit/s.
    Bps,
    /// A DWORD.
    Number,
}

/// The standard attributes Reader info asks for, in the order shown. A driver gives the ones it
/// has; the others are left out.
pub const READER_ATTRIBUTES: &[(Attribute, &str, AttrKind)] = &[
    (Attribute::VendorName, "Vendor", AttrKind::Text),
    (Attribute::VendorIfdType, "Model", AttrKind::Text),
    (Attribute::VendorIfdVersion, "Version", AttrKind::Version),
    (
        Attribute::VendorIfdSerialNo,
        "Serial number",
        AttrKind::Text,
    ),
    (Attribute::DeviceFriendlyName, "Name", AttrKind::Text),
    (Attribute::ChannelId, "Connection", AttrKind::Channel),
    (
        Attribute::AsyncProtocolTypes,
        "Protocols",
        AttrKind::Protocols,
    ),
    (Attribute::DefaultClk, "Default clock", AttrKind::KHz),
    (Attribute::MaxClk, "Maximum clock", AttrKind::KHz),
    (
        Attribute::DefaultDataRate,
        "Default data rate",
        AttrKind::Bps,
    ),
    (Attribute::MaxDataRate, "Maximum data rate", AttrKind::Bps),
    (Attribute::MaxIfsd, "Maximum IFSD", AttrKind::Number),
];

/// The features PC/SC part 10 defines, by tag, for GET_FEATURE_REQUEST's list.
pub const PART10_FEATURES: &[(u8, &str)] = &[
    (0x01, "VERIFY_PIN_START"),
    (0x02, "VERIFY_PIN_FINISH"),
    (0x03, "MODIFY_PIN_START"),
    (0x04, "MODIFY_PIN_FINISH"),
    (0x05, "GET_KEY_PRESSED"),
    (0x06, "VERIFY_PIN_DIRECT"),
    (0x07, "MODIFY_PIN_DIRECT"),
    (0x08, "MCT_READER_DIRECT"),
    (0x09, "MCT_UNIVERSAL"),
    (0x0A, "IFD_PIN_PROPERTIES"),
    (0x0B, "ABORT"),
    (0x0C, "SET_SPE_MESSAGE"),
    (0x0D, "VERIFY_PIN_DIRECT_APP_ID"),
    (0x0E, "MODIFY_PIN_DIRECT_APP_ID"),
    (0x0F, "WRITE_DISPLAY"),
    (0x10, "GET_KEY"),
    (0x11, "IFD_DISPLAY_PROPERTIES"),
    (0x12, "GET_TLV_PROPERTIES"),
    (0x13, "CCID_ESC_COMMAND"),
    (0x20, "EXECUTE_PACE"),
];

/// The first four bytes as a little-endian DWORD (pcsc-lite gives 8 on 64-bit Linux).
fn dword(b: &[u8]) -> Option<u32> {
    match b {
        [a, b, c, d, ..] => Some(u32::from_le_bytes([*a, *b, *c, *d])),
        _ => None,
    }
}

/// An attribute's value as text, or None when the driver gave nothing readable.
pub fn attribute_text(kind: AttrKind, b: &[u8]) -> Option<String> {
    let text = match kind {
        AttrKind::Text => {
            let utf16 = b.len() >= 4 && b.get(1) == Some(&0) && b.get(3) == Some(&0);
            let s = if utf16 {
                let units: Vec<u16> = b
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                String::from_utf16_lossy(&units)
            } else {
                String::from_utf8_lossy(b).into_owned()
            };
            s.trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string()
        }
        AttrKind::Version => {
            // 0 is what drivers that don't know the version give.
            let v = dword(b).filter(|v| *v != 0)?;
            format!(
                "{}.{}.{} (0x{v:08X})",
                v >> 24,
                (v >> 16) & 0xFF,
                v & 0xFFFF
            )
        }
        AttrKind::Channel => {
            let v = dword(b)?;
            let kind = match v >> 16 {
                0x01 => "serial port",
                0x02 => "parallel port",
                0x04 => "PS/2 keyboard port",
                0x08 => "SCSI",
                0x10 => "IDE",
                0x20 => "USB",
                _ => "other",
            };
            format!("{kind} (0x{v:08X})")
        }
        AttrKind::Protocols => {
            let v = dword(b)?;
            let mut p = Vec::new();
            if v & 1 != 0 {
                p.push("T=0");
            }
            if v & 2 != 0 {
                p.push("T=1");
            }
            if p.is_empty() {
                format!("0x{v:08X}")
            } else {
                p.join(", ")
            }
        }
        AttrKind::KHz => format!("{} kHz", dword(b)?),
        AttrKind::Bps => format!("{} bit/s", dword(b)?),
        AttrKind::Number => dword(b)?.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// What Reader info found: the attributes the driver gave, and the part 10 features (None when
/// the reader doesn't answer GET_FEATURE_REQUEST).
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderInfo {
    pub attributes: Vec<(&'static str, String)>,
    pub features: Option<Vec<(u8, u32)>>,
    /// The reply's bytes from its first entry that isn't a tag, a length of 4 and a control
    /// code, where the list stops being read: shown as they are.
    pub features_rest: Vec<u8>,
    /// Read through a direct connection opened for it (no connection was open).
    pub opened_for_it: bool,
}

/// Asks the reader for its standard attributes and its PC/SC part 10 features.
pub fn reader_info(link: &mut dyn CardLink) -> ReaderInfo {
    let attributes = READER_ATTRIBUTES
        .iter()
        .filter_map(|(attr, label, kind)| {
            let b = link.attribute(*attr).ok()?;
            Some((*label, attribute_text(*kind, &b)?))
        })
        .collect();
    let (features, features_rest) = match link.control(IOCTL_GET_FEATURE_REQUEST, &[], 256) {
        Ok(r) => {
            let f = features(&r);
            // Each entry read is 6 bytes of the reply, from its start.
            let rest = r[6 * f.len()..].to_vec();
            (Some(f), rest)
        }
        Err(_) => (None, Vec::new()),
    };
    ReaderInfo {
        attributes,
        features,
        features_rest,
        opened_for_it: false,
    }
}

impl ReaderInfo {
    /// The note's line in the exchanges: how much the driver gave.
    pub fn line(&self, reader: &str) -> String {
        let count = |n: usize, one: &str, many: &str| match n {
            0 => format!("no {one}"),
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        let attributes = count(
            self.attributes.len(),
            "standard attribute",
            "standard attributes",
        );
        let features = match &self.features {
            None => "no answer to GET_FEATURE_REQUEST".to_string(),
            Some(f) => count(f.len(), "PC/SC part 10 feature", "PC/SC part 10 features"),
        };
        format!("Reader info, {reader}: {attributes}, {features}.")
    }

    /// The title of its fields in the detail.
    pub fn title(&self) -> &'static str {
        if self.opened_for_it {
            "As the reader's driver gives them (SCardGetAttrib, SCardControl), through a direct \
             connection opened for it"
        } else {
            "As the reader's driver gives them (SCardGetAttrib, SCardControl)"
        }
    }

    /// Its fields in the detail: the attributes (SCardGetAttrib), then the PC/SC part 10
    /// features, each placed in its entry of GET_FEATURE_REQUEST's list (a tag, a length of 4,
    /// the control code), and the reply's rest from an entry that isn't one; the second of the
    /// pair is that reply.
    pub fn fields(&self) -> (Vec<Field>, Vec<u8>) {
        let mut fields = Vec::new();
        if self.attributes.is_empty() {
            fields.push(field(
                Span::None,
                "Attributes",
                "The driver gives none of the standard attributes",
                "PC/SC part 3",
            ));
        }
        for (label, value) in &self.attributes {
            fields.push(field(Span::None, *label, value.clone(), "PC/SC part 3"));
        }
        let mut source = Vec::new();
        let meaning = match &self.features {
            None => "The reader doesn't answer GET_FEATURE_REQUEST".to_string(),
            Some(f) if f.is_empty() => "None".to_string(),
            Some(f) => format!("{} listed by GET_FEATURE_REQUEST", f.len()),
        };
        let mut part10 = field(
            Span::None,
            "PC/SC part 10 features",
            meaning,
            "PC/SC part 10",
        );
        for (tag, code) in self.features.iter().flatten() {
            let at = Span::bytes(source.len(), 6);
            source.push(*tag);
            source.push(4);
            source.extend(code.to_be_bytes());
            let name = PART10_FEATURES
                .iter()
                .find(|(t, _)| t == tag)
                .map(|(_, n)| (*n).to_string())
                .unwrap_or_else(|| format!("Feature 0x{tag:02X}"));
            part10.children.push(field(
                at,
                name,
                format!("Control code 0x{code:08X}"),
                "PC/SC part 10",
            ));
        }
        if !self.features_rest.is_empty() {
            let at = Span::bytes(source.len(), self.features_rest.len());
            source.extend(&self.features_rest);
            part10.children.push(field(
                at,
                "The rest",
                "Shown as it is: from an entry that isn't a tag, a length of 4 and a control code",
                "PC/SC part 10",
            ));
        }
        fields.push(part10);
        (fields, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};
    use crate::reader::{Disp, Proto, Share};

    fn link(f: &FakeSystem) -> Box<dyn CardLink> {
        let mut s = (f.opener())().expect("fake service");
        s.connect("R", Share::Shared, Proto::Any)
            .expect("fake connect")
    }

    #[test]
    fn a_direct_connection_sends_nothing_to_the_card_and_says_why() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer_control(0x0031_36B0, &[0x01], &[0x90, 0x00]);
        let mut s = (f.opener())().expect("fake service");
        let mut l = s.connect("R", Share::Direct, Proto::Any).expect("direct");
        assert!(l.direct());
        let e = transmit_timed(l.as_mut(), &[0x00, 0x84, 0x00, 0x00, 0x08], 256).unwrap_err();
        assert_eq!(e, ExchangeError::Direct);
        assert_eq!(e.to_string(), DIRECT);
        let f2 = transmit_following(l.as_mut(), &[0x00, 0x84, 0x00, 0x00, 0x08], 256, true);
        assert_eq!(f2.answer.unwrap_err(), ExchangeError::Direct);
        assert!(f2.legs.is_empty());
        // The reader still takes its control codes.
        assert_eq!(l.control(0x0031_36B0, &[0x01], 256), Ok(vec![0x90, 0x00]));
        assert!(!f.sent().iter().any(|s| matches!(s, Sent::Transmit(_))));
        // Shared again: the card's commands go.
        l.reconnect(Share::Shared, Proto::Any, Disp::Leave)
            .expect("shared");
        assert!(!l.direct());
        assert!(transmit_timed(l.as_mut(), &[0x00, 0x84, 0x00, 0x00, 0x08], 256).is_ok());
    }

    #[test]
    fn exchange_errors_read_as_the_service_s_texts() {
        assert_eq!(ExchangeError::NoCard.to_string(), NO_CONNECTION);
        assert_eq!(
            ExchangeError::Reader(Error::NoSmartcard).to_string(),
            error_text(Error::NoSmartcard)
        );
    }

    #[test]
    fn control_codes_follow_each_system() {
        // Windows (winscard).
        assert_eq!(ctl_code_for(true, 3500), 0x0031_36B0);
        assert_eq!(ctl_code_for(true, 3400), 0x0031_3520);
        // pcsc-lite (Linux, macOS).
        assert_eq!(ctl_code_for(false, 1), 0x4200_0001);
        assert_eq!(ctl_code_for(false, 3400), 0x4200_0D48);
        // What this build uses.
        if cfg!(windows) {
            assert_eq!(IOCTL_CCID_ESCAPE, 0x0031_36B0);
        } else {
            assert_eq!(IOCTL_CCID_ESCAPE, 0x4200_0001);
        }
    }

    #[test]
    fn features_are_read_from_their_tlv_list() {
        let reply = [
            0x06, 4, 0x42, 0x33, 0x00, 0x06, // FEATURE_VERIFY_PIN_DIRECT
            0x13, 4, 0x42, 0x00, 0x00, 0x01, // FEATURE_CCID_ESC_COMMAND
        ];
        assert_eq!(
            features(&reply),
            vec![(0x06, 0x4233_0006), (0x13, 0x4200_0001)]
        );
        // A wrong length or a cut entry ends the list there.
        assert_eq!(features(&[0x13, 2, 0x00, 0x01]), vec![]);
        assert_eq!(
            features(&[0x06, 4, 0, 0, 0, 6, 0x13, 4, 0x42]),
            vec![(0x06, 6)]
        );
        assert_eq!(features(&[]), vec![]);
    }

    #[test]
    fn the_escape_code_is_the_readers_when_it_lists_one() {
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.answer_control(
            IOCTL_GET_FEATURE_REQUEST,
            &[],
            &[0x13, 4, 0x12, 0x34, 0x56, 0x78],
        );
        let mut l = link(&f);
        assert_eq!(escape_code(l.as_mut()), EscapeCode::Reported(0x1234_5678));
    }

    #[test]
    fn without_the_feature_the_escape_code_is_the_systems() {
        // The reader refuses GET_FEATURE_REQUEST.
        let f = FakeSystem::with_card("R", &[0x3B]);
        let mut l = link(&f);
        assert_eq!(
            escape_code(l.as_mut()),
            EscapeCode::Default(IOCTL_CCID_ESCAPE)
        );
        // It answers, without FEATURE_CCID_ESC_COMMAND.
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.answer_control(IOCTL_GET_FEATURE_REQUEST, &[], &[0x06, 4, 0, 0, 0, 6]);
        let mut l = link(&f);
        assert_eq!(
            escape_code(l.as_mut()),
            EscapeCode::Default(IOCTL_CCID_ESCAPE)
        );
    }

    #[test]
    fn attributes_read_as_text_versions_and_numbers() {
        use AttrKind::*;
        assert_eq!(attribute_text(Text, b"Identiv\0\0"), Some("Identiv".into()));
        // UTF-16 from a Windows driver.
        let utf16: Vec<u8> = "uTrust\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(attribute_text(Text, &utf16), Some("uTrust".into()));
        assert_eq!(attribute_text(Text, b"\0\0"), None);
        assert_eq!(
            attribute_text(Version, &0x0200_0005u32.to_le_bytes()),
            Some("2.0.5 (0x02000005)".into())
        );
        assert_eq!(
            attribute_text(Channel, &0x0020_0000u32.to_le_bytes()),
            Some("USB (0x00200000)".into())
        );
        assert_eq!(
            attribute_text(Protocols, &[3, 0, 0, 0]),
            Some("T=0, T=1".into())
        );
        // pcsc-lite's 8-byte DWORD on 64-bit Linux.
        assert_eq!(
            attribute_text(KHz, &[0xA0, 0x0F, 0, 0, 0, 0, 0, 0]),
            Some("4000 kHz".into())
        );
        assert_eq!(
            attribute_text(Number, &[1, 2]),
            None,
            "too short for a DWORD"
        );
    }

    #[test]
    fn reader_info_lists_what_the_driver_gives_and_the_part_10_features() {
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.attribute(Attribute::VendorName, b"ACME\0")
            .attribute(Attribute::VendorIfdVersion, &0x0102_0003u32.to_le_bytes())
            .answer_control(
                IOCTL_GET_FEATURE_REQUEST,
                &[],
                &[
                    0x06, 4, 0x42, 0x33, 0x00, 0x06, 0x13, 4, 0x42, 0x00, 0x00, 0x01,
                ],
            );
        let mut l = link(&f);
        let info = reader_info(l.as_mut());
        assert_eq!(
            info.attributes,
            vec![
                ("Vendor", "ACME".into()),
                ("Version", "1.2.3 (0x01020003)".into())
            ]
        );
        assert_eq!(
            info.line("R"),
            "Reader info, R: 2 standard attributes, 2 PC/SC part 10 features."
        );
        // The features, each placed in its entry of the reader's list.
        let (fields, source) = info.fields();
        assert_eq!(
            source,
            [0x06, 4, 0x42, 0x33, 0x00, 0x06, 0x13, 4, 0x42, 0x00, 0x00, 0x01]
        );
        let t = crate::decode::to_text(&fields, &source);
        let flat: Vec<String> = t
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            flat,
            [
                "Vendor ACME [PC/SC part 3]",
                "Version 1.2.3 (0x01020003) [PC/SC part 3]",
                "PC/SC part 10 features 2 listed by GET_FEATURE_REQUEST [PC/SC part 10]",
                "06 04 42 33 00 06 VERIFY_PIN_DIRECT Control code 0x42330006 [PC/SC part 10]",
                "13 04 42 00 00 01 CCID_ESC_COMMAND Control code 0x42000001 [PC/SC part 10]",
            ]
        );
        // A driver that gives nothing, and a reader without GET_FEATURE_REQUEST.
        let bare = FakeSystem::with_card("R", &[0x3B]);
        let mut l = link(&bare);
        let info = reader_info(l.as_mut());
        assert_eq!(
            info.line("R"),
            "Reader info, R: no standard attribute, no answer to GET_FEATURE_REQUEST."
        );
        let (fields, source) = info.fields();
        let t = crate::decode::to_text(&fields, &source);
        assert!(t.contains("gives none of the standard attributes"), "{t}");
        assert!(t.contains("doesn't answer GET_FEATURE_REQUEST"), "{t}");
        // A list that goes wrong after its first entry: the rest shown as it is.
        let odd = FakeSystem::with_card("R", &[0x3B]);
        odd.answer_control(
            IOCTL_GET_FEATURE_REQUEST,
            &[],
            &[0x06, 4, 0x42, 0x33, 0x00, 0x06, 0x13, 2, 0x42, 0x00],
        );
        let mut l = link(&odd);
        let info = reader_info(l.as_mut());
        assert_eq!(
            info.line("R"),
            "Reader info, R: no standard attribute, 1 PC/SC part 10 feature."
        );
        let (fields, source) = info.fields();
        assert_eq!(
            source,
            [0x06, 4, 0x42, 0x33, 0x00, 0x06, 0x13, 2, 0x42, 0x00]
        );
        let t = crate::decode::to_text(&fields, &source);
        let flat: Vec<String> = t
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            flat[flat.len() - 1],
            "13 02 42 00 The rest Shown as it is: from an entry that isn't a tag, a length of 4 \
             and a control code [PC/SC part 10]"
        );
    }

    #[test]
    fn a_zero_version_is_left_out_and_uids_are_read() {
        assert_eq!(attribute_text(AttrKind::Version, &[0, 0, 0, 0]), None);
        assert_eq!(
            uid_text(&[0x04, 0xA2, 0x3B, 0x1C, 0x90, 0x00]),
            "UID (4 bytes, PC/SC part 3 GET DATA): 04 A2 3B 1C"
        );
        assert!(uid_text(&[0x6E, 0x00]).contains("refused class FF"));
        assert!(uid_text(&[0x6A, 0x81]).contains("not for this card"));
        assert_eq!(
            status_names(Status::PRESENT | Status::SPECIFIC),
            "SCARD_PRESENT | SCARD_SPECIFIC"
        );
        assert_eq!(
            reader_state_flags(State::PRESENT | State::UNPOWERED),
            [
                ("SCARD_STATE_PRESENT", "a card is in"),
                ("SCARD_STATE_UNPOWERED", "the card has no power")
            ]
        );
    }

    /// Errors name their PC/SC constant and code, so they can be looked up.
    #[test]
    fn errors_name_their_pc_sc_constant_and_code() {
        assert_eq!(
            error_text(Error::NoSmartcard),
            "The reader has no card (SCARD_E_NO_SMARTCARD, 0x8010000C)"
        );
        assert_eq!(
            error_text(Error::NoService),
            "The smart card service isn't running (SCARD_E_NO_SERVICE, 0x8010001D)"
        );
        assert_eq!(
            error_text(Error::WrongChv),
            "The smart card service returned an error (0x8010006B)"
        );
        assert_eq!(
            status_text(Status::SWALLOWED),
            "A card is in place, without power."
        );
    }

    fn sent_apdus(f: &FakeSystem) -> Vec<Vec<u8>> {
        f.sent()
            .into_iter()
            .filter_map(|s| match s {
                crate::reader::fake::Sent::Transmit(a) => Some(a),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn get_response_follows_61xx_and_the_data_is_put_together() {
        let f = FakeSystem::with_card("R", &[0x3B]);
        let select = [0x01, 0xA4, 0x04, 0x00, 0x02, 0x3F, 0x00];
        f.answer(&select, &[0x61, 0x04]);
        // Logical channel 1 is kept in GET RESPONSE's class.
        f.answer(&[0x01, 0xC0, 0x00, 0x00, 0x04], &[0x6F, 0x02, 0x61, 0x02]);
        f.answer(&[0x01, 0xC0, 0x00, 0x00, 0x02], &[0x84, 0x00, 0x90, 0x00]);
        let mut l = link(&f);
        let r = transmit_following(l.as_mut(), &select, 256, true);
        assert_eq!(r.legs.len(), 3);
        let (answer, _) = r.answer.expect("answer");
        assert_eq!(answer, vec![0x6F, 0x02, 0x84, 0x00, 0x90, 0x00]);
        // Without following, only the command is sent.
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.answer(&select, &[0x61, 0x04]);
        let mut l = link(&f);
        let r = transmit_following(l.as_mut(), &select, 256, false);
        assert_eq!(r.answer.expect("answer").0, vec![0x61, 0x04]);
        assert_eq!(sent_apdus(&f), vec![select.to_vec()]);
    }

    #[test]
    fn a_wrong_le_is_corrected_after_6cxx() {
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x00], &[0x6C, 0x03]);
        f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x03], &[1, 2, 3, 0x90, 0x00]);
        let mut l = link(&f);
        let r = transmit_following(l.as_mut(), &[0x00, 0xB0, 0x00, 0x00, 0x00], 256, true);
        assert_eq!(r.answer.expect("answer").0, vec![1, 2, 3, 0x90, 0x00]);
        assert_eq!(r.legs.len(), 2);
        // A card that asks again for the Le it got: asked once, its answer stays.
        f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x05], &[0x6C, 0x05]);
        let r = transmit_following(l.as_mut(), &[0x00, 0xB0, 0x00, 0x00, 0x05], 256, true);
        assert_eq!(r.answer.expect("answer").0, vec![0x6C, 0x05]);
        assert_eq!(r.legs.len(), 1);
        // Case 3 (no Le): 6Cxx can't be followed, the answer stays.
        assert_eq!(with_le(&[0x00, 0xD6, 0x00, 0x00, 0x01, 0xAA], 2), None);
        assert_eq!(
            with_le(&[0x00, 0x84, 0x00, 0x00], 8),
            Some(vec![0, 0x84, 0, 0, 8])
        );
        assert_eq!(
            with_le(&[0x00, 0x84, 0x00, 0x00, 0x00, 0x00, 0x08], 8),
            None
        );
    }

    #[test]
    fn a_card_that_keeps_asking_stops_after_max_legs() {
        let f = FakeSystem::with_card("R", &[0x3B]);
        f.answer(&[0x00, 0xCA, 0x00, 0x66, 0x00], &[0x61, 0x10]);
        f.answer(&[0x00, 0xC0, 0x00, 0x00, 0x10], &[0xAA, 0x61, 0x10]);
        let mut l = link(&f);
        let r = transmit_following(l.as_mut(), &[0x00, 0xCA, 0x00, 0x66, 0x00], 256, true);
        assert_eq!(r.legs.len(), MAX_LEGS);
        let (answer, _) = r.answer.expect("answer");
        assert!(
            answer.ends_with(&[0x61, 0x10]),
            "the last SW stays: {answer:02X?}"
        );
        assert_eq!(answer.len(), MAX_LEGS - 1 + 2);
    }

    #[test]
    fn get_response_classes() {
        assert_eq!(get_response_class(0x00), 0x00);
        assert_eq!(get_response_class(0x0C), 0x00, "secure messaging dropped");
        assert_eq!(
            get_response_class(0x13),
            0x03,
            "chaining dropped, channel kept"
        );
        assert_eq!(
            get_response_class(0x65),
            0x45,
            "further class: SM dropped, channel kept"
        );
        assert_eq!(get_response_class(0x80), 0x00, "proprietary");
        assert_eq!(get_response_class(0x94), 0x00, "proprietary");
    }
}
