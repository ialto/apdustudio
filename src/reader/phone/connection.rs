// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The PC's end of a phone's connection (`docs/phone-link.md`, §5.3): what it sends, and when it
//! closes, given what the phone sends and the time.
//!
//! - The phone's first message comes whole within one deadline of the handshake's end, which
//!   what arrives doesn't move (§3.1): a peer that sends a byte now and then is closed when it
//!   passes, as one that sends nothing. The PC sends nothing before that message.
//! - The versions are judged first (§7), from `type` and `versions` alone, whatever else the
//!   message holds; then the message, then the phone, by the key this connection
//!   authenticated, whatever the handshake decided (§3.3, §3.4): a phone forgotten since its
//!   handshake, or let through only because a pairing was open, isn't taken for a paired one.
//! - A paired phone's `hello` gets the PC's, and the link begins; its first message on the link
//!   is `reader` (§5.3).
//! - On the link, the connection keeps the phone's reader and card as it reports them, and how
//!   each activation ended (§8.2); it sends one request at a time, keeps ApduStudio's deadline
//!   on it (§9.3), and fails it when the link ends: a request is never sent again (§11.2).
//!
//! `Connection` holds no socket and reads no clock: `serve` drives it over TLS with the real
//! ones, the tests with lines and instants of their own.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustls::ServerConnection;

use super::codec::{
    self, Bye, Card, Cause, Code, Hello, Lines, LinkError, Next, Opening, Outcome, Pc, Phone,
    ReaderState, Response, Show, Update, Welcome, LINE_MAX, VERSIONS,
};
use super::link::{self, Activation, Answer, Facts, Failure, Gone, Kind, PhoneLink, Reader, View};
use super::listener::{Accepted, Ask, Host, Question, Reach, Serve, Unsettled};
use super::pairing::{Told, Turn, PAIRING_TIME};
use super::tls::Fingerprint;
use super::Phones;
use super::{clean_name, clean_text, shown_name, thousands};

/// What a connection asks of the rest of ApduStudio.
pub trait Context {
    /// The name this PC keeps a paired phone by (`Paired::device`); None for a phone it
    /// doesn't keep.
    fn paired(&self, phone: &Fingerprint) -> Option<String>;
    /// Whether a pairing is open at `now` (§4.1).
    fn pairing_open(&self, now: Instant) -> bool;
    /// The PC's `hello` (§6.2), in `version`: its name, ApduStudio's version, its port and
    /// addresses now.
    fn welcome(&self, version: u64) -> Welcome;
    /// Where the connection came in, for the person: the PC's adapter and address, "Wi-Fi
    /// 192.168.1.20".
    fn place(&self) -> String;
    /// A `pair` with `token` from the key `phone`, which calls itself `device`, at `now`
    /// (§4.2): what the PC's pairings make of it. Asking the person is theirs.
    fn pair(&self, phone: &Fingerprint, device: &str, token: &[u8; 16], now: Instant) -> PairTurn;
    /// The phone `phone`, which asked to pair on this connection, stopped: its question is
    /// withdrawn, and the pairing stays open until its time runs out (§4.2). True when the
    /// person's yes came first, which no `paired` carried: it is dropped, and the PC is to
    /// forget the phone.
    fn withdraw(&self, phone: &Fingerprint) -> bool;
}

/// What the PC's pairings make of a phone's `pair` (§4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairTurn {
    /// The person is asked; the connection waits for the answer until `since` + 120 s.
    Ask { since: Instant },
    /// The same phone, by its key, while the person is asked: this connection waits in place
    /// of the older, until the first `pair`'s `since` + 120 s.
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

/// What the connection does, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Sends the message, and flushes it.
    Send(Pc),
    /// The first message came: the deadline is lifted, and the connection no longer counts
    /// among those that haven't sent theirs (§3.1).
    Settle,
    /// Tells the person, or the log.
    Tell(Notice),
    /// This connection is now the phone's link: another link the phone has ends, replaced
    /// (§11.3).
    Link,
    /// The phone's reader or card changed: what the readers see is to be published again.
    Changed,
    /// The request `id` ended: the card's answer or the reset's new activation, or why none
    /// came.
    Finish(u64, Result<Reply, Failure>),
    /// Closes the connection after what was sent: TLS's `close_notify`, then TCP (§3.3).
    /// Nothing follows.
    Close,
}

/// What a request that went through gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// A command's answer.
    Answer(Answer),
    /// A reset's: the number of the activation it brought (§10.2).
    Reset(u64),
}

/// What a connection tells the person, and the log (§7, §10.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// For the person, in the window's log pane or on the terminal; None: for the log file
    /// only.
    pub say: Option<String>,
    /// Whether `say` asks the person to act: update, pair again, see why a link failed.
    pub warning: bool,
    /// For the log file: what happened, the phone's own words included, cleaned (§5.2).
    pub log: String,
    /// No version in common: the side the person must update (§7).
    pub update: Option<Update>,
    /// A phone whose pairing the person accepted as it stopped (§4.2): the PC takes the yes
    /// back, giving a phone it kept before its earlier entry, and forgetting a new one.
    pub undo: Option<Fingerprint>,
    /// A phone that forgot this PC (`bye` `forgotten`): the PC forgets it too, so that both
    /// ends agree (§4.4).
    pub forgotten: Option<Fingerprint>,
    /// A phone that linked: the PC keeps the day (§4.3).
    pub linked: Option<Fingerprint>,
}

impl Notice {
    /// For the log file only.
    fn log(log: String) -> Notice {
        Notice {
            say: None,
            warning: false,
            log,
            update: None,
            undo: None,
            forgotten: None,
            linked: None,
        }
    }

    /// For the person, and the log file.
    fn say(say: String, warning: bool) -> Notice {
        Notice {
            log: say.clone(),
            say: Some(say),
            warning,
            update: None,
            undo: None,
            forgotten: None,
            linked: None,
        }
    }
}

/// On a link, the PC pings when it has sent nothing for this long (§11.1).
pub const PING_AFTER: Duration = Duration::from_secs(5);

/// How often a call waiting its turn looks for its stop, besides the wake `cancel` gives.
const STOP_LOOK: Duration = Duration::from_millis(100);

/// A link on which nothing came for this long ends: `bye` `silent` (§11.1).
pub const SILENT_AFTER: Duration = Duration::from_secs(12);

/// What `error` `not_paired` says (§6.3).
const NOT_PAIRED: &str = "This PC doesn't know this phone.";

/// What `error` `wrong_code` says (§4.2).
const WRONG_CODE: &str = "This isn't the code ApduStudio shows now.";

/// What `error` `pairing_stopped` says (§4.2).
const PAIRING_STOPPED: &str = "Two devices tried to pair with this code.";

/// What `error` `refused` says (§4.2).
const REFUSED: &str = "The person at the PC refused to pair this phone.";

/// `refused`'s text, when the person closed the pairing while the question waited (§4.2).
const CLOSED: &str = "The pairing was closed in ApduStudio.";

/// `refused`'s text, when the person opened another pairing while the question waited.
const REPLACED: &str = "A new pairing replaced this one in ApduStudio.";

/// `pairing_stopped`'s text, when another device's third wrong token stopped the pairing
/// while the question waited.
const WRONG_CODES: &str = "A device sent 3 wrong pairing codes.";

/// What `error` `no_answer` says (§4.2).
const NO_ANSWER: &str = "Nobody answered in ApduStudio's window within two minutes.";

/// What `error` `no_pairing` says (§4.2).
const NO_PAIRING: &str =
    "ApduStudio has no pairing open: the code expired, was used, or its dialog was closed.";

/// The PC's end of one connection, from the end of its TLS handshake to its close.
pub struct Connection {
    /// The fingerprint of the key the handshake authenticated: the phone is judged by it, never
    /// by what a message says (§3.4).
    phone: Fingerprint,
    stage: Stage,
}

enum Stage {
    /// The handshake is done: the first message must come whole by `by`.
    First { by: Instant },
    /// The phone asked to pair: the person is asked (§4.2). No ping before the link (§11.1).
    Asking(Asking),
    /// A link: the phone is paired, and its `hello` answered.
    Link(Link),
    /// Closed: nothing more is read or sent.
    Closed,
}

struct Link {
    /// The phone's name, as this PC keeps it, shown alone (`shown_name`).
    name: String,
    /// Where the link came in (`Context::place`), told with its first `reader`.
    place: String,
    /// Its first message on the link, `reader`, came (§5.3).
    began: bool,
    /// When the PC last sent a message: it pings `PING_AFTER` later (§11.1).
    sent: Instant,
    /// When the last line came: the link ends `SILENT_AFTER` later (§11.1).
    heard: Instant,
    /// The phone's reader, as its last `reader` gave it.
    reader: Option<Reader>,
    /// The card activated now, as its `card` messages gave it.
    card: Option<Activation>,
    /// How the activations that ended on this link did (§8.2).
    gone: HashMap<u64, Gone>,
    /// The request awaiting its response: one at a time (§9.1).
    pending: Option<Pending>,
    /// The last request's number: the next is one more, from 1 (§6.2).
    last_id: u64,
}

/// A request the PC sent, awaiting its response.
struct Pending {
    id: u64,
    what: Asked,
    /// ApduStudio's deadline (§9.3): past it, the link ends.
    by: Instant,
    /// The PC sent `cancel` for it (§9.4).
    cancelled: bool,
}

#[derive(Clone, Copy)]
enum Asked {
    /// A command, under the NFC timeout both ends compute (§9.3).
    Command { nfc: Duration },
    /// A reset of this activation.
    Reset(u64),
}

/// A phone that asked to pair, while the person is asked.
#[derive(Clone)]
struct Asking {
    /// The name it gives itself, cleaned, shown alone: for the log.
    declared: String,
    /// Its app's version, cleaned, and the link's version they share.
    app: String,
    version: u64,
    /// The person's 120 s end: `no_answer`.
    until: Instant,
    /// Whether the PC kept the phone before it asked: a yes undone leaves it kept.
    kept: bool,
}

/// Who the phone is, for the words.
enum Who {
    /// A phone on a link, or a paired one before: its name, shown alone.
    Named(String),
    /// A device this PC doesn't keep.
    Stranger,
}

impl Connection {
    /// A connection whose handshake authenticated `phone`; its first message must come whole
    /// by `first_message_by`.
    pub fn new(phone: Fingerprint, first_message_by: Instant) -> Connection {
        Connection {
            phone,
            stage: Stage::First {
                by: first_message_by,
            },
        }
    }

    /// Whether the connection is closed.
    pub fn ended(&self) -> bool {
        matches!(self.stage, Stage::Closed)
    }

    /// Whether the link has begun: the phone's `hello` answered.
    pub fn linked(&self) -> bool {
        matches!(self.stage, Stage::Link(_))
    }

    /// When `tick` must come, whatever else does: the first message's deadline; on a link, the
    /// next ping or the end of a silence (§11.1).
    pub fn deadline(&self) -> Option<Instant> {
        match &self.stage {
            Stage::First { by } => Some(*by),
            Stage::Asking(a) => Some(a.until),
            Stage::Link(link) => {
                let keepalive = (link.sent + PING_AFTER).min(link.heard + SILENT_AFTER);
                Some(
                    link.pending
                        .as_ref()
                        .map_or(keepalive, |p| p.by.min(keepalive)),
                )
            }
            Stage::Closed => None,
        }
    }

    /// What is due at `now`, before the phone is read: while the person is asked, what the
    /// connection is to hear (`hear`) first, so that an answer taken just before the question's
    /// end isn't lost to it; then the deadline.
    pub fn due(
        &mut self,
        now: Instant,
        hear: impl FnOnce() -> Option<Told>,
        cx: &dyn Context,
    ) -> Vec<Do> {
        if self.asking() {
            if let Some(told) = hear() {
                return self.heard(told, now, cx);
            }
        }
        if self.deadline().is_some_and(|by| now >= by) {
            return self.tick(now);
        }
        Vec::new()
    }

    /// Time has passed: it is `now`.
    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        match &mut self.stage {
            Stage::Link(link) if link.pending.as_ref().is_some_and(|p| now >= p.by) => {
                self.no_response()
            }
            Stage::Link(link) if now >= link.heard + SILENT_AFTER => {
                let say = format!(
                    "The link to {} ended: nothing came from the phone for 12 s.",
                    link.name
                );
                let finish = self.fail_pending(Failure::Ended);
                self.stage = Stage::Closed;
                finish
                    .into_iter()
                    .chain([
                        Do::Send(Pc::Bye(Bye::Silent)),
                        Do::Tell(Notice::say(say, true)),
                        Do::Close,
                    ])
                    .collect()
            }
            Stage::Asking(a) if now >= a.until => {
                let log = format!(
                    "Nobody answered about {}, which asked to pair (fingerprint {}): pairing \
                     stopped.",
                    a.declared,
                    self.phone.short()
                );
                self.stage = Stage::Closed;
                vec![
                    Do::Send(Pc::Error(LinkError::new(Code::NoAnswer, NO_ANSWER))),
                    Do::Tell(Notice {
                        say: Some("Nobody answered: pairing stopped.".into()),
                        warning: true,
                        log,
                        update: None,
                        undo: None,
                        forgotten: None,
                        linked: None,
                    }),
                    Do::Close,
                ]
            }
            Stage::Link(link) if now >= link.sent + PING_AFTER => {
                link.sent = now;
                vec![Do::Send(Pc::Ping)]
            }
            Stage::First { by } if now >= *by => {
                self.stage = Stage::Closed;
                vec![
                    Do::Tell(Notice::log(format!(
                        "A device (fingerprint {}) sent no message in time after its \
                         handshake: ApduStudio closed the connection.",
                        self.phone.short()
                    ))),
                    Do::Close,
                ]
            }
            _ => Vec::new(),
        }
    }

    /// A line came, without its line feed, at `now`.
    pub fn line(&mut self, line: &[u8], now: Instant, cx: &dyn Context) -> Vec<Do> {
        match self.stage {
            Stage::Closed => Vec::new(),
            // One deadline: a line that ends after it is too late, whenever it began.
            Stage::First { by } if now >= by => self.tick(now),
            Stage::First { .. } => {
                let mut out = vec![Do::Settle];
                out.extend(self.first(line, now, cx));
                out
            }
            Stage::Asking(_) => self.on_asking(line, cx),
            Stage::Link(_) => self.on_link(line, now),
        }
    }

    /// Whether the person is asked about this phone: the connection waits for their answer.
    pub fn asking(&self) -> bool {
        matches!(self.stage, Stage::Asking(_))
    }

    /// What the connection waiting for the person's answer hears (§4.2).
    pub fn heard(&mut self, told: Told, now: Instant, cx: &dyn Context) -> Vec<Do> {
        let Stage::Asking(a) = &self.stage else {
            return Vec::new();
        };
        let a = a.clone();
        match told {
            Told::Answer(Some(name)) => self.linked_as(&name, a.version, &a.app, true, now, cx),
            Told::Answer(None) | Told::Closed | Told::Replaced => {
                let (text, why) = match told {
                    Told::Closed => (CLOSED, "the pairing was closed before the person answered"),
                    Told::Replaced => (
                        REPLACED,
                        "a new pairing replaced this one before the person answered",
                    ),
                    _ => (REFUSED, "the person didn't accept it"),
                };
                let log = format!(
                    "{} (fingerprint {}) wasn't paired: {why}.",
                    a.declared,
                    self.phone.short()
                );
                self.refuse(Code::Refused, text, log)
            }
            Told::TwoDevices | Told::WrongCodes => {
                let (text, why) = if told == Told::TwoDevices {
                    (PAIRING_STOPPED, "another device presented its code")
                } else {
                    (WRONG_CODES, "another device sent 3 wrong codes")
                };
                let log = format!(
                    "The pairing of {} (fingerprint {}) stopped: {why}.",
                    a.declared,
                    self.phone.short()
                );
                self.refuse(Code::PairingStopped, text, log)
            }
            Told::Superseded => {
                self.stage = Stage::Closed;
                vec![
                    Do::Tell(Notice::log(format!(
                        "{} connected again while the person is asked: the newer connection \
                         waits for the answer.",
                        a.declared
                    ))),
                    Do::Close,
                ]
            }
        }
    }

    /// A line longer than `LINE_MAX` bytes came (§5.1).
    pub fn too_long(&mut self, cx: &dyn Context) -> Vec<Do> {
        if self.ended() {
            return Vec::new();
        }
        let who = self.who(cx);
        self.protocol(
            who,
            &format!("a line of more than {} bytes.", thousands(LINE_MAX)),
        )
    }

    /// The phone closed the connection, or the network dropped it. A link that ends so, with no
    /// `bye`, is told to the person as any other end, a connection open or not: the app left
    /// the screen, say (§10.3); the phone links again by itself (§11.3).
    pub fn closed(&mut self) -> Vec<Do> {
        let finish = self.fail_pending(Failure::Ended);
        match std::mem::replace(&mut self.stage, Stage::Closed) {
            Stage::Link(link) => finish
                .into_iter()
                .chain([
                    Do::Tell(Notice::say(
                        format!(
                            "The link to {name} ended: its connection closed, as when the app \
                             leaves the phone's screen or the network drops. {name} links again \
                             by itself while ApduStudio for Android is open on it.",
                            name = link.name
                        ),
                        false,
                    )),
                    Do::Close,
                ])
                .collect(),
            Stage::Asking(a) => vec![
                Do::Tell(Notice::log(format!(
                    "{}'s connection closed while the person is asked: the question stays, \
                     for it to connect again.",
                    a.declared
                ))),
                Do::Close,
            ],
            Stage::First { .. } => vec![Do::Close],
            Stage::Closed => Vec::new(),
        }
    }

    /// ApduStudio stops listening (§3.1): a link ends with `bye` `closing`; a connection that
    /// hasn't sent its first message gets nothing, as the PC sends nothing before it.
    pub fn stop(&mut self) -> Vec<Do> {
        let finish = self.fail_pending(Failure::Ended);
        match std::mem::replace(&mut self.stage, Stage::Closed) {
            Stage::Link(_) => finish
                .into_iter()
                .chain([Do::Send(Pc::Bye(Bye::Closing)), Do::Close])
                .collect(),
            Stage::First { .. } | Stage::Asking(_) => vec![Do::Close],
            Stage::Closed => Vec::new(),
        }
    }

    /// The phone linked again on another connection, which replaces this one (§11.3): `bye`
    /// `replaced`, then the close.
    pub fn replaced(&mut self) -> Vec<Do> {
        let finish = self.fail_pending(Failure::Ended);
        match std::mem::replace(&mut self.stage, Stage::Closed) {
            Stage::Link(link) => finish
                .into_iter()
                .chain([
                    Do::Send(Pc::Bye(Bye::Replaced)),
                    Do::Tell(Notice::log(format!(
                        "{} linked again: its new link replaces this one.",
                        link.name
                    ))),
                    Do::Close,
                ])
                .collect(),
            Stage::First { .. } | Stage::Asking(_) => vec![Do::Close],
            Stage::Closed => Vec::new(),
        }
    }

    /// The person forgot the phone on this PC while it is linked (§4.4): `bye` `forgotten`,
    /// then the close; a request on its way fails, as when any link ends.
    pub fn forgotten(&mut self) -> Vec<Do> {
        let finish = self.fail_pending(Failure::Ended);
        match std::mem::replace(&mut self.stage, Stage::Closed) {
            Stage::Link(link) => finish
                .into_iter()
                .chain([
                    Do::Send(Pc::Bye(Bye::Forgotten)),
                    Do::Tell(Notice::log(format!(
                        "{} is forgotten: its link ends.",
                        link.name
                    ))),
                    Do::Close,
                ])
                .collect(),
            Stage::First { .. } | Stage::Asking(_) => vec![Do::Close],
            Stage::Closed => Vec::new(),
        }
    }

    /// The phone's reader and card, as the link last heard; nothing before a link.
    pub fn view(&self) -> View {
        match &self.stage {
            Stage::Link(link) => View {
                reader: link.reader,
                card: link.card.clone(),
                left: u32::try_from(link.gone.values().filter(|g| **g == Gone::Removed).count())
                    .unwrap_or(u32::MAX),
            },
            _ => View::default(),
        }
    }

    /// How the activations that ended on this link did (§8.2).
    pub fn gone(&self) -> HashMap<u64, Gone> {
        match &self.stage {
            Stage::Link(link) => link.gone.clone(),
            _ => HashMap::new(),
        }
    }

    /// Sends `command` to the card of activation `card` (§9.1): its request's number, and what
    /// to do. `NotLinked` before the link's `reader`, after its end, or while another request
    /// awaits its response.
    pub fn command(
        &mut self,
        card: u64,
        command: &link::Command,
        show: Show,
        now: Instant,
    ) -> Result<(u64, Vec<Do>), Failure> {
        let link = self.ready()?;
        link.last_id += 1;
        let id = link.last_id;
        let nfc = link::nfc_timeout(&command.apdu, command.timeout);
        link.pending = Some(Pending {
            id,
            what: Asked::Command { nfc },
            by: now + nfc + super::NETWORK_MARGIN,
            cancelled: false,
        });
        link.sent = now;
        let timeout = command
            .timeout
            .as_millis()
            .clamp(1, codec::TIMEOUT_MAX.into());
        Ok((
            id,
            vec![Do::Send(Pc::Command(codec::Command {
                id,
                card,
                apdu: command.apdu.clone(),
                timeout: u64::try_from(timeout).unwrap_or(1),
                // The guard's word, as the phone's screen has it (§9.1, §9.5).
                reading: show.reads,
                show,
            }))],
        ))
    }

    /// Asks the phone to activate the card of activation `card` again (§10.2).
    pub fn reset(&mut self, card: u64, now: Instant) -> Result<(u64, Vec<Do>), Failure> {
        let link = self.ready()?;
        link.last_id += 1;
        let id = link.last_id;
        link.pending = Some(Pending {
            id,
            what: Asked::Reset(card),
            by: now + super::RESET_WAIT,
            cancelled: false,
        });
        link.sent = now;
        Ok((id, vec![Do::Send(Pc::Reset { id, card })]))
    }

    /// ApduStudio stops waiting for the command `id` (§9.4): `cancel`, once; its response is
    /// awaited as before, within the same deadline. Nothing for a reset, which ends within
    /// 10 s, or a request that ended.
    pub fn cancel(&mut self, id: u64, now: Instant) -> Vec<Do> {
        let Stage::Link(link) = &mut self.stage else {
            return Vec::new();
        };
        match &mut link.pending {
            Some(p) if p.id == id && matches!(p.what, Asked::Command { .. }) && !p.cancelled => {
                p.cancelled = true;
                link.sent = now;
                vec![Do::Send(Pc::Cancel { id })]
            }
            _ => Vec::new(),
        }
    }

    /// The link, ready for a request: begun, and with none awaiting its response.
    fn ready(&mut self) -> Result<&mut Link, Failure> {
        match &mut self.stage {
            Stage::Link(link) if link.began && link.pending.is_none() => Ok(link),
            _ => Err(Failure::NotLinked),
        }
    }

    /// The request awaiting its response fails with `f`, as the link ends (§11.2).
    fn fail_pending(&mut self, f: Failure) -> Option<Do> {
        let Stage::Link(link) = &mut self.stage else {
            return None;
        };
        link.pending.take().map(|p| Do::Finish(p.id, Err(f)))
    }

    /// No response by ApduStudio's deadline (§9.3): the call fails, `error` `no_response`, and
    /// the link ends, so that no response comes late.
    fn no_response(&mut self) -> Vec<Do> {
        let finish = self.fail_pending(Failure::NoResponse);
        let Stage::Link(link) = std::mem::replace(&mut self.stage, Stage::Closed) else {
            return vec![Do::Close];
        };
        finish
            .into_iter()
            .chain([
                Do::Send(Pc::Error(LinkError::new(
                    Code::NoResponse,
                    "No response came in time: the link ends.",
                ))),
                Do::Tell(Notice::say(
                    format!(
                        "{} didn't answer in time: ApduStudio ended the link.",
                        link.name
                    ),
                    true,
                )),
                Do::Close,
            ])
            .collect()
    }

    /// The phone's response to the request awaiting one (§9.6). After a command's `ok`, the PC
    /// sends `meaning` (§9.1).
    fn response(&mut self, r: Response, now: Instant) -> Vec<Do> {
        let Stage::Link(link) = &mut self.stage else {
            return Vec::new();
        };
        let who = Who::Named(link.name.clone());
        let Some((what, cancelled)) = link
            .pending
            .as_ref()
            .filter(|p| p.id == r.id)
            .map(|p| (p.what, p.cancelled))
        else {
            return self.protocol(
                who,
                &format!("response: no request {} awaits an answer.", r.id),
            );
        };
        let took = Duration::from_micros(r.us);
        let result = match (what, r.outcome, r.answer) {
            (Asked::Command { .. }, Outcome::Ok, Some(bytes)) => {
                Ok(Reply::Answer(Answer { bytes, took }))
            }
            (Asked::Command { .. }, Outcome::Ok, None) => {
                return self.protocol(who, "response: an ok to a command has an answer.")
            }
            // The phone sent the new activation before its response.
            (Asked::Reset(card), Outcome::Ok, None) => match &link.card {
                Some(a) if a.number != card && matches!(a.kind, Kind::Apdu { .. }) => {
                    Ok(Reply::Reset(a.number))
                }
                _ => {
                    return self.protocol(
                        who,
                        "response: a reset's ok comes after the card's new activation.",
                    )
                }
            },
            (Asked::Reset(_), Outcome::Ok, Some(_)) => {
                return self.protocol(who, "response: a reset's ok has no answer.")
            }
            (Asked::Reset(_), Outcome::Stale, _) => Err(Failure::CardGone),
            (Asked::Reset(_), Outcome::NoCard, _) => Err(Failure::NotFoundAgain),
            (Asked::Reset(_), Outcome::NfcStuck, _) => Err(Failure::NfcStuck),
            (Asked::Reset(_), o, _) => {
                return self.protocol(
                    who,
                    &format!("response: {} doesn't answer a reset.", o.word()),
                )
            }
            (Asked::Command { nfc }, o, _) => Err(match o {
                Outcome::Lost => Failure::Lost,
                // The time the phone gave the card, when it gave less than both ends compute:
                // a reading command after a failed one (§9.3). One not less says nothing more.
                Outcome::Timeout => Failure::Timeout(
                    r.nfc_timeout
                        .map(Duration::from_millis)
                        .filter(|used| *used < nfc),
                ),
                Outcome::Failed => Failure::Failed,
                Outcome::Stale | Outcome::NoCard => Failure::CardGone,
                Outcome::TooLong => Failure::TooLong,
                Outcome::Cancelled => Failure::Cancelled,
                // Interrupted though ApduStudio didn't cancel it: the person at the phone
                // stopped the link (§11.2).
                Outcome::Interrupted if !cancelled => Failure::StoppedOnPhone,
                Outcome::Interrupted => Failure::Interrupted,
                Outcome::NfcStuck => Failure::NfcStuck,
                Outcome::Ok => unreachable!("an ok has its answer, judged above"),
            }),
        };
        link.pending = None;
        let meaning = match &result {
            Ok(Reply::Answer(a)) => {
                link.sent = now;
                let [.., sw1, sw2] = a.bytes[..] else {
                    unreachable!("an answer has its status word")
                };
                Some(Do::Send(Pc::Meaning {
                    id: r.id,
                    text: crate::iso::sw_meaning(sw1, sw2).unwrap_or_default(),
                }))
            }
            _ => None,
        };
        std::iter::once(Do::Finish(r.id, result))
            .chain(meaning)
            .collect()
    }

    /// The phone's name, if it is paired: as the link keeps it, or as this PC does now.
    fn who(&self, cx: &dyn Context) -> Who {
        match &self.stage {
            Stage::Link(link) => Who::Named(link.name.clone()),
            _ => match cx.paired(&self.phone) {
                Some(device) => Who::Named(shown_name(&device)),
                None => Who::Stranger,
            },
        }
    }

    /// The first message (§5.3): the versions, then the phone.
    fn first(&mut self, line: &[u8], now: Instant, cx: &dyn Context) -> Vec<Do> {
        let kept = cx.paired(&self.phone);
        let who = match &kept {
            Some(device) => Who::Named(shown_name(device)),
            None => Who::Stranger,
        };
        // The versions first, whatever else the message holds (§7): a phone of a later
        // version may write the rest otherwise.
        let open = cx.pairing_open(now);
        if let Some(opening) = codec::opening(line) {
            if let Err(update) = codec::choose_version(&opening.versions, VERSIONS) {
                return self.no_version(who, &opening, update, open);
            }
        }
        let message = match codec::decode_phone(line) {
            Ok(m) => m,
            Err(e) => return self.protocol(who, &e.0),
        };
        match (message, kept) {
            (Phone::Hello(hello), Some(device)) => self.link(&hello, &device, now, cx),
            (Phone::Pair { hello, token }, kept) if kept.is_some() || open => {
                self.pair(&hello, &token, kept, open, now, cx)
            }
            (message, None) => self.not_paired(message.word(), open),
            (message, Some(device)) => self.protocol(
                Who::Named(shown_name(&device)),
                &format!(
                    "{}: a connection's first message is pair or hello.",
                    message.word()
                ),
            ),
        }
    }

    /// A device the PC doesn't keep, which sent `word`: `not_paired` (§5.3).
    fn not_paired(&mut self, word: &str, open: bool) -> Vec<Do> {
        let log = format!(
            "A device this PC doesn't keep (fingerprint {}) sent {word}{}: not paired.",
            self.phone.short(),
            if open { " during a pairing" } else { "" }
        );
        self.refuse(Code::NotPaired, NOT_PAIRED, log)
    }

    /// A `pair` (§4.2), from a phone the PC keeps (`kept`), or from any while a pairing is
    /// open.
    fn pair(
        &mut self,
        hello: &Hello,
        token: &[u8; 16],
        kept: Option<String>,
        open: bool,
        now: Instant,
        cx: &dyn Context,
    ) -> Vec<Do> {
        let Ok(version) = codec::choose_version(&hello.versions, VERSIONS) else {
            unreachable!("the versions were judged first")
        };
        let declared = shown_name(&clean_name(&hello.device));
        let app = clean_text(&hello.app, codec::APP_MAX);
        let cert = self.phone.short();
        match cx.pair(&self.phone, &hello.device, token, now) {
            PairTurn::NoPairing => match kept {
                Some(device) => {
                    let log = format!(
                        "{} asked to pair, and no pairing is open.",
                        shown_name(&device)
                    );
                    self.refuse(Code::NoPairing, NO_PAIRING, log)
                }
                None => self.not_paired("pair", open),
            },
            PairTurn::Again { name } => self.linked_as(&name, version, &app, true, now, cx),
            PairTurn::Ask { since } | PairTurn::Retry { since } => {
                self.stage = Stage::Asking(Asking {
                    declared: declared.clone(),
                    app,
                    version,
                    until: since + PAIRING_TIME,
                    kept: kept.is_some(),
                });
                vec![Do::Tell(Notice::log(format!(
                    "A phone that calls itself \"{declared}\" (fingerprint {cert}) asks to pair: \
                     the person is asked."
                )))]
            }
            PairTurn::Wrong { third } => {
                let log = format!("A device (fingerprint {cert}) sent a wrong pairing code.");
                self.stage = Stage::Closed;
                let notice = if third {
                    let say = "A device sent 3 wrong pairing codes: pairing stopped. Start again.";
                    Notice {
                        log: format!("{log} {say}"),
                        say: Some(say.into()),
                        warning: true,
                        update: None,
                        undo: None,
                        forgotten: None,
                        linked: None,
                    }
                } else {
                    Notice::log(log)
                };
                vec![
                    Do::Send(Pc::Error(LinkError::new(Code::WrongCode, WRONG_CODE))),
                    Do::Tell(notice),
                    Do::Close,
                ]
            }
            PairTurn::TwoDevices => {
                let say = "Two devices tried to pair with this code. Pairing stopped: start again.";
                self.stage = Stage::Closed;
                vec![
                    Do::Send(Pc::Error(LinkError::new(
                        Code::PairingStopped,
                        PAIRING_STOPPED,
                    ))),
                    Do::Tell(Notice {
                        log: format!(
                            "{say} The second calls itself \"{declared}\" (fingerprint {cert})."
                        ),
                        say: Some(say.into()),
                        warning: true,
                        update: None,
                        undo: None,
                        forgotten: None,
                        linked: None,
                    }),
                    Do::Close,
                ]
            }
        }
    }

    /// A message while the person is asked: the phone waits, and sends nothing but `bye` or
    /// `error` (§4.2).
    ///
    /// A `bye` is the person at the phone giving up, an `error` the phone's protocol error:
    /// either withdraws the question, and so does a protocol error found here, since the phone
    /// that gets `error` doesn't try again. The pairing stays open until its time runs out, for
    /// the phone to scan the code again. Only a connection that drops keeps the question, for
    /// the phone that connects again with the same `pair` (§4.2).
    fn on_asking(&mut self, line: &[u8], cx: &dyn Context) -> Vec<Do> {
        let Stage::Asking(a) = &self.stage else {
            return Vec::new();
        };
        let (declared, fp, kept) = (a.declared.clone(), self.phone.short(), a.kept);
        let message = codec::decode_phone(line);
        // The phone's word wins over a yes it hasn't heard: both ends then keep what they kept
        // before, nothing for a new phone.
        let undone = cx.withdraw(&self.phone);
        let undo = undone.then_some(self.phone);
        let stopped = |log: String| {
            let say = match (undone, kept) {
                (false, _) => "The phone stopped pairing.",
                (true, false) => {
                    "The phone stopped pairing as you accepted it: nothing was paired."
                }
                (true, true) => {
                    "The phone stopped pairing as you accepted it: it stays paired as before."
                }
            };
            vec![
                Do::Tell(Notice {
                    say: Some(say.into()),
                    warning: true,
                    log,
                    update: None,
                    undo,
                    forgotten: None,
                    linked: None,
                }),
                Do::Close,
            ]
        };
        let after = match (undone, kept) {
            (false, _) => {
                "The question is withdrawn; the code stays valid until its time runs out."
            }
            (true, false) => {
                "The person's yes came before it and wasn't sent: nothing was paired, and \
                 ApduStudio forgets the phone."
            }
            (true, true) => {
                "The person's yes came before it and wasn't sent: the phone stays paired as \
                 before."
            }
        };
        match message {
            Ok(Phone::Bye(_)) => {
                self.stage = Stage::Closed;
                stopped(format!(
                    "The phone stopped pairing: {declared} (fingerprint {fp}) said bye while the \
                     person was asked. {after}"
                ))
            }
            Ok(Phone::Error(e)) => {
                self.stage = Stage::Closed;
                stopped(format!(
                    "The phone stopped pairing: {declared} (fingerprint {fp}) found an error in \
                     what ApduStudio sent. {after} Its words: {}",
                    clean_text(&e.text, codec::TEXT_MAX)
                ))
            }
            Ok(m) => self.asking_protocol(
                &declared,
                &format!("{}: the phone waits for the person's answer.", m.word()),
                undo,
                kept,
            ),
            Err(e) => self.asking_protocol(&declared, &e.0, undo, kept),
        }
    }

    /// A protocol error while the person is asked: `error` `protocol`, the question withdrawn,
    /// and the window told, without the phone's name; `undo`, the phone whose yes is taken
    /// back, which the PC kept before (`kept`) or not.
    fn asking_protocol(
        &mut self,
        declared: &str,
        words: &str,
        undo: Option<Fingerprint>,
        kept: bool,
    ) -> Vec<Do> {
        self.stage = Stage::Closed;
        let say = if undo.is_some() && kept {
            "The phone asking to pair sent something this ApduStudio doesn't read: it stays \
             paired as before."
        } else if undo.is_some() {
            "The phone asking to pair sent something this ApduStudio doesn't read: nothing was \
             paired."
        } else {
            "The phone asking to pair sent something this ApduStudio doesn't read: the \
             question is withdrawn."
        };
        vec![
            Do::Send(Pc::Error(LinkError::new(Code::Protocol, words))),
            Do::Tell(Notice {
                log: format!(
                    "{say} It calls itself \"{declared}\" (fingerprint {}): {words}",
                    self.phone.short()
                ),
                say: Some(say.into()),
                warning: true,
                update: None,
                undo,
                forgotten: None,
                linked: None,
            }),
            Do::Close,
        ]
    }

    /// A paired phone's `hello`: the PC's answers it, and the link begins.
    fn link(&mut self, hello: &Hello, device: &str, now: Instant, cx: &dyn Context) -> Vec<Do> {
        let Ok(version) = codec::choose_version(&hello.versions, VERSIONS) else {
            unreachable!("the versions were judged first")
        };
        let app = clean_text(&hello.app, codec::APP_MAX);
        self.linked_as(device, version, &app, false, now, cx)
    }

    /// The link begins with the PC's `hello`, or its `paired` after a pairing (§5.3), for the
    /// phone this PC keeps as `device`.
    fn linked_as(
        &mut self,
        device: &str,
        version: u64,
        app: &str,
        paired: bool,
        now: Instant,
        cx: &dyn Context,
    ) -> Vec<Do> {
        let name = shown_name(device);
        let log = format!(
            "{name} {}: ApduStudio for Android {app}, version {version} of the phone link.",
            if paired {
                "paired and linked"
            } else {
                "linked"
            }
        );
        let welcome = cx.welcome(version);
        self.stage = Stage::Link(Link {
            name,
            place: cx.place(),
            began: false,
            sent: now,
            heard: now,
            reader: None,
            card: None,
            gone: HashMap::new(),
            pending: None,
            last_id: 0,
        });
        vec![
            Do::Link,
            Do::Send(if paired {
                Pc::Paired(welcome)
            } else {
                Pc::Hello(welcome)
            }),
            Do::Tell(Notice {
                linked: Some(self.phone),
                ..Notice::log(log)
            }),
        ]
    }

    /// A message on the link.
    fn on_link(&mut self, line: &[u8], now: Instant) -> Vec<Do> {
        let Stage::Link(link) = &mut self.stage else {
            return Vec::new();
        };
        link.heard = now;
        let who = Who::Named(link.name.clone());
        let message = match codec::decode_phone(line) {
            Ok(m) => m,
            Err(e) => return self.protocol(who, &e.0),
        };
        let began = std::mem::replace(&mut link.began, true);
        match message {
            // The end of a link may come at any time, before `reader` too.
            Phone::Bye(reason) => self.bye(reason),
            Phone::Error(e) => self.their_error(&e),
            // The first tells the person the link, where it came in, and the reader's state:
            // once per link.
            Phone::Reader(state) if !began => {
                let state = reader(state);
                link.reader = Some(state);
                let at = format!("{} linked over {}", link.name, link.place);
                let say = match state.unavailable() {
                    None => format!("{at}: its reader is ready."),
                    Some(words) => format!("{at}. {words}"),
                };
                vec![Do::Changed, Do::Tell(Notice::say(say, false))]
            }
            // Each change after it is told too, as the link's end is, a connection open or not:
            // the reader goes from the PC, and comes back (§8.1, §10.3). The card the phone
            // tells `out` before it is the window's to tell, as any card out.
            Phone::Reader(state) => {
                let state = reader(state);
                let before = link.reader.replace(state);
                if before.is_none_or(|b| b == state) {
                    return vec![Do::Changed];
                }
                let say = match state.unavailable() {
                    None => format!("{}'s reader is ready again.", link.name),
                    Some(words) => format!("{}'s reader isn't there. {words}", link.name),
                };
                vec![Do::Changed, Do::Tell(Notice::say(say, false))]
            }
            m if !began => self.protocol(
                who,
                &format!("{}: the link's first message is reader.", m.word()),
            ),
            Phone::Card(card) => {
                activation(link, card);
                vec![Do::Changed]
            }
            Phone::Pong => Vec::new(),
            Phone::Response(r) => self.response(r, now),
            m @ (Phone::Pair { .. } | Phone::Hello(_)) => {
                self.protocol(who, &format!("{}: the link has begun already.", m.word()))
            }
        }
    }

    /// The phone ends the link (§6.3).
    fn bye(&mut self, reason: Bye) -> Vec<Do> {
        // A request in flight fails: the person at the phone stopped it, or the link ended
        // (§11.2).
        let finish = self.fail_pending(match reason {
            Bye::Stopped => Failure::StoppedOnPhone,
            _ => Failure::Ended,
        });
        let Stage::Link(link) = std::mem::replace(&mut self.stage, Stage::Closed) else {
            return vec![Do::Close];
        };
        let name = link.name;
        let notice = match reason {
            Bye::Stopped => Notice::say(format!("The person at {name} stopped the link."), false),
            Bye::Forgotten => Notice {
                forgotten: Some(self.phone),
                ..Notice::say(
                    format!("{name} forgot this PC: pair again to use it."),
                    true,
                )
            },
            Bye::Silent => Notice::say(
                format!("{name} ended the link: nothing came from ApduStudio for 12 s."),
                true,
            ),
            Bye::Closing | Bye::Replaced => Notice::say(format!("{name} closed the link."), false),
        };
        finish
            .into_iter()
            .chain([Do::Tell(notice), Do::Close])
            .collect()
    }

    /// The phone found a protocol error in what the PC sent, and ends the connection (§5.3).
    /// Its words go to the log only (§6.3).
    fn their_error(&mut self, e: &LinkError) -> Vec<Do> {
        let finish = self.fail_pending(Failure::Ended);
        let Stage::Link(link) = std::mem::replace(&mut self.stage, Stage::Closed) else {
            return vec![Do::Close];
        };
        let say = format!(
            "{} ended the link: it found an error in what ApduStudio sent.",
            link.name
        );
        let log = format!("{say} Its words: {}", clean_text(&e.text, codec::TEXT_MAX));
        finish
            .into_iter()
            .chain([
                Do::Tell(Notice {
                    say: Some(say),
                    warning: true,
                    log,
                    update: None,
                    undo: None,
                    forgotten: None,
                    linked: None,
                }),
                Do::Close,
            ])
            .collect()
    }

    /// A protocol error found here: `error` `protocol` with `words`, then the close (§5.3).
    fn protocol(&mut self, who: Who, words: &str) -> Vec<Do> {
        let linked = self.linked();
        let finish = self.fail_pending(Failure::Ended);
        self.stage = Stage::Closed;
        let notice = match who {
            Who::Named(name) => {
                let say = if linked {
                    format!(
                        "The link to {name} ended: it sent something this ApduStudio doesn't \
                         read."
                    )
                } else {
                    format!(
                        "{name} couldn't link: it sent something this ApduStudio doesn't \
                         read."
                    )
                };
                Notice {
                    log: format!("{say} {words}"),
                    say: Some(say),
                    warning: true,
                    update: None,
                    undo: None,
                    forgotten: None,
                    linked: None,
                }
            }
            Who::Stranger => Notice::log(format!(
                "A device this PC doesn't keep (fingerprint {}) sent something ApduStudio \
                 doesn't read: {words}",
                self.phone.short()
            )),
        };
        finish
            .into_iter()
            .chain([
                Do::Send(Pc::Error(LinkError::new(Code::Protocol, words))),
                Do::Tell(notice),
                Do::Close,
            ])
            .collect()
    }

    /// No version in common (§7): `error` `version`, the person told which side to update, then
    /// the close. A device this PC doesn't keep isn't named in the window or on the terminal,
    /// where its name could pass for words of ApduStudio's: it is "the phone asking to pair",
    /// and outside a pairing the log file alone hears of it. Its name, cleaned, goes to the log.
    fn no_version(&mut self, who: Who, opening: &Opening, update: Update, open: bool) -> Vec<Do> {
        self.stage = Stage::Closed;
        let ours = listed(VERSIONS);
        let theirs = listed(&opening.versions);
        let (whose_app, their_app) = match &who {
            Who::Named(name) => (format!("{name}'s app"), format!("{name}'s app")),
            Who::Stranger => (
                "the app of the phone asking to pair".to_string(),
                "The app of the phone asking to pair".to_string(),
            ),
        };
        let (text, say) = match update {
            Update::ApduStudio => (
                format!(
                    "ApduStudio speaks {} {ours} of the phone link; this phone's app needs \
                     {theirs}: update ApduStudio.",
                    version_word(VERSIONS)
                ),
                format!(
                    "ApduStudio speaks {} {ours} of the phone link; {whose_app} needs \
                     {theirs}: update ApduStudio.",
                    version_word(VERSIONS)
                ),
            ),
            Update::App => (
                format!(
                    "ApduStudio speaks {} {ours} of the phone link; this phone's app speaks \
                     {theirs}: update ApduStudio for Android.",
                    version_word(VERSIONS)
                ),
                format!(
                    "{their_app} speaks {} {theirs} of the phone link; ApduStudio needs \
                     {ours}: update ApduStudio for Android on the phone.",
                    version_word(&opening.versions)
                ),
            ),
        };
        let notice = match who {
            Who::Named(_) => Notice {
                log: say.clone(),
                say: Some(say),
                warning: true,
                update: Some(update),
                undo: None,
                forgotten: None,
                linked: None,
            },
            Who::Stranger => {
                let mut log = format!(
                    "A device this PC doesn't keep (fingerprint {}){}: {}",
                    self.phone.short(),
                    match &opening.device {
                        Some(d) =>
                            format!(", which gives its name as {}", shown_name(&clean_name(d))),
                        None => String::new(),
                    },
                    say
                );
                if !open {
                    log.push_str(" No pairing is open.");
                }
                Notice {
                    say: open.then_some(say),
                    warning: open,
                    log,
                    update: open.then_some(update),
                    undo: None,
                    forgotten: None,
                    linked: None,
                }
            }
        };
        vec![
            Do::Send(Pc::Error(LinkError::new(Code::Version, &text))),
            Do::Tell(notice),
            Do::Close,
        ]
    }

    /// `error` with `code` and `text`, then the close; `log` for the log file.
    fn refuse(&mut self, code: Code, text: &str, log: String) -> Vec<Do> {
        self.stage = Stage::Closed;
        vec![
            Do::Send(Pc::Error(LinkError::new(code, text))),
            Do::Tell(Notice::log(log)),
            Do::Close,
        ]
    }
}

/// "version" or "versions", for the versions listed.
fn version_word(versions: &[u64]) -> &'static str {
    let mut v = versions.to_vec();
    v.sort_unstable();
    v.dedup();
    if v.len() == 1 {
        "version"
    } else {
        "versions"
    }
}

/// Versions as the person reads them: "1", "2 or 3", "1, 2 or 3".
fn listed(versions: &[u64]) -> String {
    let mut v = versions.to_vec();
    v.sort_unstable();
    v.dedup();
    let words: Vec<String> = v.iter().map(u64::to_string).collect();
    match words.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

/// The reader's state as the link's word gives it.
fn reader(state: ReaderState) -> Reader {
    match state {
        ReaderState::Ready => Reader::Ready,
        ReaderState::Away => Reader::Away,
        ReaderState::NfcOff => Reader::NfcOff,
        ReaderState::NfcStuck => Reader::NfcStuck,
    }
}

/// A `card` message (§8.2): the activation now, and how the one before ended. A card `in` that
/// takes another's place without `out` ended it by a reset when its cause says so; otherwise
/// the card left.
fn activation(link: &mut Link, card: Card) {
    let (number, kind, facts, cause) = match card {
        Card::In {
            card,
            cause,
            tag,
            atr,
            historical,
            limits,
            hi_layer_response,
        } => (
            card,
            Kind::Apdu { atr, limits },
            Facts {
                tag,
                historical,
                hi_layer_response,
            },
            cause,
        ),
        Card::Other { card, tag } => (
            card,
            Kind::Other {
                tech: tag.tech.name(),
            },
            Facts {
                tag,
                historical: None,
                hi_layer_response: None,
            },
            Cause::Arrived,
        ),
        Card::Out { card } => {
            if link.card.as_ref().is_some_and(|a| a.number == card) {
                link.card = None;
            }
            link.gone.entry(card).or_insert(Gone::Removed);
            return;
        }
    };
    if let Some(old) = link.card.take().filter(|a| a.number != number) {
        let how = match cause {
            Cause::Reset => Gone::Reset,
            Cause::Arrived => Gone::Removed,
        };
        link.gone.insert(old.number, how);
    }
    link.gone.remove(&number);
    link.card = Some(Activation {
        number,
        kind,
        uid: facts.tag.uid.clone(),
        facts: Some(Box::new(facts)),
    });
}

// ------------------------------------------------------------------------- over TLS

/// How long a write to the phone may take: one that takes longer is from a phone that no
/// longer reads, and the connection is given up.
const WRITE_LIMIT: Duration = Duration::from_secs(10);

/// How often the connection looks whether ApduStudio stops listening.
const POLL: Duration = Duration::from_millis(50);

/// How long a closing connection reads and drops what the phone still sends, until the phone
/// closes too: closed at once with bytes unread, the socket would be reset, and the phone might
/// read the reset rather than the last message.
const LINGER: Duration = Duration::from_secs(1);

/// The link's codec for the listener: each connection's course (`Connection`) over its TLS
/// stream, until it closes.
pub fn serve() -> Serve {
    Arc::new(|accepted: Accepted, host: &Host| over_tls(accepted, host))
}

/// The phones' links now, one per phone (§11.3): each is told, by a flag of its own, when a
/// new link of the same phone replaces it. And the phones told `bye` `closing` (§3.1).
#[derive(Clone, Default)]
pub struct Links {
    now: Arc<Mutex<HashMap<Fingerprint, Arc<AtomicBool>>>>,
    closed: Arc<Mutex<Vec<Fingerprint>>>,
}

impl Links {
    /// `phone` was told `bye` `closing`: the message went out.
    fn told_closing(&self, phone: Fingerprint) {
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(phone);
    }

    /// The phones told `bye` `closing` as ApduStudio stopped listening.
    pub fn closed(&self) -> Vec<Fingerprint> {
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `phone` links through the connection whose flag is `mine`: the link it had, if any, is
    /// told to end.
    fn link(&self, phone: Fingerprint, mine: &Arc<AtomicBool>) {
        let old = self
            .now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(phone, mine.clone());
        if let Some(old) = old.filter(|old| !Arc::ptr_eq(old, mine)) {
            old.store(true, Ordering::Relaxed);
        }
    }

    /// The connection whose flag is `mine` ended: it is no longer `phone`'s link, unless a new
    /// one replaced it already.
    fn gone(&self, phone: &Fingerprint, mine: &Arc<AtomicBool>) {
        let mut links = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if links.get(phone).is_some_and(|l| Arc::ptr_eq(l, mine)) {
            links.remove(phone);
        }
    }

    /// Whether this phone is linked.
    pub fn has(&self, phone: &Fingerprint) -> bool {
        self.now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(phone)
    }

    /// How many phones are linked.
    pub fn count(&self) -> usize {
        self.now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// Takes a connection out of `Links` when it ends, however it ends.
struct InLinks<'a> {
    links: &'a Links,
    phone: Fingerprint,
    mine: Arc<AtomicBool>,
}

impl Drop for InLinks<'_> {
    fn drop(&mut self) {
        self.links.gone(&self.phone, &self.mine);
    }
}

/// The PC's side as a connection sees it while ApduStudio listens.
struct Live<'a> {
    host: &'a Host,
    reach: &'a Reach,
    pc: String,
    /// Where the connection came in (`Reach::place`).
    place: String,
    /// This connection's number among those that wait for the person's answer.
    conn: u64,
}

impl Drop for Live<'_> {
    fn drop(&mut self) {
        // What the connection was to hear goes with it.
        self.host.pairings().ended(self.conn);
    }
}

/// The connections' numbers.
static CONNECTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Context for Live<'_> {
    fn paired(&self, phone: &Fingerprint) -> Option<String> {
        self.host.phones.device(phone)
    }

    fn pairing_open(&self, now: Instant) -> bool {
        self.host.pairings().is_open(now)
    }

    fn welcome(&self, version: u64) -> Welcome {
        Welcome {
            version,
            app: crate::app::APP_VERSION.into(),
            pc: self.pc.clone(),
            port: self.reach.port,
            addresses: addresses(&self.reach.addresses),
        }
    }

    fn place(&self) -> String {
        self.place.clone()
    }

    fn pair(&self, phone: &Fingerprint, device: &str, token: &[u8; 16], now: Instant) -> PairTurn {
        let turn = self.host.pairings().pair(*phone, token, self.conn, now);
        match turn {
            Turn::Ask {
                since,
                comparison,
                question,
            } => {
                let _ = self.host.asks.send(Ask {
                    device: device.into(),
                    fingerprint: *phone,
                    comparison,
                    question: Question::new(self.host.pairings.clone(), question),
                });
                PairTurn::Ask { since }
            }
            Turn::Retry { since } => PairTurn::Retry { since },
            Turn::Again { name } => PairTurn::Again { name },
            Turn::Wrong { third } => PairTurn::Wrong { third },
            Turn::TwoDevices => PairTurn::TwoDevices,
            Turn::NoPairing => PairTurn::NoPairing,
        }
    }

    fn withdraw(&self, phone: &Fingerprint) -> bool {
        self.host.pairings().withdraw(self.conn, phone)
    }
}

/// The PC's addresses for its `hello`: the IPv4 ones it listens on, the likeliest first, 4 at
/// most (§6.2).
fn addresses(listened: &[IpAddr]) -> Vec<String> {
    listened
        .iter()
        .filter(|a| a.is_ipv4())
        .take(4)
        .map(IpAddr::to_string)
        .collect()
}

/// A connection's course over TLS: read when the socket has something, tick when its
/// deadline comes, stop when ApduStudio stops listening. Once linked, the phone's reader
/// answers through the connection's `Wire`.
fn over_tls(accepted: Accepted, host: &Host) {
    let Accepted {
        tls,
        fingerprint,
        stop,
        first_message_by,
        unsettled,
        reach,
        ..
    } = accepted;
    let (tls, sock) = tls.into_parts();
    let _ = sock.set_write_timeout(Some(WRITE_LIMIT));
    // The driver waits on its own handle of the socket, without the lock the readers' calls
    // take to send.
    let Ok(watch) = sock.try_clone() else {
        return;
    };
    let place = match sock.local_addr() {
        Ok(local) => reach.place(local.ip()),
        Err(_) => "the network".into(),
    };
    let cx = Live {
        host,
        reach: &reach,
        place,
        pc: pc_name(),
        conn: CONNECTIONS.fetch_add(1, Ordering::Relaxed),
    };
    let wire = Arc::new(Wire::new(Io {
        c: Connection::new(fingerprint, first_message_by),
        out: Tls { tls, sock },
        todo: Vec::new(),
    }));
    let _ended = Ended(&wire);
    let mut course = Course::new(host, fingerprint, stop, unsettled);
    let mut lines = Lines::default();
    // What came with the handshake's last flight: a phone that sends its first message at
    // once may have it read with its Finished, and kept by TLS. The socket has nothing more
    // to say of it, and the phone waits for the PC's answer.
    {
        let mut guard = wire.io();
        let io = &mut *guard;
        let came = lines_held(&mut io.out.tls, false, &mut lines, &mut io.c, &cx);
        io.todo.extend(came);
    }
    loop {
        let mut guard = wire.io();
        let io = &mut *guard;
        if !course.turn(&wire, io, &cx) {
            return;
        }
        let now = Instant::now();
        let wait =
            io.c.deadline()
                .map_or(POLL, |by| by.saturating_duration_since(now).min(POLL));
        drop(guard);
        let ready = readable(&watch, wait);
        let mut guard = wire.io();
        let io = &mut *guard;
        io.todo.extend(match ready {
            Ok(false) => Vec::new(),
            Ok(true) => receive(
                &mut io.out.tls,
                &mut io.out.sock,
                &mut lines,
                &mut io.c,
                &cx,
            ),
            Err(_) => io.c.closed(),
        });
    }
}

/// A connection's course around its `Connection`, over TLS or in a transcript's replay (the
/// tests): what it does with what the connection gives, and what it learns from the rest of
/// ApduStudio (stopping listening, a newer link of the phone, the phone forgotten) and from
/// time.
struct Course<'a> {
    host: &'a Host,
    /// Raised when ApduStudio stops listening.
    stop: Arc<AtomicBool>,
    unsettled: Unsettled,
    /// The phone's reader, listed while the link is up; let go before the link's place.
    reader: AsReader<'a>,
    linked: InLinks<'a>,
}

impl<'a> Course<'a> {
    fn new(
        host: &'a Host,
        phone: Fingerprint,
        stop: Arc<AtomicBool>,
        unsettled: Unsettled,
    ) -> Course<'a> {
        Course {
            host,
            stop,
            unsettled,
            reader: AsReader {
                phones: &host.phones,
                phone,
                link: None,
            },
            linked: InLinks {
                links: &host.links,
                phone,
                mine: Arc::new(AtomicBool::new(false)),
            },
        }
    }

    /// Does what the connection gave, then what the rest of ApduStudio and time ask of it,
    /// until nothing is left to do now: false once the connection is closed.
    fn turn<C: Carrier>(&mut self, wire: &Arc<Wire<C>>, io: &mut Io<C>, cx: &Live) -> bool {
        let host = self.host;
        loop {
            for d in std::mem::take(&mut io.todo) {
                match d {
                    Do::Send(m) => {
                        if io.out.send(&m).is_err() {
                            // A phone that doesn't read, or a connection gone: nothing more to
                            // say on it. A request awaiting its response fails.
                            for d in io.c.closed() {
                                match d {
                                    Do::Finish(id, r) => wire.finish(id, r),
                                    Do::Tell(n) => {
                                        let _ = host.notes.send(n);
                                    }
                                    _ => {}
                                }
                            }
                            io.out.abort();
                            return false;
                        }
                        // It went out: the window says the phone was told.
                        if matches!(m, Pc::Bye(Bye::Closing)) {
                            host.links.told_closing(self.linked.phone);
                        }
                    }
                    Do::Settle => self.unsettled.settle(),
                    Do::Tell(n) => {
                        let _ = host.notes.send(n);
                    }
                    Do::Link => host.links.link(self.linked.phone, &self.linked.mine),
                    Do::Changed => wire.publish(&io.c),
                    Do::Finish(id, r) => wire.finish(id, r),
                    Do::Close => {
                        // A connection that ends gives its place back at once, not after
                        // lingering; its reader's calls fail at once too.
                        self.unsettled.settle();
                        wire.end();
                        io.out.close();
                        return false;
                    }
                }
            }
            // The phone's reader is listed once the link is up; a phone paired a moment ago
            // may not be among the paired phones yet: it is tried again.
            if io.c.linked() && self.reader.link.is_none() {
                self.reader.offer(wire);
            }
            io.todo = if self.stop.load(Ordering::Relaxed) {
                io.c.stop()
            } else if self.linked.mine.load(Ordering::Relaxed) {
                io.c.replaced()
            } else if self.reader.link.is_some() && !host.phones.is_paired(&self.linked.phone) {
                // Listed as a reader, then no longer paired: the person forgot it (§4.4).
                io.c.forgotten()
            } else {
                // While the person is asked, their answer or what ended the question; then
                // the deadline, which comes whatever the phone sends: a ping is due after the
                // PC's own silence, however much it receives.
                io.c.due(io.out.now(), || host.pairings().hear(cx.conn), cx)
            };
            if io.todo.is_empty() {
                return true;
            }
        }
    }
}

/// What carries a connection's messages, and tells its time: TLS over the phone's socket and
/// the system's clock; a transcript's replay brings lines and a clock of its own (the tests).
trait Carrier: Send + 'static {
    /// Sends a message, whole; an error when the phone no longer takes it.
    fn send(&mut self, m: &Pc) -> io::Result<()>;
    /// Closes after the last message, for the phone to read it.
    fn close(&mut self);
    /// Gives the connection up at once.
    fn abort(&mut self);
    /// The time now, as the connection counts it.
    fn now(&self) -> Instant;
}

/// A connection's TLS and its socket.
struct Tls {
    tls: ServerConnection,
    sock: TcpStream,
}

impl Carrier for Tls {
    fn send(&mut self, m: &Pc) -> io::Result<()> {
        send(&mut self.tls, &mut self.sock, m)
    }

    fn close(&mut self) {
        close(&mut self.tls, &mut self.sock);
    }

    fn abort(&mut self) {
        let _ = self.sock.shutdown(Shutdown::Both);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The connection and what carries it: the driver's, and a reader's call's while it sends a
/// request.
struct Io<C> {
    c: Connection,
    out: C,
    /// What the connection does next, in order: what a call's request gave that the call
    /// doesn't do itself.
    todo: Vec<Do>,
}

/// A linked phone's reader over its connection: the driver publishes the phone's reader and
/// card, and the requests' ends; a call sends its request itself, then waits for its end.
struct Wire<C> {
    io: Mutex<Io<C>>,
    seen: Mutex<Seen>,
    /// A request ended, the turn is free, or the link ended.
    news: Condvar,
}

#[derive(Default)]
struct Seen {
    view: View,
    gone: HashMap<u64, Gone>,
    /// The requests that ended, until their calls take them.
    done: HashMap<u64, Result<Reply, Failure>>,
    /// A call's request is on its way: the others wait their turn (§9.1).
    busy: bool,
    /// The command on its way, its connection's stop (§9.4), and when its call ends at the
    /// latest.
    current: Option<(u64, link::Stop, Instant)>,
    /// The commands sent: `show`'s `exchange` for a command whose caller gave none, from 1.
    exchanges: u64,
    ended: bool,
}

impl<C: Carrier> Wire<C> {
    fn new(io: Io<C>) -> Wire<C> {
        Wire {
            io: Mutex::new(io),
            seen: Mutex::default(),
            news: Condvar::new(),
        }
    }

    fn io(&self) -> MutexGuard<'_, Io<C>> {
        self.io.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The phone's reader and card changed.
    fn publish(&self, c: &Connection) {
        let mut seen = self.seen();
        seen.view = c.view();
        seen.gone = c.gone();
    }

    fn finish(&self, id: u64, r: Result<Reply, Failure>) {
        self.seen().done.insert(id, r);
        self.news.notify_all();
    }

    fn end(&self) {
        let mut seen = self.seen();
        seen.ended = true;
        seen.view = View::default();
        drop(seen);
        self.news.notify_all();
    }

    /// Sends a request, as `ask` makes it, when the turn comes, and waits for its end, `wait`
    /// at most from then. With `stop`, a command: none is sent once it is asked (§9.4), and
    /// `cancel` cancels it on its way.
    ///
    /// The turn comes once the call before ends, which its own `wait` bounds, or with the
    /// link's end. Its time is not this call's: counted from the call's start, a call that
    /// waited would give up before the connection's deadline for its request (§9.3), saying
    /// the phone didn't answer while the link still waits for it.
    fn request(
        &self,
        wait: Duration,
        stop: Option<&link::Stop>,
        ask: impl FnOnce(&mut Connection, &mut Seen, Instant) -> Result<(u64, Vec<Do>), Failure>,
    ) -> Result<Reply, Failure> {
        let stopped = || stop.is_some_and(link::Stop::asked);
        let mut seen = self.seen();
        while seen.busy && !seen.ended {
            if stopped() {
                return Err(Failure::Cancelled);
            }
            // Woken when the turn is given back; the look is for a stop meanwhile.
            seen = self
                .news
                .wait_timeout(seen, STOP_LOOK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if seen.ended {
            return Err(Failure::NotLinked);
        }
        seen.busy = true;
        drop(seen);
        let _turn = Busy(self);
        let until = Instant::now() + wait;
        let id = {
            let mut io = self.io();
            let io = &mut *io;
            // Under the lock `cancel` takes: a stop asked from now on finds the command sent.
            if stopped() {
                return Err(Failure::Cancelled);
            }
            let mut seen = self.seen();
            let now = io.out.now();
            let (id, todo) = ask(&mut io.c, &mut seen, now)?;
            seen.current = stop.map(|s| (id, s.clone(), until));
            drop(seen);
            put(io, todo);
            id
        };
        let mut seen = self.seen();
        loop {
            if let Some(r) = seen.done.remove(&id) {
                return r;
            }
            if seen.ended {
                return Err(Failure::Ended);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::NoResponse);
            }
            seen = self
                .news
                .wait_timeout(seen, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A call's turn on the wire, held while its request is on its way: given back however the
/// call ends.
struct Busy<'a, C: Carrier>(&'a Wire<C>);

impl<C: Carrier> Drop for Busy<'_, C> {
    fn drop(&mut self) {
        let mut seen = self.0.seen();
        seen.busy = false;
        seen.current = None;
        drop(seen);
        self.0.news.notify_all();
    }
}

/// Sends what a call's request or cancel gives, after what the driver has yet to do.
fn put<C: Carrier>(io: &mut Io<C>, todo: Vec<Do>) {
    for d in todo {
        match d {
            Do::Send(m) if io.todo.is_empty() => {
                if io.out.send(&m).is_err() {
                    // The driver ends the link, and the request with it.
                    io.todo = io.c.closed();
                }
            }
            d => io.todo.push(d),
        }
    }
}

/// Ends the wire however the driver returns: a call waiting fails at once.
struct Ended<'a, C: Carrier>(&'a Arc<Wire<C>>);

impl<C: Carrier> Drop for Ended<'_, C> {
    fn drop(&mut self) {
        self.0.end();
    }
}

impl<C: Carrier> PhoneLink for Wire<C> {
    fn view(&self) -> View {
        self.seen().view.clone()
    }

    fn gone(&self, number: u64) -> Gone {
        self.seen()
            .gone
            .get(&number)
            .copied()
            .unwrap_or(Gone::Removed)
    }

    fn transmit(
        &self,
        card: u64,
        command: &link::Command,
        wait: Duration,
        stop: &link::Stop,
    ) -> Result<Answer, Failure> {
        let reply = self.request(wait, Some(stop), |c, seen, now| {
            let words = &command.words;
            let exchange = words.exchange.unwrap_or_else(|| {
                seen.exchanges += 1;
                seen.exchanges
            });
            let from = words.by.unwrap_or(link::Origin::Person);
            let show = Show {
                name: clean_text(&words.name, codec::NAME_MAX),
                reads: words.reads,
                from,
                approved: words.approved,
                exchange,
            };
            c.command(card, command, show, now)
        })?;
        match reply {
            Reply::Answer(a) => Ok(a),
            Reply::Reset(_) => unreachable!("a command's reply is an answer"),
        }
    }

    fn reset(&self, card: u64, wait: Duration) -> Result<u64, Failure> {
        // A reset can't be cancelled (§9.4): it ends within its own time.
        match self.request(wait, None, |c, _, now| c.reset(card, now))? {
            Reply::Reset(number) => Ok(number),
            Reply::Answer(_) => unreachable!("a reset's reply is an activation"),
        }
    }

    fn cancel(&self, stop: &link::Stop) -> Duration {
        let mut left = Duration::ZERO;
        {
            let mut io = self.io();
            let io = &mut *io;
            let current = self.seen().current.clone();
            if let Some((id, of, until)) = current {
                if of.same(stop) {
                    let todo = io.c.cancel(id, io.out.now());
                    put(io, todo);
                    left = until.saturating_duration_since(Instant::now());
                }
            }
        }
        // A call waiting its turn sees its stop.
        self.news.notify_all();
        left
    }

    fn ended(&self) -> Option<String> {
        self.seen().ended.then(String::new)
    }
}

/// The phone's reader, listed among the readers while its link is up.
struct AsReader<'a> {
    phones: &'a Phones,
    phone: Fingerprint,
    link: Option<Arc<dyn PhoneLink>>,
}

impl AsReader<'_> {
    /// Lists the phone's reader as linked through `wire`, if the phone is among the paired
    /// ones now.
    fn offer<C: Carrier>(&mut self, wire: &Arc<Wire<C>>) {
        let link: Arc<dyn PhoneLink> = wire.clone();
        if self.phones.linked(&self.phone, link.clone()) {
            self.link = Some(link);
        }
    }
}

impl Drop for AsReader<'_> {
    fn drop(&mut self) {
        if let Some(link) = &self.link {
            self.phones.gone(&self.phone, link);
        }
    }
}

/// Reads what the socket has, and gives the connection each line it completes.
fn receive(
    tls: &mut ServerConnection,
    sock: &mut TcpStream,
    lines: &mut Lines,
    c: &mut Connection,
    cx: &dyn Context,
) -> Vec<Do> {
    let end = match tls.read_tls(sock) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            ) =>
        {
            return Vec::new()
        }
        Err(_) => return c.closed(),
    };
    lines_held(tls, end, lines, c, cx)
}

/// Gives the connection each line TLS holds; `end` once the socket has closed.
fn lines_held(
    tls: &mut ServerConnection,
    end: bool,
    lines: &mut Lines,
    c: &mut Connection,
    cx: &dyn Context,
) -> Vec<Do> {
    // A record that fails TLS's checks: rustls has queued its alert, which the close sends.
    if tls.process_new_packets().is_err() {
        return c.closed();
    }
    let now = Instant::now();
    let mut out = Vec::new();
    while !c.ended() {
        match lines.read(&mut tls.reader()) {
            Ok(Next::Line(line)) => out.extend(c.line(&line, now, cx)),
            Ok(Next::TooLong) => out.extend(c.too_long(cx)),
            Ok(Next::Closed) => out.extend(c.closed()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if end {
                    out.extend(c.closed());
                }
                break;
            }
            // The phone closed TCP without TLS's close_notify.
            Err(_) => out.extend(c.closed()),
        }
    }
    out
}

/// Writes a message and flushes it.
fn send(tls: &mut ServerConnection, sock: &mut TcpStream, m: &Pc) -> io::Result<()> {
    tls.writer().write_all(&m.encode())?;
    flush(tls, sock)
}

fn flush(tls: &mut ServerConnection, sock: &mut TcpStream) -> io::Result<()> {
    while tls.wants_write() {
        tls.write_tls(sock)?;
    }
    sock.flush()
}

/// TLS's `close_notify`, the sending side closed, then what the phone still sends read and
/// dropped until it closes too, for `LINGER` at most.
fn close(tls: &mut ServerConnection, sock: &mut TcpStream) {
    tls.send_close_notify();
    let _ = flush(tls, sock);
    let _ = sock.shutdown(Shutdown::Write);
    let end = Instant::now() + LINGER;
    let mut sink = [0u8; 4096];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || !matches!(readable(sock, left), Ok(true)) {
            break;
        }
        if !matches!(sock.read(&mut sink), Ok(1..)) {
            break;
        }
    }
}

/// Whether `sock` has bytes to read, or its end, within `within`. It waits on the socket
/// itself (`poll`, `WSAPoll`), never on a read with a time limit: Windows says a socket whose
/// read timed out is in a state it can't tell, and another thread's read can't be woken there.
fn readable(sock: &TcpStream, within: Duration) -> io::Result<bool> {
    let ms = i32::try_from(within.as_micros().div_ceil(1000)).unwrap_or(i32::MAX);
    poll_in(sock, ms)
}

#[cfg(unix)]
fn poll_in(sock: &TcpStream, ms: i32) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd {
        fd: sock.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd, valid for the call.
    match unsafe { libc::poll(&mut fd, 1, ms) } {
        -1 => {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(e)
            }
        }
        0 => Ok(false),
        _ => Ok(true),
    }
}

#[cfg(windows)]
fn poll_in(sock: &TcpStream, ms: i32) -> io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, SOCKET_ERROR, WSAPOLLFD};
    let mut fd = WSAPOLLFD {
        fd: sock.as_raw_socket() as usize,
        events: POLLRDNORM,
        revents: 0,
    };
    // SAFETY: one WSAPOLLFD, valid for the call.
    match unsafe { WSAPoll(&mut fd, 1, ms) } {
        SOCKET_ERROR => Err(io::Error::last_os_error()),
        0 => Ok(false),
        _ => Ok(true),
    }
}

/// The PC's name for the phones (`pc`, §6.2): its host name, cleaned, 64 characters at most;
/// "ApduStudio" when the system gives none.
pub fn pc_name() -> String {
    let name = clean_text(&host_name().unwrap_or_default(), codec::PC_MAX);
    if name.is_empty() {
        crate::app::APP_NAME.into()
    } else {
        name
    }
}

#[cfg(windows)]
fn host_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is writable for its length; the name ends with a zero within it, or
    // is cut to it.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Some(String::from_utf8_lossy(&buf[..end]).into_owned())
}

#[cfg(test)]
mod replay;
#[cfg(test)]
mod tests;
