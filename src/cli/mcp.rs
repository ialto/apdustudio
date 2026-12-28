// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli mcp`: the MCP server's tools. Its session holds the connection to the card
//! between the agent's calls, and a console engine for `eval`.
//!
//! When ApduStudio's window is open, the calls go to it through the local channel
//! (`mcp::channel`): the window serves them with a session of its own, to which it lends its
//! connection, and the person approves there the commands that don't only read. Without the
//! window, this program serves them, and only the commands that read go (`mcp::guard`),
//! with those of `--allow`, unless `--dangerously-allow-all-commands`.

use std::io::{self, BufReader};
use std::path::Path;

use serde_json::{json, Map, Value};

use super::*;
use crate::js::engine::Console;
use crate::js::host::Served;
use crate::mcp::guard::{self, Guard as Reading};
use crate::mcp::{self as protocol, channel, Reply, Tools};
use crate::reader::phone::card_info;
use crate::reader::stall::{self, Late, Stall};
use crate::reader::{Clearance, Contactless, Error, ReaderStatus};
use crate::scenario::parse_hex;

/// Serves MCP on the standard input and output until the input ends.
pub(super) fn serve_stdio(a: RunArgs, s: Serving, open: SystemOpener, err: &mut dyn Write) -> u8 {
    let _ = writeln!(
        err,
        "apdustudio-cli {}: MCP server on standard input and output{}{}",
        crate::app::APP_VERSION,
        if s.all {
            "; without the window, every command goes, one that writes, verifies a PIN or \
             authenticates too (--dangerously-allow-all-commands): a wrong PIN or key counts \
             against the card's tries, and can block it"
        } else {
            ""
        },
        if s.no_window {
            "; never through the window"
        } else {
            ""
        }
    );
    if !s.allow.is_empty() && !s.all {
        let _ = writeln!(
            err,
            "Commands allowed besides reading ones: {}",
            s.allow.join(", ")
        );
    }
    let permit = if s.all { Permit::All } else { Permit::Reading };
    let mut local = Local::new(a, permit, open);
    local.allowed = s.allow;
    let mut tools = Attaching::new(local, channel::default_name());
    tools.no_window = s.no_window;
    let input = Box::new(BufReader::new(std::io::stdin()));
    let output: protocol::Output = Arc::new(Mutex::new(std::io::stdout()));
    protocol::serve(input, output, &mut tools);
    tools.local.close();
    PASSED
}

/// Serves each call in the window when it is open, else with this program's session.
pub(crate) struct Attaching {
    local: Local,
    /// The channel's name.
    channel: String,
    /// The agent, as its client says (`initialize`).
    client: String,
    calls: u64,
    /// Whether the last call went to the window (None: no call yet).
    attached: Option<bool>,
    /// `--no-window`.
    no_window: bool,
}

impl Attaching {
    /// What `apdustudio-cli mcp` serves, attaching to the window of `channel` (tests): its
    /// own session has no reader.
    #[cfg(test)]
    pub(crate) fn for_test(channel: &str) -> Attaching {
        let local = Local::new(
            RunArgs::new(PathBuf::new()),
            Permit::Reading,
            Box::new(|| Err(Error::NoService)),
        );
        Attaching::new(local, channel.to_string())
    }

    fn new(local: Local, channel: String) -> Attaching {
        Attaching {
            local,
            channel,
            client: "An agent".into(),
            calls: 0,
            attached: None,
            no_window: false,
        }
    }
}

impl Attaching {
    /// What goes without the window, as `mcp` was started: reading commands, those of
    /// `--allow` too, or every one.
    fn without_window(&self) -> String {
        match (&self.local.permit, &self.local.allowed[..]) {
            (Permit::All, _) => "every command goes (--dangerously-allow-all-commands): one \
                                 that writes, verifies a PIN or authenticates too"
                .into(),
            (_, []) => "it sends reading commands only".into(),
            (_, allowed) => format!(
                "it sends reading commands, and those the person let go with --allow ({}), only",
                allowed.join(", ")
            ),
        }
    }
}

impl Tools for Attaching {
    fn client(&mut self, name: &str) {
        if !name.trim().is_empty() {
            self.client = name.trim().to_string();
        }
    }

    /// The rule the agent reads (`initialize`), as `mcp` was started: with the window, the
    /// person approves; without it, `--allow` lets some commands go, and
    /// `--dangerously-allow-all-commands` every one, which the agent must know.
    fn guard(&self) -> String {
        const OTHER: &str = "Any other command (one that writes, verifies a PIN or \
                             authenticates, whose counters can block a card, or a CCID escape \
                             command)";
        const CAREFUL: &str = "Nothing stops a command that writes, verifies a PIN or \
                               authenticates: a wrong PIN or key counts against the card's \
                               tries and can block it. Know what each command does before you \
                               send it, and ask the person when in doubt.";
        let all = matches!(self.local.permit, Permit::All);
        let allowed = self.local.allowed.join(", ");
        match (self.no_window, all, allowed.is_empty()) {
            (false, false, true) => crate::mcp::ASKED.to_string(),
            (false, false, false) => format!(
                "{OTHER} waits for the person's approval in ApduStudio's window. When the \
                 window isn't open, those the person let go with --allow ({allowed}) go too, \
                 and any other is refused."
            ),
            (false, true, _) => format!(
                "{OTHER} waits for the person's approval in ApduStudio's window. When the \
                 window isn't open, every command goes: the person started this server with \
                 --dangerously-allow-all-commands. {CAREFUL}"
            ),
            (true, false, true) => format!(
                "{OTHER} is refused: this server doesn't use ApduStudio's window, where the \
                 person would approve it (--no-window, or --demo)."
            ),
            (true, false, false) => format!(
                "{OTHER} is refused, but for those the person let go with --allow \
                 ({allowed}): this server doesn't use ApduStudio's window, where the person \
                 would approve the others (--no-window, or --demo)."
            ),
            (true, true, _) => format!(
                "Every other command goes too: the person started this server with \
                 --dangerously-allow-all-commands, without ApduStudio's window (--no-window, or \
                 --demo). {CAREFUL}"
            ),
        }
    }

    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply {
        if name == "reference" {
            // The same text wherever the session is served, and no reason to wake the window.
            return self.local.call(name, args, cancel);
        }
        let window = (!self.no_window)
            .then(|| channel::connect(&self.channel))
            .flatten();
        let Some(mut window) = window else {
            let mut r = self.local.call(name, args, cancel);
            if self.attached == Some(true) {
                let note = format!(
                    "(ApduStudio's window closed: apdustudio-cli serves the session again, \
                     with a connection of its own; {}.)",
                    self.without_window(),
                );
                r.note(&note, true);
            }
            self.attached = Some(false);
            return r;
        };
        if self.attached != Some(true) {
            // The window holds the readers now.
            self.local.close();
        }
        self.calls += 1;
        let id = format!("{}-{}", std::process::id(), self.calls);
        let (ch, cid) = (self.channel.clone(), id.clone());
        cancel.on_cancel(move || {
            if let Some(mut c) = channel::connect(&ch) {
                let _ = c.ask(&json!({ "cancel": cid }));
            }
        });
        let answer = window.ask(&json!({ "call": {
            "id": id,
            "tool": name,
            "arguments": args,
            "client": self.client,
        } }));
        cancel.clear_hook();
        let mut r = match answer {
            Ok(v) => Reply::from_json(&v["reply"]),
            Err(e) => Reply::error(format!(
                "ApduStudio's window didn't answer ({e}): it may have closed during the call."
            )),
        };
        if self.attached != Some(true) {
            r.note(
                "(ApduStudio's window is open: it serves the session, with its connection. The \
                 person sees your calls there, and approves the commands that don't only read.)",
                true,
            );
        }
        self.attached = Some(true);
        r
    }

    fn recover(&mut self) -> Option<String> {
        // The window keeps its own state: a panic there is answered by the window.
        self.local.recover()
    }
}

/// What the person answers when a command doesn't only read: Ok, or why not. Called on the
/// thread that serves the call, which waits for the answer. `script`: the `.apdu` script the
/// commands are in (asked once, before it runs), and how many times it runs; None: one
/// command, about to go. `to`: where they go, which the approval names.
pub(crate) type Ask = Arc<
    dyn Fn(Option<(&Path, u32)>, &Destination, &[Outgoing]) -> Result<(), String> + Send + Sync,
>;

/// Where commands go, for the person's approval: the reader, its card's ATR, and why the
/// connection takes no CCID escape command when it takes none (a phone's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Destination {
    pub(crate) reader: String,
    pub(crate) atr: Option<Vec<u8>>,
    pub(crate) no_escape: Option<String>,
    /// The connection's number (`CardLink::id`): what is allowed for the session holds for it.
    pub(crate) connection: Option<u64>,
}

impl Destination {
    /// The connection `link` to `reader`, whose card's ATR is `atr` (None: as the card says).
    pub(crate) fn of(reader: &str, atr: Option<Vec<u8>>, link: &dyn CardLink) -> Destination {
        Destination {
            reader: reader.to_string(),
            atr: atr.or_else(|| link.status().ok().map(|s| s.atr)),
            no_escape: link.refuses_escape(),
            connection: link.id(),
        }
    }
}

/// Refuses an escape command to a connection that takes none (a phone's), before anyone is
/// asked: the person would approve a command the reader can only refuse.
fn escape_refused(cmd: &Outgoing, to: Option<&Destination>) -> Result<(), String> {
    match to {
        Some(d) if cmd.target == Target::Reader => match &d.no_escape {
            Some(why) => Err(format!(
                "ApduStudio didn't send {}, {}, to {}: {why}",
                hex(&cmd.apdu),
                guard::name_with_code(cmd.target, &cmd.apdu, cmd.code),
                d.reader
            )),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// Which commands go.
#[derive(Clone)]
pub(crate) enum Permit {
    /// Those that read (no window).
    Reading,
    /// Every one (`--dangerously-allow-all-commands`).
    All,
    /// Those that read, and those the person approves (the window).
    Ask(Ask),
}

/// The window's settings that its agent's session uses (`Local::host`).
pub(crate) struct Hosted {
    pub(crate) libraries: Vec<PathBuf>,
    pub(crate) decoders: Vec<String>,
    pub(crate) trusted: Vec<String>,
    pub(crate) settings: runner::Settings,
}

/// What the window does with the lines of a call as they come (exchanges, messages).
pub(crate) type Watch = Box<dyn Fn(&str) + Send>;

/// The session's connection.
pub(crate) struct Card {
    pub(crate) name: String,
    pub(crate) link: Box<dyn CardLink>,
    pub(crate) atr: Option<Vec<u8>>,
    pub(crate) share: Share,
    pub(crate) proto: Proto,
    /// The protocol the card uses ("T1"), or "undefined".
    pub(crate) protocol: String,
    /// What the reader told of the card as it found it, a phone's (`CardLink::contactless`).
    pub(crate) contactless: Option<Contactless>,
}

/// The agent's session: this program's, or the window's, which lends it its connection for
/// each call (`lend`, `give_back`).
pub(crate) struct Local {
    /// The options of `mcp`: libraries, decoders, permissions.
    base: RunArgs,
    permit: Permit,
    open: SystemOpener,
    system: Option<Box<dyn CardSystem>>,
    card: Option<Card>,
    /// The registered decoders of the connection.
    decoding: Option<Decoding>,
    /// The connection the decoders started for (a lent one): its reader and ATR.
    decoded_for: Option<(String, Option<Vec<u8>>)>,
    console: Option<Console>,
    /// The session's exchanges, numbered from 1 (none in the window's: the window keeps them).
    exchanges: std::collections::VecDeque<crate::mcp::ExchangeEntry>,
    /// The exchanges no longer kept (the first ones), past `KEPT`.
    dropped: usize,
    watch: Option<Watch>,
    /// Reading commands trusted besides those of the settings (the tests').
    trusted: Vec<String>,
    /// The commands that go besides the reading ones (`--allow`).
    pub(super) allowed: Vec<String>,
    /// The stalled commands the agent was told of (`tell_stalls`).
    told: Vec<Stall>,
    /// The look at the stalled commands that `readers` listed, for `tell_stalls` to tell
    /// after its reply: the list and the notes under it then say the same.
    look: Option<StallLook>,
    /// The late answers of a look whose call panicked before telling them: the next look
    /// tells them.
    late_left: Vec<Late>,
    /// In the window's session, the calls the window lent its service for (`lend`): a stalled
    /// command sent outside them is the person's, which the window tells. None in
    /// `apdustudio-cli mcp`'s own session, all of whose commands are the agent's.
    lent: Option<Lending>,
}

/// The calls the window lent its service for, which the window keeps with the agent's session:
/// a session lost with its call (a panic) leaves them to the session after it.
#[derive(Clone, Default)]
pub(crate) struct Lending(Arc<Mutex<LentCalls>>);

impl Lending {
    /// Ends the call going on: `give_back` does, or the window when the session was lost with
    /// its call.
    pub(crate) fn end_call(&self) {
        let mut l = self.lock();
        if let Some(from) = l.now.take() {
            l.before.push((from, Instant::now()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LentCalls> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// When the window lent its service to the agent's session: the call going on, and the calls
/// before it that may still have a stalled command.
#[derive(Clone, Default)]
struct LentCalls {
    now: Option<Instant>,
    before: Vec<(Instant, Instant)>,
}

impl LentCalls {
    /// Whether the stalled command `s` was sent in a call the window lent its service for.
    fn sent(&self, s: &Stall) -> bool {
        self.now.is_some_and(|from| from <= s.since)
            || self
                .before
                .iter()
                .any(|(from, to)| (*from..=*to).contains(&s.since))
    }
}

/// What `readers` says of `n` paired phones ApduStudio doesn't list, not listening for them,
/// and how to list them: a line, or nothing for none.
fn unlisted_text(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => format!("1 phone is paired, but not listed: {NOT_LISTENING}\n"),
        n => format!("{n} phones are paired, but not listed: {NOT_LISTENING}\n"),
    }
}

/// Why a paired phone isn't listed, and what to do.
const NOT_LISTENING: &str = "ApduStudio's window isn't listening for phones. The person turns \
                             it on in the window: Phones..., Listen for the paired phones.";

/// One look at the commands the readers haven't answered (`Local::look_at_stalls`).
struct StallLook {
    /// Those the readers answered at last since the last look, each once.
    late: Vec<Late>,
    /// Those still unanswered.
    stalls: Vec<Stall>,
}

/// The default time limits of `run`, `eval` and `send`, in seconds.
const RUN_LIMIT: f64 = 300.0;
const EVAL_LIMIT: f64 = 60.0;
const SEND_LIMIT: f64 = 60.0;

impl Local {
    pub(super) fn new(base: RunArgs, permit: Permit, open: SystemOpener) -> Local {
        Local {
            base: RunArgs {
                origin: Origin::Agent,
                ..base
            },
            permit,
            open,
            system: None,
            card: None,
            decoding: None,
            decoded_for: None,
            console: None,
            exchanges: std::collections::VecDeque::new(),
            dropped: 0,
            watch: None,
            trusted: Vec::new(),
            allowed: Vec::new(),
            told: Vec::new(),
            look: None,
            late_left: Vec::new(),
            lent: None,
        }
    }

    /// The window's session: the person approves the commands that don't only read (`ask`),
    /// and the window shows the lines of each call as they come (`watch`). Its service and
    /// connection are the window's, lent for each call; its exchanges take the window's
    /// `numbers`. `lending` keeps the calls lent, the earlier sessions' included.
    pub(crate) fn window(ask: Ask, watch: Watch, numbers: Numbers, lending: Lending) -> Local {
        let mut l = Local::new(
            RunArgs::new(PathBuf::new()),
            Permit::Ask(ask),
            Box::new(|| Err(Error::NoService)),
        );
        l.base.numbers = numbers;
        l.watch = Some(watch);
        l.lent = Some(lending);
        l
    }

    /// The window gives its settings for a call: its library folders, decoders, the reading
    /// commands the person trusts, and how commands are sent (Follow 61xx / 6Cxx...).
    pub(crate) fn host(&mut self, h: Hosted) {
        let b = &mut self.base;
        let decoders = (h.libraries != b.libs) || (h.decoders != b.decoders);
        b.hosted = true;
        b.libs = h.libraries;
        b.decoders = h.decoders;
        b.follow_up = h.settings.follow_up;
        b.response_buffer = h.settings.response_buffer;
        b.no_time = h.settings.no_time;
        self.trusted = h.trusted;
        if decoders {
            // Started again with the next connection lent.
            self.decoded_for = None;
            self.decoding = None;
        }
    }

    /// The window lends its service and connection for a call.
    pub(crate) fn lend(&mut self, system: Option<Box<dyn CardSystem>>, card: Option<Card>) {
        let now = card.as_ref().map(|c| (c.name.clone(), c.atr.clone()));
        if now != self.decoded_for {
            self.decoding = card
                .as_ref()
                .and_then(|c| Decoding::start(&self.base, &c.name, c.atr.as_deref()));
        }
        self.decoded_for = now;
        self.system = system;
        self.card = card;
        if let Some(l) = &self.lent {
            l.lock().now = Some(Instant::now());
        }
    }

    /// And takes them back after the call, as the call left them.
    pub(crate) fn give_back(&mut self) -> (Option<Box<dyn CardSystem>>, Option<Card>) {
        self.decoded_for = self.card.as_ref().map(|c| (c.name.clone(), c.atr.clone()));
        if let Some(l) = &self.lent {
            l.end_call();
        }
        (self.system.take(), self.card.take())
    }

    /// Ends the connection, the card left as it is.
    pub(super) fn close(&mut self) {
        if let Some(c) = self.card.take() {
            let _ = c.link.disconnect(Disp::Leave);
        }
        self.decoding = None;
    }

    /// The smart card service, opened at the first need (and again after it failed).
    fn system(&mut self) -> Result<&mut Box<dyn CardSystem>, String> {
        if self.system.is_none() {
            self.system = Some((self.open)().map_err(card::error_text)?);
        }
        Ok(self.system.as_mut().expect("opened above"))
    }

    fn reader_names(&mut self) -> Result<Vec<String>, String> {
        let fresh = self.system.is_none();
        let mut names = self.system()?.readers();
        if let Err(e) = names {
            if !fresh && reader::stale_context(e) {
                // A context opened before the service stopped (Windows stops it when the last
                // reader goes, and starts it again with the next): a new one, once.
                self.system = None;
                names = self.system()?.readers();
            }
        }
        names.map_err(|e| {
            // The service may have stopped: open it again next time.
            self.system = None;
            card::error_text(e)
        })
    }

    /// The libraries' folders: `--lib`, then those set in the window.
    fn libraries(&self) -> Vec<PathBuf> {
        self.base
            .libs
            .iter()
            .cloned()
            .chain(saved_libraries(&self.base))
            .collect()
    }

    /// The reading commands: ISO/IEC 7816-4's, PC/SC's, and those the libraries declare, which
    /// go once the person trusts them.
    fn reading(&self) -> Reading {
        let trusted: Vec<String> = self
            .trusted
            .iter()
            .cloned()
            .chain(saved_trusted_reading(&self.base))
            .collect();
        let mut g = Reading::load(&self.libraries(), &trusted);
        g.allow(&self.allowed);
        g
    }

    /// How the guard of a call lets each of its card commands go, which `allowed` and a run's
    /// first check decide with the same `reading`: the guard's reading commands read; what
    /// `--allow` or `--dangerously-allow-all-commands` lets go is allowed; any other went
    /// because the person approved it in the window, for the call or for the session, as
    /// nothing else lets it go (phone link §9.5).
    fn judge(permit: &Permit, reading: &Reading) -> Judge {
        let all = matches!(permit, Permit::All);
        let reading = reading.clone();
        Arc::new(move |apdu: &[u8]| {
            if reading.reads(Target::Card, apdu) {
                Clearance::Reads
            } else if all || reading.reading(Target::Card, apdu).is_some() {
                Clearance::Allowed
            } else {
                Clearance::Approved
            }
        })
    }

    /// Ok when `cmd` may go: it reads, every command may (`--dangerously-allow-all-commands`), or the
    /// person approves it. `to` says where it goes, asked only for a command that doesn't read.
    fn allowed(
        permit: &Permit,
        reading: &Reading,
        cmd: &Outgoing,
        to: &mut dyn FnMut() -> Option<Destination>,
    ) -> Result<(), String> {
        if reading.reading(cmd.target, &cmd.apdu).is_some() {
            return Ok(());
        }
        let to = to();
        escape_refused(cmd, to.as_ref())?;
        match permit {
            Permit::All => Ok(()),
            Permit::Ask(ask) => ask(None, &to.unwrap_or_default(), std::slice::from_ref(cmd)),
            Permit::Reading => {
                let options = match (cmd.target, &cmd.apdu[..]) {
                    // The supplement's FF C2 carries a frame that isn't judged.
                    (Target::Card, [0xFF, 0xC2, ..]) => {
                        "apdustudio-cli mcp --allow \"FF C2\" lets this one go, and with it any \
                         frame to a contactless card, one that writes, locks or presents a \
                         password included"
                            .into()
                    }
                    (Target::Card, [cla, ins, ..]) => format!(
                        "apdustudio-cli mcp --allow \"{cla:02X} {ins:02X}\" lets this one go"
                    ),
                    _ => "apdustudio-cli mcp --dangerously-allow-all-commands lets every command go, a CCID \
                          escape command too"
                        .into(),
                };
                Err(format!(
                    "ApduStudio didn't send {}, {}: it isn't a reading command.{} Without \
                     ApduStudio's window, an agent sends reading commands only; in the window, \
                     the person approves the others. ({options}.)",
                    hex(&cmd.apdu),
                    guard::name_with_code(cmd.target, &cmd.apdu, cmd.code),
                    untrusted_note(reading, cmd),
                ))
            }
        }
    }

    /// Shows `line` in the window, if the window serves the session.
    fn show(&self, line: &str) {
        if let Some(w) = &self.watch {
            w(line);
        }
    }

    /// Connects to the reader `wanted` names (None: the first).
    fn connect_to(
        &mut self,
        wanted: Option<&str>,
        share: Share,
        proto: Proto,
    ) -> Result<String, String> {
        // The reader first: a wrong name keeps the connection there is.
        let names = self.reader_names()?;
        let name = pick_reader(&names, wanted)?;
        if let Some(s) = self.stalls().into_iter().find(|s| s.reader == name) {
            return Err(busy_text(&s, "connect can choose another reader meanwhile"));
        }
        self.close();
        let system = self.system()?;
        let link = system
            .connect(&name, share, proto)
            .map_err(|e| format!("{name}: {}", card::connect_error_text(&**system, &name, e)))?;
        let (atr, protocol, contactless) = card_state(link.as_ref());
        self.decoding = Decoding::start(&self.base, &name, atr.as_deref());
        let mut text = format!("{}.", card::connection_text(&name, share, &protocol));
        if let Some(atr) = atr.as_deref().filter(|a| !a.is_empty()) {
            text.push_str(&format!(
                "\nATR {}\n{}",
                hex(atr),
                decode::to_text(&decode::atr(atr), atr).trim_end()
            ));
        }
        if let Some(c) = &contactless {
            text.push_str(&format!("\n{}", contactless_text(c)));
        }
        self.card = Some(Card {
            name,
            link,
            atr,
            share,
            proto,
            protocol,
            contactless,
        });
        Ok(text)
    }

    /// With no connection, connects to the first reader; says so.
    fn ensure_card(&mut self) -> Result<Option<String>, String> {
        if self.card.is_some() {
            return Ok(None);
        }
        let text = self
            .connect_to(None, Share::Shared, Proto::Any)
            .map_err(|e| format!("No connection, and the first reader can't connect: {e}"))?;
        Ok(Some(format!(
            "{text}\n(The session had no connection: connect chooses another reader.)\n"
        )))
    }

    /// Records the exchanges of JSON lines (`--json`'s), numbered on from the session's. The
    /// window's session keeps none: the window does, with its own numbers (`watch`).
    fn record(&mut self, lines: &str, source: &str) {
        if self.watch.is_some() {
            return;
        }
        for l in lines.lines() {
            let Ok(v) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            if v.get("type").and_then(Value::as_str) != Some("exchange") {
                continue;
            }
            let Ok(record) = serde_json::from_value(v) else {
                continue;
            };
            let e = crate::mcp::ExchangeEntry {
                number: self.next_exchange() as u64,
                source: source.to_string(),
                record,
            };
            self.exchanges.push_back(e);
            if self.exchanges.len() > KEPT {
                self.exchanges.pop_front();
                self.dropped += 1;
            }
        }
    }

    // ------------------------------------------------------------------------ tools

    fn readers(&mut self) -> Result<Reply, String> {
        // The notes after the reply come from the same look: an answer that lands meanwhile is
        // told by the next call, not under a list that says its reader is busy.
        let look = self.look_at_stalls();
        let stalls = look.stalls.clone();
        self.look = Some(look);
        // Paired phones aren't readers while ApduStudio doesn't listen for them: said with the
        // list, or with PC/SC's error when there is no list.
        let unlisted = self.system().map_or(0, |s| s.unlisted_phones());
        let names = self.reader_names().map_err(|e| {
            format!("{e}\n{}", unlisted_text(unlisted))
                .trim_end()
                .to_string()
        })?;
        let system = self.system()?;
        let states: Vec<ReaderStatus> = system.reader_states(&names).unwrap_or_default();
        // What a phone told of the card on it: nothing is sent, no connection needed.
        let facts: Vec<Option<Contactless>> = names.iter().map(|n| system.contactless(n)).collect();
        // A phone's reader with no card state says why in words.
        let notes: Vec<Option<String>> = names.iter().map(|n| system.state_note(n)).collect();
        let connected = self.card.as_ref().map(|c| c.name.clone());
        let mut text = String::new();
        let mut list = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let st = states.iter().find(|s| &s.name == name);
            let present = st.and_then(|s| reader::card_present(s.state));
            let atr = st
                .filter(|_| present == Some(true))
                .map(|s| hex(&s.atr))
                .filter(|a| !a.is_empty());
            let card = match (present, &atr) {
                (Some(true), Some(a)) => format!("card, ATR {a}"),
                (Some(true), None) => "card".into(),
                (Some(false), _) => "no card".into(),
                // A phone's reader says why; Windows' while a Direct connection holds the reader.
                (None, _) if st.is_some() => notes[i]
                    .clone()
                    .unwrap_or_else(|| "state unavailable".into()),
                _ => "state unknown".into(),
            };
            let here = connected.as_deref() == Some(name.as_str());
            let stalled = stalls.iter().find(|s| &s.reader == name);
            let busy = stalled
                .map(|s| {
                    format!(
                        ", busy: it hasn't answered {}, sent {} ago",
                        s.what,
                        card::waited_text(s.since.elapsed())
                    )
                })
                .unwrap_or_default();
            text.push_str(&format!(
                "{i}  {name}  ({card}{busy}){}\n",
                if here { "  <- connected" } else { "" }
            ));
            let contactless = facts[i].as_ref().filter(|_| present == Some(true));
            if let Some(c) = contactless {
                text.push_str(&format!(
                    "   Contactless: {}; {}\n",
                    card_info::line(c),
                    contactless_values(c)
                ));
            }
            let mut reader = json!({ "number": i, "name": name, "card": present, "atr": atr, "contactless": contactless.map(contactless_json), "connected": here, "busy": stalled.is_some() });
            if let Some(s) = stalled {
                reader["unanswered"] = json!(s.what);
                reader["sent_ago"] = json!(card::waited_text(s.since.elapsed()));
            }
            list.push(reader);
        }
        if names.is_empty() {
            text.push_str("No reader.\n");
        }
        text.push_str(&unlisted_text(unlisted));
        let reading = self.reading();
        if !reading.declared.is_empty() {
            text.push_str(&format!(
                "\nThe libraries declare {} reading command(s):\n",
                reading.declared.len()
            ));
            for d in &reading.declared {
                text.push_str(&format!(
                    "  {}{}\n",
                    d.name,
                    if d.trusted {
                        ""
                    } else {
                        "  (not trusted yet: until the person trusts it in ApduStudio's \
                         window, when approving one of its commands, it waits for their approval \
                         like any other command)"
                    }
                ));
            }
        }
        if !reading.allowed.is_empty() {
            text.push_str("\nThe person allows these commands too (--allow):\n");
            for d in &reading.allowed {
                text.push_str(&format!("  {}\n", d.text()));
            }
        }
        for p in &reading.problems {
            text.push_str(&format!("\nA library's {}: {p}\n", guard::FILE_NAME));
        }
        let declared: Vec<Value> = reading
            .declared
            .iter()
            .map(|d| json!({ "name": d.name, "trusted": d.trusted }))
            .collect();
        let allowed: Vec<String> = reading.allowed.iter().map(|d| d.text()).collect();
        let problems: Vec<String> = reading
            .problems
            .iter()
            .map(|p| format!("A library's {}: {p}", guard::FILE_NAME))
            .collect();
        Ok(Reply {
            text: text.trim_end().to_string(),
            data: Some(json!({
                "readers": list,
                "declared": declared,
                "allowed": allowed,
                "problems": problems,
            })),
            error: false,
        })
    }

    fn connect(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        // In any case: as the answers write them ("T1") or the API does ("t1").
        let share = text(args, "share")?.map_or(Ok(Share::Shared), str::parse)?;
        let proto = text(args, "protocol")?.map_or(Ok(Proto::Any), str::parse)?;
        let wanted = text(args, "reader")?.map(str::to_string);
        let text = self.connect_to(wanted.as_deref(), share, proto)?;
        let c = self.card.as_ref().expect("connected above");
        let mut data = json!({
            "reader": c.name,
            "atr": c.atr.as_deref().map(hex),
            "share": c.share.label(),
            "protocol": c.protocol,
        });
        if let Some(atr) = c.atr.as_deref().filter(|a| !a.is_empty()) {
            data["decoded"] = json!(decode::to_text(&decode::atr(atr), atr).trim_end());
        }
        data["contactless"] = json!(c.contactless.as_ref().map(contactless_json));
        Ok(Reply {
            text,
            data: Some(data),
            error: false,
        })
    }

    fn disconnect(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        let disp = disposition(text(args, "disposition")?)?;
        if let Some(s) = self.card.as_ref().and_then(|c| c.link.stall()) {
            return Err(busy_text(
                &s,
                "the connection can't end before the reader answers, and connect can choose \
                 another reader meanwhile",
            ));
        }
        let Some(c) = self.card.take() else {
            return Ok(Reply::text("The session has no connection."));
        };
        self.decoding = None;
        let name = c.name.clone();
        match c.link.disconnect(disp) {
            Ok(()) => Ok(Reply::text(readers::disconnected_text(&name, disp))),
            Err((link, e)) => {
                let text = card::link_error_text(link.as_ref(), e);
                self.card = Some(Card { link, ..c });
                Err(format!("{name}: {text}"))
            }
        }
    }

    fn send(&mut self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Reply, String> {
        let command = text(args, "command")?.ok_or("send needs a command, in hex")?;
        let limit = limit(args, SEND_LIMIT)?;
        let apdu = parse_hex(command).map_err(|e| {
            format!(
                "the command {}",
                match e {
                    scenario::HexError::NotHex => "isn't hexadecimal",
                    scenario::HexError::Incomplete => "has an odd number of hex digits",
                }
            )
        })?;
        if apdu.is_empty() {
            return Err("the command is empty".into());
        }
        let target = match text(args, "to")? {
            None | Some("card") => Target::Card,
            Some("reader") => Target::Reader,
            Some(v) => return Err(format!("to is card or reader: {v}")),
        };
        let code = match number(args, "code")? {
            Some(n) if (0.0..=f64::from(u32::MAX)).contains(&n) && n.fract() == 0.0 => {
                Some(n as u32)
            }
            Some(n) => return Err(format!("code is a whole number from 0 to 0xFFFFFFFF: {n}")),
            None => None,
        };
        // In the window, its Follow 61xx / 6Cxx box.
        let follow_up =
            flag(args, "follow_up")?.unwrap_or(!self.base.hosted || self.base.follow_up);
        let out = Outgoing {
            target,
            apdu: apdu.clone(),
            follow_up: Some(follow_up),
            code,
            ..Outgoing::default()
        };
        // Connected first: the approval names the reader and the card it goes to.
        let connected = self.ensure_card()?;
        let reading = self.reading();
        let card = self.card.as_mut().expect("connected above");
        let mut to = || {
            Some(Destination::of(
                &card.name,
                card.atr.clone(),
                card.link.as_ref(),
            ))
        };
        Self::allowed(&self.permit, &reading, &out, &mut to)?;
        let (mut session, _) = Session::start("agent", 1, settings(&self.base));
        session.sent_as(self.base.origin, self.base.numbers.clone());
        session.within(Some(Duration::from_secs_f64(limit)));
        session.judged_by(Some(Self::judge(&self.permit, &reading)));
        let watchdog = cancel.after(Duration::from_secs_f64(limit));
        let (ex, done) = session.send(&out, Some(card.link.as_mut()), &mut |_| {});
        drop(watchdog);
        let number = self.next_exchange();
        let line = exchange_json(1, &done, "", None, None, None, self.base.hosted);
        self.show(&line);
        self.record(&line, "send");
        let mut data = json!({ "number": number, "command": hex(&apdu) });
        let mut notes = Vec::new();
        if let Some(c) = &connected {
            notes.push(c.trim_end().to_string());
        }
        let mut text = connected.unwrap_or_default();
        if let Outcome::Sent { legs, .. } = &done.outcome {
            if !legs.is_empty() {
                for l in legs {
                    text.push_str(&format!("> {}\n< {}\n", hex(&l.sent), hex(&l.reply)));
                }
                text.push_str("The whole answer:\n");
                data["legs"] = legs
                    .iter()
                    .map(|l| json!({ "sent": hex(&l.sent), "reply": hex(&l.reply) }))
                    .collect();
            } else {
                text.push_str(&format!("> {}\n", hex(&apdu)));
            }
        }
        match &ex.reply {
            Err(e) => {
                text.push_str(&format!("No answer: {e}"));
                data["error"] = json!(format!("No answer: {e}"));
                if cancel.timed_out() {
                    let note = format!(
                        "The command passed its time limit ({limit} s): timeout sets another."
                    );
                    text.push_str(&format!("\n{note}"));
                    notes.push(note);
                }
                if !notes.is_empty() {
                    data["notes"] = json!(notes);
                }
                return Ok(Reply {
                    text,
                    data: Some(data),
                    error: true,
                });
            }
            Ok(r) => {
                text.push_str(&format!(
                    "< {}  ({})\n",
                    hex(r),
                    runner::time_taken(ex.took)
                ));
                data["response"] = json!(hex(r));
                data["ms"] = json!(protocol::millis(ex.took));
                if target == Target::Card {
                    if let Some((a, b, meaning)) = crate::iso::sw_of(r) {
                        let m = meaning.unwrap_or_else(|| "not defined by ISO/IEC 7816-4".into());
                        // A class FF command is the reader's to carry out (PC/SC part 3).
                        let whose = if apdu.first() == Some(&0xFF) {
                            ", the reader's, not the card's (a class FF command)"
                        } else {
                            ""
                        };
                        text.push_str(&format!("Status word {a:02X}{b:02X}{whose}: {m}\n"));
                        data["sw"] = json!(format!("{a:02X}{b:02X}"));
                        data["meaning"] = json!(m);
                        data["data"] = json!(hex(&r[..r.len() - 2]));
                    }
                    let c = decode::to_text(&decode::command(&apdu), &apdu);
                    text.push_str(&format!("\nCommand:\n{c}"));
                    let resp = decode::to_text(&decode::response_to(Some(&apdu), r), r);
                    text.push_str(&format!("\nAnswer:\n{resp}"));
                    data["decoded"] = json!({
                        "command": c.trim_end(),
                        "answer": resp.trim_end(),
                    });
                }
            }
        }
        if let Some(d) = self.decoding.as_mut() {
            let mut told = Vec::new();
            let trees = d.trees(&done, None, &mut |label, t| {
                told.push(format!("{label}: {t}"))
            });
            let mut by = Vec::new();
            for t in trees {
                text.push_str(&format!(
                    "\nDecoded by {}\n",
                    tree_text(Some(&t.by), &t.source, &t.tree)
                ));
                by.push(json!({ "by": t.by, "tree": tree_text(None, &t.source, &t.tree) }));
            }
            if !by.is_empty() {
                data["decoders"] = json!(by);
            }
            for n in told {
                text.push_str(&format!("\n{n}"));
                notes.push(n);
            }
        }
        if !notes.is_empty() {
            data["notes"] = json!(notes);
        }
        Ok(Reply {
            text: text.trim_end().to_string(),
            data: Some(data),
            error: false,
        })
    }

    fn describe(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        let path = PathBuf::from(text(args, "script")?.ok_or("describe needs a script")?);
        if !path.is_file() {
            return Err(format!("can't read {}: no such file", path.display()));
        }
        if is_js(&path) {
            let mut a = self.base.clone();
            a.file = path.clone();
            let (meta, fields) = engine::describe(&path, js_options(&a))?;
            let mut text = format!("{} (JavaScript)\n", path.display());
            if !meta.description.is_empty() {
                text.push_str(&format!("{}\n", meta.description));
            }
            if !meta.readers.is_empty() {
                text.push_str(&format!(
                    "Readers: {} (the first is the connected card; give the others with run's readers)\n",
                    meta.readers.join(", ")
                ));
            }
            let mut params = Vec::new();
            if fields.is_empty() {
                text.push_str("No parameter.\n");
            } else {
                text.push_str("Parameters (run's params):\n");
            }
            for f in &fields {
                let default = f
                    .default
                    .as_deref()
                    .map(|d| format!(", default {d}"))
                    .unwrap_or_default();
                text.push_str(&format!(
                    "  {}: {} ({}{default})\n",
                    f.name,
                    f.label,
                    f.hint()
                ));
                params.push(json!({ "name": f.name, "label": f.label, "kind": f.hint(), "default": f.default }));
            }
            return Ok(Reply {
                text: text.trim_end().to_string(),
                data: Some(json!({
                    "description": meta.description,
                    "readers": meta.readers,
                    "params": params,
                })),
                error: false,
            });
        }
        let sc =
            scenario::load(&path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
        let mut text = format!(
            "{} (.apdu script, {} commands)\n",
            path.display(),
            sc.commands.len()
        );
        if let Some(atr) = &sc.atr_expected {
            text.push_str(&format!("For the ATR {atr}\n"));
        }
        let reading = self.reading();
        for (i, c) in sc.commands.iter().enumerate() {
            let step = c.description.trim();
            let step = if step.is_empty() {
                String::new()
            } else {
                format!("  ({step})")
            };
            let expect = c
                .expected
                .as_deref()
                .map(|e| format!(", expects {e}"))
                .unwrap_or_default();
            let asks = match parse_hex(&c.text) {
                Ok(b) if reading.reading(c.target, &b).is_some() => "",
                _ => "  [not reading: needs the person's approval]",
            };
            text.push_str(&format!(
                "{}. {} {}{expect}{step}{asks}\n",
                i + 1,
                c.target.keyword(),
                c.text
            ));
        }
        Ok(Reply::text(text.trim_end()))
    }

    fn run(&mut self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Reply, String> {
        let path = PathBuf::from(text(args, "script")?.ok_or("run needs a script")?);
        let mut a = self.base.clone();
        a.file = path.clone();
        a.json = true;
        a.no_input = true;
        a.params = strings(args, "params")?;
        a.aliased = strings(args, "readers")?;
        if let Some(n) = number(args, "iterations")? {
            if n < 1.0 || n.fract() != 0.0 {
                return Err(format!("iterations is a whole number from 1: {n}"));
            }
            a.iterations = n as u32;
        }
        let limit = limit(args, RUN_LIMIT)?;
        a.limit = Some(Duration::from_secs_f64(limit));
        if !path.is_file() {
            return Err(format!("can't read {}: no such file", path.display()));
        }
        // What the script can't take is said, as the terminal's apdustudio-cli does.
        if is_js(&path) {
            first_reader(&a, &js_options(&a)).map_err(|e| e.replace("--reader ", "readers: "))?;
        } else if !a.params.is_empty() || !a.aliased.is_empty() {
            return Err("params and readers are for JavaScript scripts (.js)".into());
        }
        let reading = self.reading();
        let permit = self.permit.clone();
        let sc = if is_js(&path) {
            None
        } else {
            let sc =
                scenario::load(&path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
            if sc.commands.is_empty() {
                return Err(format!("{} has no command.", path.display()));
            }
            let others: Vec<Outgoing> = sc
                .commands
                .iter()
                .filter(|c| !c.incomplete())
                .filter_map(|c| {
                    Some(Outgoing {
                        target: c.target,
                        apdu: parse_hex(&c.text).ok()?,
                        ..Outgoing::default()
                    })
                })
                .filter(|o| reading.reading(o.target, &o.apdu).is_none())
                .collect();
            if !others.is_empty() {
                match &permit {
                    Permit::All | Permit::Ask(_) => {}
                    Permit::Reading => {
                        let list: Vec<String> = others
                            .iter()
                            .map(|o| format!("  {} {}", o.target.keyword(), hex(&o.apdu)))
                            .collect();
                        return Err(format!(
                            "ApduStudio didn't run {}: these commands aren't reading commands, \
                             and without ApduStudio's window an agent sends reading commands \
                             only (in the window, the person approves the others; \
                             apdustudio-cli mcp --allow \"CLA INS\" lets more go):\n{}",
                            path.display(),
                            list.join("\n")
                        ));
                    }
                }
            }
            Some((sc, others))
        };
        let connected = self.ensure_card()?;
        // The person approves the script's commands for the card it runs on, once.
        if let Some((_, others)) = &sc {
            let c = self.card.as_ref().expect("connected above");
            let to = Destination::of(&c.name, c.atr.clone(), c.link.as_ref());
            for o in others {
                escape_refused(o, Some(&to))
                    .map_err(|e| format!("ApduStudio didn't run {}: {e}", path.display()))?;
            }
            if let (false, Permit::Ask(ask)) = (others.is_empty(), &permit) {
                ask(Some((&path, a.iterations)), &to, others)
                    .map_err(|e| format!("ApduStudio didn't run {}: {e}", path.display()))?;
            }
        }
        let sc = sc.map(|(sc, _)| sc);
        // The service may have stopped since the connection (readers failed): open it again.
        let system = match self.system.take() {
            Some(s) => s,
            None => (self.open)().map_err(|e| {
                format!(
                    "The smart card service can't be opened: {}",
                    card::error_text(e)
                )
            })?,
        };
        let card = self.card.take().expect("connected above");
        a.share = card.share;
        a.proto = card.proto;
        let c = Connected {
            name: card.name.clone(),
            link: card.link,
            atr: card.atr.clone(),
            system,
        };
        let mut out = Watched::new(self.watch.as_ref());
        let mut err = Vec::new();
        let watchdog = cancel.after(Duration::from_secs_f64(limit));
        let judge = Self::judge(&permit, &reading);
        let (ran, system, link) = match &sc {
            None => {
                let check = |o: &Outgoing, to: &mut dyn FnMut() -> Option<Destination>| {
                    Self::allowed(&permit, &reading, o, to)
                };
                let lent = Lent {
                    journal: None,
                    input: None,
                    guard: Some(&check),
                    judge: Some(judge),
                    cancel: Some(cancel),
                };
                let (code, system, link) =
                    run_js_on(&a, js_options(&a), c, lent, &mut out, &mut err);
                (Ok(code), system, link)
            }
            Some(sc) => {
                let (ran, system, link) =
                    run_apdu_on(&a, sc, c, None, &mut out, Some((cancel, judge)));
                (ran, system, Some(link))
            }
        };
        drop(watchdog);
        self.system = Some(system);
        match link {
            Some(link) => {
                // A script may have connected again (reconnect()): the card says how it is now,
                // unless it can't (its reader busy, say). Then the card's facts stay those read
                // last, as its ATR does: both of the card the connection was last seen with.
                let (atr, protocol, contactless) = match card_state(link.as_ref()) {
                    (Some(a), p, c) => (Some(a), p, c),
                    (None, ..) => (
                        card.atr.clone(),
                        card.protocol.clone(),
                        card.contactless.clone(),
                    ),
                };
                self.card = Some(Card {
                    link,
                    atr,
                    protocol,
                    contactless,
                    ..card
                })
            }
            None => self.decoding = None,
        }
        let code = ran?;
        let lines = String::from_utf8_lossy(&out.kept).into_owned();
        self.record(&lines, &crate::mcp::exchange_source("run", args));
        // The structured part holds the lines too, as objects: a client may give the agent
        // that part alone.
        let mut data = json!({ "exit": code, "lines": json_lines(&lines) });
        let mut notes = Vec::new();
        if let Some(c) = &connected {
            notes.push(c.trim_end().to_string());
        }
        let mut text = connected.unwrap_or_default();
        text.push_str(&lines);
        let err = String::from_utf8_lossy(&err);
        if !err.trim().is_empty() {
            text.push_str(&format!("\n{}", err.trim_end()));
            data["errors"] = json!(err.trim_end());
        }
        if cancel.timed_out() {
            let note = format!("The run passed its time limit ({limit} s): timeout sets another.");
            text.push_str(&format!("\n{note}"));
            notes.push(note);
        }
        if !notes.is_empty() {
            data["notes"] = json!(notes);
        }
        Ok(Reply {
            text: text.trim_end().to_string(),
            data: Some(data),
            error: code == NOT_RUN || code == SCRIPT_ERROR,
        })
    }

    fn eval(&mut self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Reply, String> {
        let code = text(args, "code")?.ok_or("eval needs code")?.to_string();
        let limit = limit(args, EVAL_LIMIT)?;
        let mut a = self.base.clone();
        a.file = PathBuf::from("console");
        a.json = true;
        a.no_input = true;
        if self.console.as_ref().is_none_or(|c| !c.eval(&code)) {
            // None yet, or it ended: a new one.
            // An MCP client may start the server in `/`, as Finder starts the window.
            let dir = crate::settings::start_folder();
            let console = engine::console(&dir, js_options(&a));
            if !console.eval(&code) {
                return Err("the console's engine can't start".into());
            }
            self.console = Some(console);
        }
        let reading = self.reading();
        let permit = self.permit.clone();
        let check = |o: &Outgoing, to: &mut dyn FnMut() -> Option<Destination>| {
            Self::allowed(&permit, &reading, o, to)
        };
        let (link, conn, atr, protocol, contactless) = match self.card.take() {
            Some(c) => (
                Some(c.link),
                Conn {
                    name: c.name,
                    share: c.share,
                    proto: c.proto,
                },
                c.atr,
                c.protocol,
                c.contactless,
            ),
            None => (
                None,
                Conn {
                    name: "(no connection: connect first)".into(),
                    share: Share::Shared,
                    proto: Proto::Any,
                },
                None,
                "undefined".into(),
                None,
            ),
        };
        let system = self
            .system
            .take()
            .or_else(|| (self.open)().ok())
            .unwrap_or_else(|| Box::new(Absent));
        let (mut session, _) = Session::start("console", 1, settings(&a));
        session.sent_as(a.origin, a.numbers.clone());
        session.within(Some(Duration::from_secs_f64(limit)));
        session.judged_by(Some(Self::judge(&self.permit, &reading)));
        let mut out = Watched::new(self.watch.as_ref());
        let mut err = Vec::new();
        let console = self.console.as_ref().expect("started above");
        let mut t = Terminal {
            args: &a,
            session,
            system,
            link,
            readers: Readers::new(conn),
            used: Vec::new(),
            input: None,
            out: &mut out,
            err: &mut err,
            journal: None,
            printed: 0,
            iteration: 1,
            step: String::new(),
            decoding: self.decoding.take(),
            guard: Some(&check),
        };
        cancel.on_cancel(console.handle.stopper());
        let watchdog = cancel.after(Duration::from_secs_f64(limit));
        let served = host::serve_until(&console.handle.requests, &mut t);
        drop(watchdog);
        cancel.clear_hook();
        let Terminal {
            system,
            link,
            readers: mut others,
            decoding,
            ..
        } = t;
        for e in others.close(Disp::Leave) {
            err.extend(format!("Disconnect: {e}\n").into_bytes());
        }
        self.system = Some(system);
        self.decoding = decoding;
        if let Some(link) = link {
            let name = others.name(None).unwrap_or_default();
            let (atr, protocol, contactless) = match card_state(link.as_ref()) {
                (Some(a), p, c) => (Some(a), p, c),
                (None, ..) => (atr, protocol, contactless),
            };
            self.card = Some(Card {
                name,
                link,
                atr,
                share: conn_share(&others),
                proto: conn_proto(&others),
                protocol,
                contactless,
            });
        } else {
            self.decoding = None;
        }
        let mut lines = String::from_utf8_lossy(&out.kept).into_owned();
        self.record(&lines, "eval");
        let (value, error) = match served {
            Served::Evaluated(Ok(v)) => (
                json!({ "type": "value", "value": v.as_deref().unwrap_or("undefined") }),
                false,
            ),
            Served::Evaluated(Err(e)) => {
                let e = if cancel.timed_out() {
                    format!(
                        "{e}\nThe code passed its time limit ({limit} s): timeout sets another."
                    )
                } else {
                    e
                };
                (json!({ "type": "error", "message": e }), true)
            }
            Served::Finished(end) => {
                self.console = None;
                let why = match end {
                    End::NotStarted(w) => w,
                    End::Failed { message, .. } => message,
                    End::Done | End::Stopped => "it ended".into(),
                };
                (
                    json!({ "type": "error", "message": format!(
                        "The console's engine stopped: {why}. The next call starts a new one, \
                         without the variables of the earlier ones."
                    ) }),
                    true,
                )
            }
        };
        self.show(&value.to_string());
        // The structured part: the value, and the lines before it as objects.
        let mut data = value.clone();
        data["lines"] = json!(json_lines(&lines));
        lines.push_str(&format!("{value}\n"));
        let err = String::from_utf8_lossy(&err);
        if !err.trim().is_empty() {
            lines.push_str(err.trim_end());
            data["errors"] = json!(err.trim_end());
        }
        Ok(Reply {
            text: lines.trim_end().to_string(),
            data: Some(data),
            error,
        })
    }

    /// The commands ApduStudio stopped waiting for that the readers haven't answered: the
    /// service's, and the connection's.
    fn stalls(&self) -> Vec<Stall> {
        let mut stalls = self.system.as_ref().map(|s| s.stalls()).unwrap_or_default();
        if let Some(s) = self.card.as_ref().and_then(|c| c.link.stall()) {
            if !stalls.contains(&s) {
                stalls.push(s);
            }
        }
        stalls
    }

    /// Whether a stalled command is the agent's: in the window, one its calls sent; else any.
    fn agents(&self) -> impl Fn(&Stall) -> bool {
        let lent = self.lent.as_ref().map(|l| l.lock().clone());
        move |s| lent.as_ref().is_none_or(|l| l.sent(s))
    }

    /// One look at the stalled commands: the service's, those still unanswered and those of
    /// the agent answered at last read at once, then the connection's. A command the
    /// connection's read no longer finds is answered: the next look tells it. In the window,
    /// the person's late answers stay for the window to tell.
    fn look_at_stalls(&mut self) -> StallLook {
        let agents = self.agents();
        let looked = self.system.is_some();
        let (mut stalls, now) = self
            .system
            .as_mut()
            .map(|s| s.look_at_stalls(&agents))
            .unwrap_or_default();
        if let Some(s) = self.card.as_ref().and_then(|c| c.link.stall()) {
            if !stalls.contains(&s) {
                stalls.push(s);
            }
        }
        // A call before that left no command unanswered has nothing more to tell.
        if let Some(l) = self.lent.as_ref().filter(|_| looked) {
            l.lock()
                .before
                .retain(|(from, to)| stalls.iter().any(|s| (*from..=*to).contains(&s.since)));
        }
        let mut late = std::mem::take(&mut self.late_left);
        late.extend(now);
        StallLook { late, stalls }
    }

    /// Tells the agent, after the reply `r`, of a command ApduStudio stopped waiting for in
    /// this call (or in one whose reply the client didn't take), once, and of those the readers
    /// answered at last: as `readers` saw them, when it listed them. In the window, the
    /// person's commands are the window's to tell: `readers` marks their readers busy, and a
    /// call that needs one says it is busy.
    fn tell_stalls(&mut self, r: &mut Reply, cancel: &Cancel) {
        let StallLook { late, stalls } = match self.look.take() {
            Some(look) => look,
            None => self.look_at_stalls(),
        };
        self.told.retain(|t| stalls.contains(t));
        // The client gets no reply to a call it cancelled: the next one tells it.
        let replied = !cancel.cancelled() || cancel.timed_out();
        let mut notes: Vec<String> = Vec::new();
        if replied {
            notes.extend(late.iter().map(card::late_note));
        } else {
            self.late_left = late;
        }
        let agents = self.agents();
        for s in stalls {
            if self.told.contains(&s) || !agents(&s) {
                continue;
            }
            notes.push(stall_text(&s, cancel));
            if replied {
                self.told.push(s);
            }
        }
        for n in notes {
            r.note(&n, false);
        }
    }

    /// The number the session's next exchange gets.
    fn next_exchange(&self) -> usize {
        self.dropped + self.exchanges.len() + 1
    }

    fn exchanges_from(&self, args: &Map<String, Value>) -> Result<Reply, String> {
        let from = crate::mcp::from_number(args)?.unwrap_or(1).max(1) as usize;
        let list: Vec<&crate::mcp::ExchangeEntry> = self
            .exchanges
            .iter()
            .skip(from.saturating_sub(1 + self.dropped))
            .collect();
        let next = self.next_exchange();
        let mut text = if list.is_empty() {
            format!(
                "No exchange from number {from}: the session has {}.",
                next - 1
            )
        } else {
            list.iter()
                .map(|e| serde_json::to_string(e).expect("an exchange is JSON"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut data = json!({ "exchanges": list, "next": next });
        if from <= self.dropped {
            let note = format!(
                "Exchanges 1 to {} are no longer kept: the session keeps its last {KEPT}.",
                self.dropped
            );
            text = format!("{note}\n{text}");
            data["notes"] = json!([note]);
        }
        Ok(Reply {
            text: format!("{text}\n{}", protocol::next_line(next as u64)),
            data: Some(data),
            error: false,
        })
    }
}

impl Tools for Local {
    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply {
        if let Err(e) = known(name, args) {
            return Reply::error(e);
        }
        // A reader that doesn't answer is given up once the call is cancelled or passes its
        // time limit (`reader::stall`).
        let stop = cancel.clone();
        let r = stall::stop_when(
            move || stop.cancelled(),
            || match name {
                "readers" => self.readers(),
                "connect" => self.connect(args),
                "disconnect" => self.disconnect(args),
                "send" => self.send(args, cancel),
                "describe" => self.describe(args),
                "run" => self.run(args, cancel),
                "eval" => self.eval(args, cancel),
                "exchanges" => self.exchanges_from(args),
                "reference" => reference(args),
                _ => Err(format!("unknown tool: {name}")),
            },
        );
        let mut r = r.unwrap_or_else(Reply::error);
        self.tell_stalls(&mut r, cancel);
        r
    }

    fn recover(&mut self) -> Option<String> {
        // The call may have left its connection, its decoders or its console half way.
        let name = self.card.as_ref().map(|c| c.name.clone());
        self.close();
        self.decoded_for = None;
        self.console = None;
        if let Some(look) = self.look.take() {
            self.late_left = look.late;
        }
        name.map(|n| {
            format!("Its connection to {n} was closed, to be safe: connect again to go on.")
        })
    }
}

/// What the agent reads of a command ApduStudio stopped waiting for, the first time.
fn stall_text(s: &Stall, cancel: &Cancel) -> String {
    let when = if cancel.timed_out() {
        "when the call passed its time limit"
    } else if cancel.cancelled() {
        "when the call was stopped"
    } else {
        "when an earlier call was stopped"
    };
    format!(
        "{} Until then, a call that needs {reader} answers that it is busy; readers, \
         exchanges, describe and reference answer, and connect can choose another reader.",
        card::stall_note(s, when),
        reader = s.reader,
    )
}

/// Why a call that needs the reader of `s` can't go: it is busy. `meanwhile` says what can.
fn busy_text(s: &Stall, meanwhile: &str) -> String {
    format!(
        "{reader} is still busy: it hasn't answered {what}, sent {waited} ago, which ApduStudio \
         stopped waiting for. Take the card out, or unplug the reader, to end it; {meanwhile}.",
        reader = s.reader,
        what = s.what,
        waited = card::waited_text(s.since.elapsed()),
    )
}

/// The share mode and protocol the first reader was connected with.
fn conn_share(r: &Readers) -> Share {
    r.first.share
}

fn conn_proto(r: &Readers) -> Proto {
    r.first.proto
}

/// The exchanges a session keeps for `exchanges`: the last ones.
const KEPT: usize = 10_000;

/// The JSON lines a run or an entry wrote, as objects, for a reply's structured part; a line
/// that isn't JSON, as its text.
fn json_lines(lines: &str) -> Vec<Value> {
    lines
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| Value::String(l.to_string())))
        .collect()
}

/// What a run or an entry writes: kept for the reply, each line shown in the window as it
/// comes.
struct Watched<'w> {
    kept: Vec<u8>,
    shown: usize,
    watch: Option<&'w Watch>,
}

impl<'w> Watched<'w> {
    fn new(watch: Option<&'w Watch>) -> Watched<'w> {
        Watched {
            kept: Vec::new(),
            shown: 0,
            watch,
        }
    }
}

impl Write for Watched<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.kept.extend_from_slice(b);
        if let Some(w) = self.watch {
            while let Some(n) = self.kept[self.shown..].iter().position(|&c| c == b'\n') {
                w(&String::from_utf8_lossy(
                    &self.kept[self.shown..self.shown + n],
                ));
                self.shown += n + 1;
            }
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// No smart card service: eval still computes.
struct Absent;

impl CardSystem for Absent {
    fn readers(&mut self) -> Result<Vec<String>, Error> {
        Err(Error::NoService)
    }

    fn status_batch(&mut self, _: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        Err(Error::NoService)
    }

    fn connect(&mut self, _: &str, _: Share, _: Proto) -> Result<Box<dyn CardLink>, Error> {
        Err(Error::NoService)
    }
}

fn disposition(v: Option<&str>) -> Result<Disp, String> {
    v.map_or(Ok(Disp::Leave), str::parse)
}

/// The arguments of `name` are among its schema's.
/// The `reference` tool: the API's declarations, all of them or one module's (with the types
/// the modules share).
pub(crate) fn reference(args: &Map<String, Value>) -> Result<Reply, String> {
    let module = match args.get("module") {
        None | Some(Value::Null) => None,
        Some(Value::String(m)) => Some(m.as_str()),
        Some(v) => return Err(format!("module is a module's name, not {v}")),
    };
    let text = match module {
        None => DTS.to_string(),
        Some(m) => {
            let start = format!("declare module \"{m}\" {{");
            let shared = DTS.find("declare module ").unwrap_or(DTS.len());
            let Some(at) = DTS.find(&start) else {
                return Err(format!(
                    "no module {m}: apdustudio, apdustudio/crypto, apdustudio/decode, \
                     apdustudio/ui or apdustudio/fs"
                ));
            };
            // The module ends at the first line that is only "}" (a checkout may end its lines
            // with CRLF).
            let mut end = at;
            for line in DTS[at..].split_inclusive('\n') {
                end += line.len();
                if line.trim_end() == "}" {
                    break;
                }
            }
            format!("{}{}", &DTS[..shared], &DTS[at..end])
        }
    };
    Ok(Reply::text(format!(
        "{text}\nThe reference with examples: docs/js-api.md in \
         https://github.com/ialto/apdustudio."
    )))
}

pub(crate) fn known(name: &str, args: &Map<String, Value>) -> Result<(), String> {
    let Some(tool) = protocol::TOOLS.iter().find(|t| t.name == name) else {
        return Err(format!("unknown tool: {name}"));
    };
    let props: Value = serde_json::from_str(tool.properties).unwrap_or_default();
    let props = props.as_object().cloned().unwrap_or_default();
    for k in args.keys() {
        if !props.contains_key(k) {
            let list: Vec<&str> = props.keys().map(String::as_str).collect();
            return Err(if list.is_empty() {
                format!("{name} takes no argument: {k}")
            } else {
                format!(
                    "unknown argument of {name}: {k} (its arguments: {})",
                    list.join(", ")
                )
            });
        }
    }
    Ok(())
}

/// Says that a library declares `cmd` as reading but the person hasn't trusted it yet.
fn untrusted_note(reading: &Reading, cmd: &Outgoing) -> String {
    match reading.untrusted(cmd.target, &cmd.apdu) {
        Some(d) => format!(
            " {} declares it as reading ({}), but the person hasn't trusted that yet: they do \
             in ApduStudio's window, when approving one of its commands.",
            d.file.display(),
            d.name
        ),
        None => String::new(),
    }
}

fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(format!("{key} is text: {v}")),
    }
}

fn number(args: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_f64()),
        Some(Value::String(s)) => s
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| format!("{key} is a number: {s}")),
        Some(v) => Err(format!("{key} is a number: {v}")),
    }
}

fn flag(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("{key} is true or false: {v}")),
    }
}

/// An object of values by name, as text (`params`, `readers`).
/// The card's ATR and protocol ("T1", or "undefined"), as its link says now.
/// The card's ATR, its protocol and what the reader told of it, as the connection gives them
/// now: no ATR when it can't (the card gone, the reader busy).
fn card_state(link: &dyn CardLink) -> (Option<Vec<u8>>, String, Option<Contactless>) {
    let status = link.status().ok();
    let atr = status.as_ref().map(|s| s.atr.clone());
    let contactless = match &status {
        Some(_) => link.contactless().ok().flatten(),
        None => None,
    };
    (
        atr,
        card::protocol_name(status.and_then(|s| s.protocol)),
        contactless,
    )
}

/// What a reader told of a card, as `readers` and `connect` say it: a line, then its fields
/// decoded, as Card info shows them.
fn contactless_text(c: &Contactless) -> String {
    use crate::reader::phone::codec::Tech;
    let tree = card_info::tree(c);
    let source = match &tree.value {
        Some(decode::Value::Bytes(b)) => b.clone(),
        _ => Vec::new(),
    };
    let mut text = format!(
        "Contactless: {}\n{}",
        card_info::line(c),
        decode::to_text(&tree.children, &source).trim_end()
    );
    // PC/SC part 3's commands for storage cards address pages and blocks, which an NFC-F card
    // doesn't have: its own frames go through the supplement's transparent exchange.
    if c.storage && matches!(c.facts.tag.tech, Tech::F { .. }) {
        text.push_str(NFC_F_FRAMES);
    }
    text
}

/// What `connect` says of an NFC-F card.
const NFC_F_FRAMES: &str = "\nAn NFC-F card: PC/SC part 3's READ BINARY and UPDATE BINARY \
    (FF B0, FF D6) don't apply to it. Its own frames go through the transparent exchange of \
    PC/SC's supplement for contactless cards (FF C2 00 01), which carries a frame to the card as \
    it is and its answer back. Each waits for the person's approval: ApduStudio can't tell a \
    frame that reads from one that writes.";

/// What a reader told of a card, in a line of its values: "ATQA 04 00, SAK 20, historical bytes
/// 41 50 44 55".
fn contactless_values(c: &Contactless) -> String {
    use crate::reader::phone::codec::Tech;
    let t = &c.facts.tag;
    let mut v = match &t.tech {
        Tech::A { atqa, sak } => vec![format!("ATQA {}", hex(atqa)), format!("SAK {sak:02X}")],
        Tech::B {
            application_data,
            protocol_info,
        } => vec![
            format!("application data {}", hex(application_data)),
            format!("protocol info {}", hex(protocol_info)),
        ],
        Tech::F { pmm, system_code } => vec![
            format!("PMm {}", hex(pmm)),
            format!("system code {}", hex(system_code)),
        ],
        Tech::V {
            dsfid,
            response_flags,
        } => vec![
            format!("DSFID {dsfid:02X}"),
            format!("response flags {response_flags:02X}"),
        ],
    };
    if let Some(h) = &c.facts.historical {
        v.push(format!("historical bytes {}", hex(h)));
    }
    if let Some(r) = &c.facts.hi_layer_response {
        v.push(format!("higher-layer response {}", hex(r)));
    }
    if !t.storage_classes.is_empty() {
        let names: Vec<&str> = t.storage_classes.iter().map(|s| s.name()).collect();
        v.push(format!("Android's classes {}", names.join(", ")));
    }
    v.join(", ")
}

/// What a reader told of a card, for the structured part: the hex strings and numbers of
/// `reader().contactless`.
pub(crate) fn contactless_json(c: &Contactless) -> Value {
    use crate::reader::phone::codec::Tech;
    let t = &c.facts.tag;
    let mut v = json!({
        "tech": t.tech.name(),
        "storage": c.storage,
        "uid": hex(&t.uid),
        "atqa": null, "sak": null,
        "applicationData": null, "protocolInfo": null,
        "pmm": null, "systemCode": null,
        "dsfid": null, "responseFlags": null,
        "historical": c.facts.historical.as_deref().map(hex),
        "hiLayerResponse": c.facts.hi_layer_response.as_deref().map(hex),
        "storageClasses": t.storage_classes.iter().map(|s| s.name()).collect::<Vec<_>>(),
    });
    match &t.tech {
        Tech::A { atqa, sak } => {
            v["atqa"] = json!(hex(atqa));
            v["sak"] = json!(sak);
        }
        Tech::B {
            application_data,
            protocol_info,
        } => {
            v["applicationData"] = json!(hex(application_data));
            v["protocolInfo"] = json!(hex(protocol_info));
        }
        Tech::F { pmm, system_code } => {
            v["pmm"] = json!(hex(pmm));
            v["systemCode"] = json!(hex(system_code));
        }
        Tech::V {
            dsfid,
            response_flags,
        } => {
            v["dsfid"] = json!(dsfid);
            v["responseFlags"] = json!(response_flags);
        }
    }
    v
}

fn strings(args: &Map<String, Value>, key: &str) -> Result<Vec<(String, String)>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(m)) => m
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => Ok((k.clone(), s.clone())),
                Value::Number(_) | Value::Bool(_) => Ok((k.clone(), v.to_string())),
                _ => Err(format!("{key}.{k} is text: {v}")),
            })
            .collect(),
        Some(v) => Err(format!("{key} is an object of values by name: {v}")),
    }
}

/// The `timeout` argument, in seconds.
fn limit(args: &Map<String, Value>, default: f64) -> Result<f64, String> {
    match number(args, "timeout")? {
        None => Ok(default),
        Some(s) if s > 0.0 && s <= MAX_SECONDS => Ok(s),
        Some(s) => Err(format!(
            "timeout is a number of seconds above 0, up to {MAX_SECONDS} (30 days): {s}"
        )),
    }
}

#[cfg(test)]
mod tests;
