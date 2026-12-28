// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Agents in the window. `apdustudio-cli mcp` passes the window an agent's calls through the
//! local channel (`mcp::channel`); the window serves them one at a time, when it is free, with
//! the agent's session (`cli::mcp::Local`), to which the reader thread lends the window's
//! service and connection for the call. Its exchanges show as they go, the commands that don't
//! only read wait for the person's approval, and Esc (or Stop) stops the call.
//!
//! A call that needs the card doesn't wait on the person: while the window waits for their
//! answer (a script's form or question, a wait for a card), it is answered at once that it
//! didn't start; while their run or command goes on, it waits `AGENT_WAIT`, then the same.
//! `readers`, `describe` and `exchanges` go whatever the person does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use super::dialogs::Dialog;
use super::transcript::{Body, Channel, Level, Verdict};
use super::{ApduStudio, CardInfo};
use crate::cli::mcp::{known, Ask, Card, Destination, Hosted, Lending, Local, Watch};
use crate::js::host::Outgoing;
use crate::mcp::channel::{self, Stream};
use crate::mcp::{guard, Cancel, Reply, Tools};
use crate::runner::{self, ExchangeRecord};
use crate::scenario::{hex_spaced, parse_hex, Target};
use crate::worker::WorkerError;

/// A call from an agent, as the channel brings it.
pub(super) struct Call {
    id: String,
    tool: String,
    args: Map<String, Value>,
    client: String,
    reply: Sender<Value>,
    /// When it first found the person's run or a job of the reader thread's going on.
    held: Option<Instant>,
}

/// How long an agent's call waits for the person's run, or a job of theirs on the reader
/// thread, to end. Then it is answered that the window is busy: a short script of theirs
/// doesn't refuse an agent, and a long one doesn't leave it without a word.
pub(super) const AGENT_WAIT: Duration = Duration::from_secs(5);

/// What keeps an agent's call from starting.
enum Held {
    /// The window waits for the person's answer, or for them to put a card in: the call is
    /// answered at once.
    Person(String),
    /// The person's run or a job of the reader thread's goes on: the call waits `AGENT_WAIT`.
    /// What goes on, as the agent is told it: "their run of check.js".
    Busy(String),
}

/// A tool that goes whatever the person does: it needs no card, only the reader thread
/// (`readers`, `describe`) or nothing (`exchanges`). `reference` doesn't reach the window.
fn beside_the_person(tool: &str) -> bool {
    matches!(tool, "readers" | "describe" | "exchanges")
}

/// What the channel's threads pass the window.
pub(super) enum Incoming {
    Call(Call),
    /// The agent cancelled its call (its id).
    Cancel(String),
    /// The program that sent the call ended before its answer (its id): the call stops.
    Gone(String),
}

/// The call on the reader thread.
struct Current {
    id: String,
    tool: String,
    client: String,
    cancel: Cancel,
    reply: Sender<Value>,
    /// Lines of the call showed in the exchanges.
    shown: bool,
    /// The number of its last exchange in the window's: `send` gives it to the agent.
    exchange: Option<u64>,
    /// Where its exchanges came from, as the `exchanges` tool says it ("run x.js").
    source: String,
    /// The agent cancelled the call (its client's time limit, for one), not the person.
    by_agent: bool,
    /// It went beside the person's run, dialog or wait: the status bar stays theirs.
    aside: bool,
}

impl Current {
    /// Why the call stopped, as an approval it asked is answered.
    fn stopped_why(&self) -> &'static str {
        if self.cancel.timed_out() {
            TIMED_OUT_UNANSWERED
        } else if self.by_agent {
            CANCELLED_BY_AGENT
        } else {
            STOPPED_BY_PERSON
        }
    }
}

/// The answer of an approval still asked when the person stops the agent's call.
const STOPPED_BY_PERSON: &str =
    "the person stopped the call in ApduStudio's window before answering";
/// The answer of an approval still asked when the agent cancels its call.
const CANCELLED_BY_AGENT: &str = "the agent cancelled the call before the person answered";
/// The answer of an approval still asked when its call passes its time limit.
const TIMED_OUT_UNANSWERED: &str = "the call passed its time limit before the person answered";

/// How long an approval waits for the person. Its time doesn't count in the call's time limit,
/// which is the card's (`Cancel::pause`): a person reading it isn't hurried. Then it goes, and
/// nothing is sent.
pub(super) const APPROVAL_WAIT: Duration = Duration::from_secs(10 * 60);

/// Commands that don't only read, from the reader thread, which waits for the answer.
struct Asked {
    script: Option<PathBuf>,
    /// How many times the script runs.
    times: u32,
    /// Where they go: the reader and its card.
    to: Destination,
    commands: Vec<Outgoing>,
    reply: Sender<Result<(), String>>,
}

/// The person's approval asked in a dialog: for one command, or for a `.apdu` script's.
pub(super) struct Approval {
    pub(super) client: String,
    pub(super) script: Option<PathBuf>,
    /// How many times the script runs (`iterations`).
    pub(super) times: u32,
    /// Where the commands go, which the dialog names: the reader and its card.
    pub(super) to: Destination,
    /// The reader is a phone's.
    pub(super) phone: bool,
    pub(super) commands: Vec<Outgoing>,
    /// What the libraries declare as reading among the commands, not trusted yet.
    pub(super) declared: Vec<guard::Declared>,
    /// Whether the person trusts those declarations from now on (a box in the dialog).
    pub(super) trust: bool,
    reply: Sender<Result<(), String>>,
    /// When it was asked: it goes after `APPROVAL_WAIT`.
    asked: Instant,
    /// What "for the session" would allow, to the card there when the approval was asked: one
    /// laid on the phone meanwhile isn't allowed (`agent_answered`).
    allowance: Option<Allowed>,
    /// The call's clock, stopped while the approval shows.
    _paused: Option<crate::mcp::Pause>,
}

/// What a CCID escape command is, for the person who allows them for the session: the help
/// and the README say it in the same words.
pub(super) const ESCAPE_RISK: &str = "CCID escape commands are the reader maker's own: they can \
change the reader's settings and, on some readers, reach the card too, and ApduStudio can't \
tell what they do.";

/// What a command to the reader with a control code of the agent's choice may do, said where
/// the approval warns of a card command's.
pub(super) const CODE_RISK: &str = "A control code of the agent's choice reaches what the \
reader's driver gives under it: on some drivers, the card's power, or a PIN typed on the \
reader's keypad (PC/SC part 10). ApduStudio can't tell what it does.";

/// A command's kind, as the approval and its notes name it: a command to the reader with a
/// control code of the agent's choice says the code, and who chose it. (A `.apdu` script's
/// `reader:` line takes no code: only a JavaScript `control(command, code)` or `send`'s `code`
/// gives one.)
pub(super) fn command_kind(c: &Outgoing) -> String {
    match (c.target, c.code) {
        (Target::Reader, Some(code)) => guard::chosen_code(code),
        _ => guard::kind(c.target, &c.apdu),
    }
}

/// What "for the session" would allow, and the words that say so.
pub(super) struct ForSession {
    /// The bytes a command starts with to be allowed: its CLA and INS; for PC/SC's `FF C2`,
    /// whose P1 and P2 say which command it is, those too.
    pub(super) key: Vec<u8>,
    /// What the window's note says agents may send: "VERIFY (00 20)", "PC/SC TRANSPARENT
    /// EXCHANGE (FF C2 00 01) with any frame".
    pub(super) name: String,
    /// The button's words, and its tooltip's.
    pub(super) button: String,
    pub(super) tip: String,
}

impl Approval {
    /// What "for the session" would allow: one card command's kind, or every CCID escape
    /// command to the reader (`ForSession`).
    pub(super) fn for_session(&self) -> Option<ForSession> {
        if self.script.is_some() {
            return None;
        }
        let [c] = &self.commands[..] else {
            return None;
        };
        if self.escape() {
            // A phone refuses them before anyone is asked; a reader without a name can't be
            // told from another.
            if self.phone || self.to.reader.is_empty() {
                return None;
            }
            return Some(ForSession {
                key: Vec::new(),
                name: "CCID escape commands".into(),
                button: "Allow CCID escape commands for the session".into(),
                tip: format!(
                    "Every CCID escape command from any agent goes to this reader without asking \
                     until ApduStudio closes, whatever it carries, and whatever card the reader \
                     holds; a reader of another name asks again, and so does a command with \
                     another control code. {ESCAPE_RISK}"
                ),
            });
        }
        if c.target != Target::Card || c.apdu.len() < 2 {
            return None;
        }
        // What it allows is every command of that kind, whatever its data.
        let kind = guard::kind(c.target, &c.apdu);
        let kind = kind.strip_prefix("a command ").unwrap_or(&kind).to_string();
        Some(match &c.apdu[..] {
            // A transparent exchange's frame is any frame of the card's family: the person
            // reads that every one would go.
            [0xFF, 0xC2, _, 0x01, ..] => ForSession {
                key: c.apdu[..4].to_vec(),
                name: format!("{kind} with any frame"),
                button: format!("Allow {kind} for the session, any frame"),
                tip: format!(
                    "Every {kind} goes to this card without asking until ApduStudio closes, \
                     whatever frame it carries: one that writes, locks or presents a password \
                     included"
                ),
            },
            [0xFF, 0xC2, _, _, ..] => ForSession {
                key: c.apdu[..4].to_vec(),
                button: format!("Allow {kind} for the session"),
                tip: "This command, and the others with its CLA, INS, P1 and P2, go to this card \
                      without asking until ApduStudio closes"
                    .into(),
                name: kind,
            },
            _ => ForSession {
                key: c.apdu[..2].to_vec(),
                button: format!("Allow {kind} for the session"),
                tip: "This command, and the others with its CLA and INS, go to this card \
                      without asking until ApduStudio closes"
                    .into(),
                name: kind,
            },
        })
    }

    /// One CCID escape command, not a script's, with the escape code the reader lists: what
    /// "for the session" allows is the reader's, not a card's. A command to the reader with a
    /// control code of the agent's choice isn't one: it reaches what the driver gives under that
    /// code, and asks each time.
    fn escape(&self) -> bool {
        self.script.is_none()
            && matches!(&self.commands[..], [c] if c.target == Target::Reader && c.code.is_none())
    }

    /// Where a script runs, for the dialog: " on the card in ACS ACR122U 0".
    pub(super) fn on_card(&self) -> String {
        match (self.to.reader.is_empty(), self.phone) {
            (true, _) => String::new(),
            (false, false) => format!(" on the card in {}", self.to.reader),
            (false, true) => format!(
                " on the card on {}, a phone linked over the local network",
                self.to.reader
            ),
        }
    }

    /// Where one command goes, for the dialog: "to the card in ACS ACR122U 0", "to the card
    /// on Phone Pixel 6 (NFC), a phone linked over the local network", "to the reader ...".
    pub(super) fn to_whom(&self) -> String {
        let to_reader = self.commands.iter().all(|c| c.target == Target::Reader);
        match (self.to.reader.is_empty(), to_reader, self.phone) {
            (true, _, _) => "to the card".into(),
            (false, true, _) => format!("to the reader {}", self.to.reader),
            (false, false, false) => format!("to the card in {}", self.to.reader),
            (false, false, true) => format!(
                "to the card on {}, a phone linked over the local network",
                self.to.reader
            ),
        }
    }

    fn what(&self) -> String {
        match (&self.script, &self.commands[..]) {
            (Some(p), _) => format!("the run of {}", p.display()),
            (None, [c]) if c.target == Target::Reader => {
                format!("{}, {}", hex_spaced(&c.apdu), command_kind(c))
            }
            (None, [c]) => format!(
                "{}, {}",
                hex_spaced(&c.apdu),
                guard::name(c.target, &c.apdu)
            ),
            (None, _) => "its commands".into(),
        }
    }

    /// What the agent reads when the approval went unanswered for `APPROVAL_WAIT`.
    fn unanswered(&self) -> String {
        let minutes = APPROVAL_WAIT.as_secs() / 60;
        let why = format!(
            "the person didn't answer its approval in ApduStudio's window in {minutes} minutes. \
             Call again once they are there to approve it."
        );
        match &self.script {
            // After "ApduStudio didn't run x.apdu: ".
            Some(_) => why,
            None => format!("ApduStudio didn't send {}: {why}", self.what()),
        }
    }
}

/// Card commands the person allowed for the session: those its key starts, to one reader's card,
/// over one connection.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Allowed {
    reader: String,
    atr: Option<Vec<u8>>,
    /// On a phone, the activation of the card when allowed (§8.2): another number, another
    /// card laid, or the same activated again. None for a PC/SC reader.
    activation: Option<u64>,
    /// The connection to the card (`CardLink::id`): another connection asks again. A PC/SC
    /// connection ends with its card, so another card of the same ATR asks again too.
    connection: Option<u64>,
    /// What the allowed commands start with (`ForSession::key`).
    key: Vec<u8>,
}

/// The agents' side of the window.
pub(super) struct AgentState {
    incoming: Receiver<Incoming>,
    incoming_tx: Sender<Incoming>,
    asks: Receiver<Asked>,
    asks_tx: Sender<Asked>,
    lines: Receiver<String>,
    lines_tx: Sender<String>,
    /// Calls waiting for the window to be free.
    queue: VecDeque<Call>,
    current: Option<Current>,
    /// Cancels that came before their call.
    cancelled: HashSet<String>,
    /// The agent's session; away on the reader thread during a call.
    session: Option<Local>,
    /// The calls the window lent its service for, kept beyond a session lost with its call.
    lending: Lending,
    /// The channel's name, or why the window doesn't serve agents.
    pub(super) channel: Option<Result<String, String>>,
    /// The agent of the latest call ("Claude Code").
    pub(super) client: Option<String>,
    /// The card commands the person allowed for the session, each for a reader and its card:
    /// another reader, or another card, asks again.
    approved: Vec<Allowed>,
    /// The readers whose CCID escape commands the person allowed for the session, until
    /// ApduStudio closes: the reader's, not a card's, so a change of card keeps them.
    escapes: HashSet<String>,
    /// The exchanges the agent's calls made, by their entry in the transcript: the call that
    /// made each ("send", "run x.js") and its record, as the `exchanges` tool gives them.
    entries: HashMap<u64, (String, ExchangeRecord)>,
    ctx: Option<egui::Context>,
}

impl Default for AgentState {
    fn default() -> Self {
        let (incoming_tx, incoming) = mpsc::channel();
        let (asks_tx, asks) = mpsc::channel();
        let (lines_tx, lines) = mpsc::channel();
        AgentState {
            incoming,
            incoming_tx,
            asks,
            asks_tx,
            lines,
            lines_tx,
            queue: VecDeque::new(),
            current: None,
            cancelled: HashSet::new(),
            session: None,
            lending: Lending::default(),
            channel: None,
            client: None,
            approved: Vec::new(),
            escapes: HashSet::new(),
            entries: HashMap::new(),
            ctx: None,
        }
    }
}

fn wake(ctx: &Option<egui::Context>) {
    if let Some(c) = ctx {
        c.request_repaint();
    }
}

/// Serves one connection of the channel: a call and its answer, or a cancel, in turn.
fn serve_connection(mut s: Stream, tx: Sender<Incoming>, ctx: Option<egui::Context>) {
    while let Ok(Some(m)) = s.receive() {
        let answer = if let Some(c) = m.get("call") {
            let (reply, answered) = mpsc::channel();
            let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default();
            let call = Call {
                id: text("id").to_string(),
                tool: text("tool").to_string(),
                args: c
                    .get("arguments")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
                client: Some(text("client"))
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or("An agent")
                    .to_string(),
                reply,
                held: None,
            };
            let id = call.id.clone();
            if tx.send(Incoming::Call(call)).is_err() {
                break;
            }
            wake(&ctx);
            // While the call runs (an approval may wait for the person), the program that sent
            // it may end: then nothing is sent for no one.
            let reply = loop {
                match answered.recv_timeout(Duration::from_millis(250)) {
                    Ok(r) => break r,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        break Reply::error(
                            "ApduStudio's window dropped the call: it was cancelled.",
                        )
                        .to_json()
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) if s.closed() => {
                        let _ = tx.send(Incoming::Gone(id));
                        wake(&ctx);
                        return;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            };
            json!({ "reply": reply })
        } else if let Some(id) = m.get("cancel") {
            let id = id.as_str().unwrap_or_default().to_string();
            let _ = tx.send(Incoming::Cancel(id));
            wake(&ctx);
            json!({ "ok": true })
        } else {
            json!({ "error": "ApduStudio's window takes calls and cancels" })
        };
        if s.send(&answer).is_err() {
            break;
        }
    }
}

/// "send 00 84 00 00 08", "run C:\t.js {"n":"8"}": a call, as the exchanges show it.
fn call_text(tool: &str, args: &Map<String, Value>) -> String {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    let rest = match tool {
        "send" => {
            let to = if s("to") == "reader" {
                " to the reader"
            } else {
                ""
            };
            format!("{}{to}", s("command"))
        }
        "connect" => s("reader").to_string(),
        "disconnect" => s("disposition").to_string(),
        "describe" => s("script").to_string(),
        "run" => {
            let params = args
                .get("params")
                .filter(|p| p.as_object().is_some_and(|o| !o.is_empty()))
                .map(|p| format!(" {p}"))
                .unwrap_or_default();
            format!("{}{params}", s("script"))
        }
        "eval" => s("code").to_string(),
        _ => String::new(),
    };
    if rest.is_empty() {
        tool.to_string()
    } else {
        format!("{tool} {rest}")
    }
}

/// The answer of a call's job: the session back, the reply, and the connection as the call
/// left it.
type Done = (Local, Reply, Option<(String, CardInfo)>);

impl ApduStudio {
    /// Whether this window serves the person's agents. Not one that only takes a screenshot:
    /// it closes at once. Not one with `--demo` either: every `apdustudio-cli mcp` of the
    /// person attaches to the window that listens, so their agents would reach the simulated
    /// readers in place of the card (`apdustudio-cli mcp --demo` serves such an agent itself).
    pub(super) fn serves_agents(&self) -> bool {
        self.opts.screenshot.is_none() && !self.opts.demo
    }

    /// Serves the agents of the channel `name`; `ctx` wakes the window when a call comes.
    /// Another window serving it already is told in the status bar's hint.
    pub(super) fn listen_for_agents(&mut self, name: &str, ctx: Option<egui::Context>) {
        self.agent.ctx = ctx.clone();
        let tx = self.agent.incoming_tx.clone();
        let r = channel::listen(name, move |s| {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || serve_connection(s, tx, ctx));
        });
        self.agent.channel = Some(r.map(|()| name.to_string()));
    }

    /// A call, as the channel would bring it from `client`; its reply comes on the receiver.
    #[cfg(test)]
    pub(super) fn agent_test_call(&mut self, tool: &str, args: Value) -> Receiver<Value> {
        let (reply, answer) = mpsc::channel();
        let Value::Object(args) = args else {
            panic!("arguments are an object")
        };
        let call = Call {
            id: format!("test-{}", self.transcript.next_id()),
            tool: tool.into(),
            args,
            client: "Test Agent".into(),
            reply,
            held: None,
        };
        self.agent
            .incoming_tx
            .send(Incoming::Call(call))
            .expect("the window listens");
        answer
    }

    /// The agent cancels its running call, as its client's `notifications/cancelled` does.
    #[cfg(test)]
    pub(super) fn agent_test_cancel(&mut self) {
        let id = self.agent.current.as_ref().expect("a call runs").id.clone();
        self.agent
            .incoming_tx
            .send(Incoming::Cancel(id))
            .expect("the window listens");
    }

    /// Stops the agent's call as its time limit does, its approvals left shown: as when the
    /// limit comes while an approval is asked, before its clock stops.
    #[cfg(test)]
    pub(super) fn agent_test_time_out(&self) {
        if let Some(c) = &self.agent.current {
            c.cancel.time_out();
        }
    }

    /// The approvals shown, as if they had waited `by` longer.
    #[cfg(test)]
    pub(super) fn agent_test_age_approvals(&mut self, by: Duration) {
        for d in &mut self.dialogs {
            if let Dialog::Agent(ap) = d {
                ap.asked = ap.asked.checked_sub(by).unwrap_or(ap.asked);
            }
        }
    }

    /// The calls waiting for the person's run or command, as if they had waited `by` longer.
    #[cfg(test)]
    pub(super) fn agent_test_wait(&mut self, by: Duration) {
        for c in &mut self.agent.queue {
            c.held = c.held.and_then(|t| t.checked_sub(by));
        }
    }

    /// The exchanges the agent's calls made.
    #[cfg(test)]
    pub(super) fn agent_entries(&self) -> &HashMap<u64, (String, ExchangeRecord)> {
        &self.agent.entries
    }

    /// The agent and its tool, while one of its calls runs.
    pub(super) fn agent_busy(&self) -> Option<(&str, &str)> {
        self.agent
            .current
            .as_ref()
            .map(|c| (c.client.as_str(), c.tool.as_str()))
    }

    /// Each frame: the calls and cancels that came, the lines and approvals of the call
    /// running, and the next call when the window is free.
    pub(super) fn serve_agents(&mut self) {
        while let Ok(m) = self.agent.incoming.try_recv() {
            match m {
                Incoming::Call(c) => {
                    if !self.agent.cancelled.remove(&c.id) {
                        self.agent.client = Some(c.client.clone());
                        self.agent.queue.push_back(c);
                    }
                }
                Incoming::Cancel(id) => self.cancel_agent_call(id),
                Incoming::Gone(id) => {
                    let who = self
                        .agent
                        .current
                        .iter()
                        .map(|c| (&c.id, &c.client, &c.tool))
                        .chain(self.agent.queue.iter().map(|c| (&c.id, &c.client, &c.tool)))
                        .find(|(i, _, _)| **i == id)
                        .map(|(_, client, tool)| (client.clone(), tool.clone()));
                    if let Some((client, tool)) = who {
                        self.transcript.note(
                            Level::Warning,
                            format!("{client} ended before its {tool} did: the call stops."),
                        );
                    }
                    self.cancel_agent_call(id);
                }
            }
        }
        self.agent_lines();
        while let Ok(a) = self.agent.asks.try_recv() {
            self.agent_asked(a);
        }
        self.withdraw_stopped();
        self.withdraw_unanswered();
        if self.agent.current.is_none() && self.quitting.is_none() {
            self.next_agent_call();
        }
    }

    /// The next call: started when nothing holds it; answered at once that it didn't start
    /// while the window waits for the person; after `AGENT_WAIT` while their run or a job of
    /// the reader thread's still goes on.
    fn next_agent_call(&mut self) {
        while let Some(tool) = self.agent.queue.front().map(|c| c.tool.clone()) {
            let held = match tool.as_str() {
                "exchanges" => None,
                t if beside_the_person(t) => self.reader_thread_busy(),
                _ => self.held(),
            };
            let Some(held) = held else {
                if let Some(c) = self.agent.queue.pop_front() {
                    self.start_agent_call(c);
                }
                return;
            };
            if let (Held::Busy(_), Some(c)) = (&held, self.agent.queue.front_mut()) {
                let left =
                    AGENT_WAIT.saturating_sub(c.held.get_or_insert_with(Instant::now).elapsed());
                if !left.is_zero() {
                    if let Some(ctx) = &self.agent.ctx {
                        ctx.request_repaint_after(left);
                    }
                    return;
                }
            }
            if let Some(c) = self.agent.queue.pop_front() {
                self.refuse_agent_call(c, held);
            }
        }
    }

    /// What holds a call that needs the card: the window waits for the person (a dialog that
    /// asks them, a wait for a card), or their run or a job of the reader thread's goes on.
    /// About and Phones hold nothing: they only show and set.
    fn held(&self) -> Option<Held> {
        if let Some(what) = self.dialogs.iter().find_map(Dialog::asks) {
            return Some(Held::Person(what));
        }
        if self.waiting.is_some() {
            return Some(Held::Person(format!(
                "Connect waits for a card in {}",
                self.reader_name()
            )));
        }
        if self.running {
            let what = match (&self.js_run, self.file.as_deref().and_then(Path::file_name)) {
                (Some(r), _) if r.is_console() => "their code in the console".to_string(),
                (_, Some(name)) => format!("their run of {}", name.to_string_lossy()),
                (_, None) => "their run".to_string(),
            };
            return Some(Held::Busy(what));
        }
        self.reader_thread_busy()
    }

    /// A job of the person's on the reader thread: a command, a connection.
    fn reader_thread_busy(&self) -> Option<Held> {
        self.worker.busy().then(|| {
            Held::Busy(format!(
                "their command or connection on {}",
                self.reader_name()
            ))
        })
    }

    /// Answers a call that didn't start, and tells the person in the exchanges.
    fn refuse_agent_call(&mut self, c: Call, held: Held) {
        let meanwhile = if beside_the_person(&c.tool) {
            "exchanges answers meanwhile"
        } else {
            "readers, exchanges and describe answer meanwhile"
        };
        let (reply, note) = match held {
            Held::Person(what) => (
                format!(
                    "ApduStudio's window waits for the person: {what}. Your {} didn't start: \
                     call it again once they have answered; {meanwhile}.",
                    c.tool
                ),
                "the window waits for you".to_string(),
            ),
            Held::Busy(what) => {
                let secs = AGENT_WAIT.as_secs();
                (
                    format!(
                        "ApduStudio's window is busy: {what} still went on after {secs} s. Your \
                         {} didn't start: call it again once it ends; {meanwhile}.",
                        c.tool
                    ),
                    format!(
                        "{} still went on after {secs} s",
                        what.replacen("their", "your", 1)
                    ),
                )
            }
        };
        let text = call_text(&c.tool, &c.args);
        self.transcript.note(
            Level::Info,
            format!(
                "{}: {text}\nNot started, as {note}: it is told to call again.",
                c.client
            ),
        );
        self.log(&format!(
            "agent   {}\n        not started: {note}\n",
            text.replace('\n', "\n        ")
        ));
        let _ = c.reply.send(Reply::error(reply).to_json());
    }

    /// The status bar's word on agents: the call running and its Stop, or the session's agent.
    pub(super) fn agent_bar(&mut self, ui: &mut egui::Ui) {
        let weak = super::widgets::Palette::of_ui(ui).weak;
        if let Some(text) = self
            .agent_busy()
            .map(|(who, tool)| format!("{who}: {tool}"))
        {
            ui.label(egui::RichText::new(text).strong());
            if ui
                .small_button("Stop")
                .on_hover_text("Stops the agent's call (Esc)")
                .clicked()
            {
                self.stop_agent();
            }
            ui.separator();
        } else if let Some(c) = self.agent.queue.front() {
            // A call waiting for the person's run or command to end, `AGENT_WAIT` at most.
            ui.label(egui::RichText::new(format!("{}: {} waits", c.client, c.tool)).strong())
                .on_hover_text(format!(
                    "The agent's call starts once your run or command ends. After {} s, the \
                     agent is told that the window is busy, and to call again.",
                    AGENT_WAIT.as_secs()
                ));
            ui.separator();
        } else if let Some(who) = &self.agent.client {
            ui.label(egui::RichText::new(format!("Agent: {who}")).color(weak))
                .on_hover_text(
                    "An agent works with ApduStudio through apdustudio-cli mcp: its calls show \
                     in the exchanges, and it asks before sending a command that doesn't only \
                     read.",
                );
            ui.separator();
        }
    }

    /// Stops the agent's call (Esc, Stop): its script stops, its approvals are dropped.
    pub(super) fn stop_agent(&mut self) {
        self.end_agent_call(false);
    }

    /// Ends the agent's call, the person's doing or the agent's (`by_agent`): its script stops,
    /// and the approvals it asked are answered why, then dropped.
    fn end_agent_call(&mut self, by_agent: bool) {
        let Some(cur) = self.agent.current.as_mut() else {
            return;
        };
        cur.by_agent = by_agent;
        cur.cancel.cancel();
        self.status = if by_agent {
            format!("{} cancelled its {}...", cur.client, cur.tool)
        } else {
            format!("Stopping {}'s {}...", cur.client, cur.tool)
        };
        let why = if by_agent {
            CANCELLED_BY_AGENT
        } else {
            STOPPED_BY_PERSON
        };
        self.dialogs.retain(|d| match d {
            super::dialogs::Dialog::Agent(ap) => {
                let _ = ap.reply.send(Err(why.into()));
                false
            }
            _ => true,
        });
    }

    fn cancel_agent_call(&mut self, id: String) {
        if self.agent.current.as_ref().is_some_and(|c| c.id == id) {
            self.end_agent_call(true);
        } else if let Some(i) = self.agent.queue.iter().position(|c| c.id == id) {
            self.agent.queue.remove(i);
        } else {
            // Those that came after their call ended stay: a bound, not a leak.
            if self.agent.cancelled.len() >= 100 {
                self.agent.cancelled.clear();
            }
            self.agent.cancelled.insert(id);
        }
    }

    /// A new session for the agent: the person approves its commands, the exchanges show its
    /// lines.
    fn agent_session(&self) -> Local {
        let (asks, ctx) = (self.agent.asks_tx.clone(), self.agent.ctx.clone());
        let ask: Ask = Arc::new(
            move |script: Option<(&Path, u32)>, to: &Destination, commands: &[Outgoing]| {
                let (reply, answer) = mpsc::channel();
                asks.send(Asked {
                    script: script.map(|(p, _)| p.to_path_buf()),
                    times: script.map_or(1, |(_, n)| n),
                    to: to.clone(),
                    commands: commands.to_vec(),
                    reply,
                })
                .map_err(|_| "ApduStudio's window closed.".to_string())?;
                wake(&ctx);
                // The window withdraws the approval after `APPROVAL_WAIT`, and says why: this
                // bound is for a window that couldn't.
                match answer.recv_timeout(APPROVAL_WAIT + Duration::from_secs(30)) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
                        "the person didn't answer its approval in ApduStudio's window in {} \
                         minutes, and nothing was sent. Call again once they are there to \
                         approve it.",
                        APPROVAL_WAIT.as_secs() / 60
                    )),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        Err("the call ended before the person answered".into())
                    }
                }
            },
        );
        let (lines, ctx) = (self.agent.lines_tx.clone(), self.agent.ctx.clone());
        let watch: Watch = Box::new(move |l: &str| {
            let _ = lines.send(l.to_string());
            wake(&ctx);
        });
        Local::window(
            ask,
            watch,
            self.transcript.numbers(),
            self.agent.lending.clone(),
        )
    }

    fn start_agent_call(&mut self, c: Call) {
        let who = c.client.clone();
        let text = call_text(&c.tool, &c.args);
        self.transcript.note(Level::Info, format!("{who}: {text}"));
        self.log(&format!("agent   {}\n", text.replace('\n', "\n        ")));
        if c.tool == "exchanges" {
            let r = self.agent_exchanges(&c.args);
            let _ = c.reply.send(r.to_json());
            return;
        }
        let mut session = match self.agent.session.take() {
            Some(s) => s,
            None => self.agent_session(),
        };
        // The window's settings as they are now: the person may have changed them.
        session.host(Hosted {
            libraries: self.settings.libraries.clone(),
            decoders: self.settings.decoders.clone(),
            trusted: self.settings.trusted_reading.clone(),
            settings: self.run_settings(),
        });
        let lent = self.connection();
        let before = lent.as_ref().map(|(n, i)| (n.clone(), i.atr.clone()));
        let cancel = Cancel::default();
        let (tool, args, stop) = (c.tool.clone(), c.args, cancel.clone());
        // Beside the person's run, dialog or wait (`readers`, say), the status bar stays theirs.
        let aside = self.held().is_some();
        if !aside {
            self.status = format!("{who}: {}. Esc stops it.", c.tool);
        }
        let source = crate::mcp::exchange_source(&c.tool, &args);
        self.agent.current = Some(Current {
            id: c.id,
            source,
            tool: c.tool,
            client: who,
            cancel,
            reply: c.reply,
            shown: false,
            exchange: None,
            by_agent: false,
            aside,
        });
        self.worker.call(
            move |d| {
                if d.system.is_none() {
                    let _ = d.open();
                }
                let card = match (d.card.take(), lent) {
                    (Some(link), Some((name, i))) => Some(Card {
                        link,
                        name,
                        share: i.share,
                        proto: i.proto,
                        protocol: i.protocol,
                        atr: Some(i.atr),
                        contactless: i.contactless,
                    }),
                    (link, _) => {
                        d.card = link;
                        None
                    }
                };
                session.lend(d.system.take(), card);
                let reply = session.call(&tool, &args, &stop);
                let (system, card) = session.give_back();
                d.system = system;
                let after = card.map(|c| {
                    let info = CardInfo {
                        share: c.share,
                        proto: c.proto,
                        protocol: c.protocol,
                        atr: c.atr.unwrap_or_default(),
                        contactless: c.contactless,
                    };
                    d.card = Some(c.link);
                    (c.name, info)
                });
                if after.as_ref().map(|(n, i)| (n.clone(), i.atr.clone())) != before {
                    d.escape = None;
                }
                (session, reply, after)
            },
            |app: &mut ApduStudio, r: Result<Done, WorkerError>| app.agent_call_done(r),
        );
    }

    /// The window's connection: its reader and what it knows of it.
    fn connection(&self) -> Option<(String, CardInfo)> {
        if !self.card_open {
            return None;
        }
        self.card_info.clone().map(|i| (self.reader_name(), i))
    }

    fn agent_call_done(&mut self, r: Result<Done, WorkerError>) {
        // The lines the call wrote before it ended show first.
        self.agent_lines();
        let Some(cur) = self.agent.current.take() else {
            return;
        };
        self.dialogs.retain(|d| !d.is_agent());
        if r.is_err() {
            // The session was lost with the call: the call ends here, and the next session
            // knows that its stalled commands are the agent's.
            self.agent.lending.end_call();
        }
        let mut reply = match r {
            Ok((session, reply, after)) => {
                self.agent.session = Some(session);
                self.agent_connection(after, &cur.client, &reply);
                reply
            }
            // A panic (a bug): the session was lost with the job, and the window's connection
            // it held. The next call starts a new session.
            Err(WorkerError::Panicked(why)) => {
                let closed = if self.connection().is_some() {
                    " The connection was closed, to be safe: connect again to go on."
                } else {
                    ""
                };
                let reply = Reply::error(format!(
                    "{} failed on an internal error of ApduStudio: {why}. The window goes on \
                     serving.{closed} This is a bug: please report it at {}.",
                    cur.tool,
                    crate::mcp::ISSUES
                ));
                self.agent_connection(None, &cur.client, &reply);
                reply
            }
            Err(e) => Reply::error(e.to_string()),
        };
        let first = reply.text.lines().find(|l| !l.trim().is_empty());
        let status = if cur.cancel.cancelled() && !cur.cancel.timed_out() {
            if cur.by_agent {
                format!("{} cancelled its {}.", cur.client, cur.tool)
            } else {
                format!("{}'s {} stopped.", cur.client, cur.tool)
            }
        } else if reply.error {
            format!(
                "{}'s {}: {}",
                cur.client,
                cur.tool,
                first.unwrap_or("failed")
            )
        } else {
            format!("{}'s {} done.", cur.client, cur.tool)
        };
        if !cur.aside {
            self.status = status;
        }
        // The exchange's number is the window's, which the exchanges tool lists.
        if let (Some(id), Some(data)) = (cur.exchange, reply.data.as_mut()) {
            if cur.tool == "send" && data.get("number").is_some() {
                data["number"] = serde_json::json!(id);
            }
        }
        // A mistake that left no line in the exchanges: they say it.
        if reply.error && !cur.shown {
            self.transcript.note(
                Level::Warning,
                format!("{}'s {}: {}", cur.client, cur.tool, reply.text),
            );
        }
        let _ = cur.reply.send(reply.to_json());
    }

    /// The window follows the connection the agent's call left.
    fn agent_connection(&mut self, after: Option<(String, CardInfo)>, who: &str, reply: &Reply) {
        let before = self.connection();
        if after == before {
            return;
        }
        match after {
            None => {
                self.closed();
                let text = match before {
                    Some(_) if !reply.error => format!("{who}: {}", reply.text.trim()),
                    _ => format!("{who}: the connection ended."),
                };
                self.transcript.note(Level::Info, text);
            }
            Some((name, info)) => {
                let i = match self.readers.iter().position(|r| r == &name) {
                    Some(i) => i,
                    None => {
                        self.readers.push(name.clone());
                        self.readers.len() - 1
                    }
                };
                self.reader = Some(i);
                self.card_open = true;
                self.card_removed = false;
                self.phone_away = None;
                self.forget_events();
                self.waiting = None;
                self.share = info.share;
                self.proto = info.proto;
                self.transcript.note_connected(
                    format!(
                        "{who}: {}\nATR {}",
                        crate::card::connection_text(&name, info.share, &info.protocol),
                        hex_spaced(&info.atr)
                    ),
                    &name,
                    info.atr.clone(),
                );
                self.log(&format!(
                    "agent   connected to {name}, ATR {}\n",
                    hex_spaced(&info.atr)
                ));
                self.card_info = Some(info);
            }
        }
    }

    /// The lines of the agent's call that came: in the exchanges.
    fn agent_lines(&mut self) {
        while let Ok(l) = self.agent.lines.try_recv() {
            if let Some(c) = self.agent.current.as_mut() {
                c.shown = true;
            }
            self.agent_line(&l);
        }
    }

    /// One of `--json`'s lines, in the exchanges.
    fn agent_line(&mut self, line: &str) {
        let Ok(Value::Object(v)) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let s = |k: &str| v.get(k).and_then(Value::as_str);
        match s("type") {
            Some("exchange") => {
                let Ok(r) = serde_json::from_value::<ExchangeRecord>(Value::Object(v.clone()))
                else {
                    return;
                };
                // A step the script began comes with its first command, as `--json` writes it:
                // the window lists it as it lists your run's.
                if let Some(step) = s("step").filter(|t| !t.is_empty()) {
                    self.transcript.note(Level::Info, format!("Step: {step}"));
                }
                let channel = match r.target.as_deref() {
                    Some("reader") => Channel::Escape,
                    _ => Channel::Card,
                };
                let sent = r
                    .command
                    .as_deref()
                    .and_then(|h| parse_hex(h).ok())
                    .unwrap_or_default();
                let reply = match (&r.response, &r.error) {
                    (Some(resp), _) => Ok(parse_hex(resp).unwrap_or_default()),
                    (None, Some(e)) => Err(e.clone()),
                    (None, None) => Err(r.problem.clone().unwrap_or_else(|| "not sent".into())),
                };
                let took = r.ms.map(|ms| Duration::from_secs_f64(ms.max(0.0) / 1000.0));
                // The number its command took as it went, which a phone showed with it.
                let number = v.get("exchange").and_then(Value::as_u64);
                // A command that got no answer shows why (its error), as your run's does: it
                // failed with no check to tell.
                let verdict = match (r.verdict.as_deref(), &r.problem) {
                    (Some("failed"), Some(why)) => Verdict::Failed(why.clone()),
                    (Some("failed"), None) if reply.is_err() => Verdict::Unchecked,
                    (Some("failed"), None) => Verdict::Failed("failed".into()),
                    (Some("passed"), _) if r.expected.is_some() => Verdict::Passed,
                    _ => Verdict::Unchecked,
                };
                let log = match &reply {
                    Ok(r) => format!("agent > {}\nagent < {}\n", hex_spaced(&sent), hex_spaced(r)),
                    Err(e) => format!("agent > {}\nfailed  {e}\n", hex_spaced(&sent)),
                };
                let id = self
                    .transcript
                    .exchange_as(number, channel, sent, reply, took, verdict);
                // Through a phone: the round trip, the network included, which `ms` leaves out.
                let round_trip = r
                    .round_trip_ms
                    .map(|ms| Duration::from_secs_f64(ms.max(0.0) / 1000.0));
                self.transcript.set_round_trip(id, round_trip);
                let source = self
                    .agent
                    .current
                    .as_ref()
                    .map_or_else(|| "agent".to_string(), |c| c.source.clone());
                self.agent.entries.insert(id, (source, r));
                if let Some(c) = self.agent.current.as_mut() {
                    c.exchange = Some(id);
                }
                self.log(&log);
            }
            Some("message") => {
                let level = match s("level") {
                    Some("error") => Level::Error,
                    Some("warn") => Level::Warning,
                    _ => Level::Info,
                };
                self.transcript
                    .note(level, s("text").unwrap_or_default().to_string());
            }
            Some("check") if v.get("passed") == Some(&Value::Bool(false)) => {
                self.transcript.note(
                    Level::Error,
                    format!("Check failed: {}", s("text").unwrap_or_default()),
                );
            }
            Some("value") => {
                let text = format!("← {}", s("value").unwrap_or_default());
                self.log(&format!("{text}\n"));
                self.transcript.note(Level::Info, text);
            }
            Some("error") => {
                let text = s("message").unwrap_or_default().to_string();
                self.log(&format!("{text}\n"));
                self.transcript.note(Level::Error, text);
            }
            Some("summary") => {
                let n = |k: &str| {
                    v.get(k)
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0)
                };
                // As the person's run says it: "1 command", warnings when there are some.
                let text = format!(
                    "End of the agent's run: {}, {}{}",
                    runner::count(n("commands"), "command"),
                    runner::Run::counts(n("passed"), n("warnings"), n("failed")),
                    s("stopped")
                        .map(|w| format!(". Stopped: {w}"))
                        .unwrap_or_default()
                );
                self.transcript.note(Level::Info, text);
            }
            _ => {}
        }
    }

    /// Commands the agent's call wants to send: allowed for the session already, or the
    /// person's approval asked.
    fn agent_asked(&mut self, a: Asked) {
        // A call ended in the meantime (cancelled, stopped) asks nothing: nothing is sent.
        match self.agent.current.as_ref() {
            Some(c) if !c.cancel.cancelled() => {}
            Some(c) => {
                let _ = a.reply.send(Err(c.stopped_why().into()));
                return;
            }
            None => {
                let _ = a
                    .reply
                    .send(Err("the call ended before the person answered".into()));
                return;
            }
        }
        let client = self
            .agent
            .current
            .as_ref()
            .map(|c| c.client.clone())
            .unwrap_or_else(|| "An agent".into());
        let libraries =
            guard::Guard::load(&self.settings.libraries, &self.settings.trusted_reading);
        let mut declared: Vec<guard::Declared> = Vec::new();
        for c in &a.commands {
            if let Some(d) = libraries.untrusted(c.target, &c.apdu) {
                if !declared.iter().any(|x| x.text() == d.text()) {
                    declared.push(d.clone());
                }
            }
        }
        let phone = self.phone.phones.has(&a.to.reader);
        let mut ap = Approval {
            client,
            script: a.script,
            times: a.times,
            to: a.to,
            phone,
            commands: a.commands,
            declared,
            trust: false,
            reply: a.reply,
            asked: Instant::now(),
            allowance: None,
            _paused: self.agent.current.as_ref().map(|c| c.cancel.pause()),
        };
        if let Some(s) = ap.for_session() {
            if ap.escape() {
                if self.agent.escapes.contains(&ap.to.reader) {
                    let _ = ap.reply.send(Ok(()));
                    return;
                }
            } else {
                let here = self.allowance(&ap.to, s.key);
                if self.agent.approved.contains(&here) {
                    let _ = ap.reply.send(Ok(()));
                    return;
                }
                ap.allowance = Some(here);
            }
        }
        // In front of About and Phones, which hold no call: the person sees the approval at once.
        let at = self
            .dialogs
            .iter()
            .position(|d| matches!(d, Dialog::About | Dialog::Phones))
            .unwrap_or(self.dialogs.len());
        self.dialogs.insert(at, Dialog::Agent(ap));
    }

    /// `--show approval` with `--demo`: the approval an agent's VERIFY asks, to look at it or
    /// capture it. No agent asked for it: the answer goes nowhere, and nothing is sent.
    pub(super) fn show_sample_approval(&mut self) {
        let (reply, _) = mpsc::channel();
        self.dialogs
            .push_back(super::dialogs::Dialog::Agent(Approval {
                client: "An agent".into(),
                script: None,
                times: 1,
                to: Destination {
                    reader: crate::demo::READER.into(),
                    ..Destination::default()
                },
                phone: false,
                commands: vec![Outgoing {
                    target: Target::Card,
                    apdu: vec![0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34],
                    ..Outgoing::default()
                }],
                declared: Vec::new(),
                trust: false,
                reply,
                asked: Instant::now(),
                allowance: None,
                _paused: None,
            }));
    }

    /// Withdraws the approvals of a call already stopped, which may show if its time limit came
    /// as they were asked: nothing is sent, and the person isn't asked for nothing.
    fn withdraw_stopped(&mut self) {
        let Some(why) = self
            .agent
            .current
            .as_ref()
            .filter(|c| c.cancel.cancelled())
            .map(Current::stopped_why)
        else {
            return;
        };
        self.dialogs.retain(|d| match d {
            Dialog::Agent(ap) => {
                let _ = ap.reply.send(Err(why.into()));
                false
            }
            _ => true,
        });
    }

    /// Withdraws the approvals that waited `APPROVAL_WAIT` for the person: nothing is sent, the
    /// agent reads why and what to do, and the exchanges say it.
    fn withdraw_unanswered(&mut self) {
        let late = |ap: &Approval| ap.asked.elapsed() >= APPROVAL_WAIT;
        if !self
            .dialogs
            .iter()
            .any(|d| matches!(d, Dialog::Agent(ap) if late(ap)))
        {
            return;
        }
        for d in std::mem::take(&mut self.dialogs) {
            match d {
                Dialog::Agent(ap) if late(&ap) => {
                    self.transcript.note(
                        Level::Warning,
                        format!(
                            "Withdrawn after {} minutes without an answer, for {}: {}. Nothing \
                             was sent.",
                            APPROVAL_WAIT.as_secs() / 60,
                            ap.client,
                            ap.what()
                        ),
                    );
                    let _ = ap.reply.send(Err(ap.unanswered()));
                }
                d => self.dialogs.push_back(d),
            }
        }
        // The exchanges said it: the call's error needn't again.
        if let Some(c) = self.agent.current.as_mut() {
            c.shown = true;
        }
    }

    /// The person's answer: `ok` sends (or runs), `session` allows the command's CLA and INS
    /// to that card for the rest of the session, or every CCID escape command to that reader.
    pub(super) fn agent_answered(&mut self, ap: Approval, ok: bool, session: bool) {
        if !ok {
            let what = ap.what();
            self.transcript
                .note(Level::Warning, format!("Refused to {}: {what}", ap.client));
            // The exchanges say it: the call's error needn't again.
            if let Some(c) = self.agent.current.as_mut() {
                c.shown = true;
            }
            let _ = ap.reply.send(Err(match &ap.script {
                Some(_) => "the person refused it in ApduStudio's window".into(),
                None => format!("The person refused {what} in ApduStudio's window."),
            }));
            return;
        }
        if ap.trust && !ap.declared.is_empty() {
            for d in &ap.declared {
                let t = d.text();
                if !self.settings.trusted_reading.contains(&t) {
                    self.settings.trusted_reading.push(t);
                }
            }
            self.keep_settings("The trusted reading commands");
            let list: Vec<String> = ap
                .declared
                .iter()
                .map(|d| format!("{} ({})", d.text(), d.name))
                .collect();
            self.transcript.note(
                Level::Info,
                format!(
                    "Trusted as reading, as the libraries declare: {}. An agent sends them \
                     without asking from now on.",
                    list.join(", ")
                ),
            );
        }
        if session && ap.escape() && ap.for_session().is_some() {
            self.agent.escapes.insert(ap.to.reader.clone());
            self.transcript.note(
                Level::Info,
                format!(
                    "Agents may send CCID escape commands to {} until ApduStudio closes, \
                     whatever card it holds.",
                    ap.to.reader
                ),
            );
        } else if session {
            if let (Some(s), Some(asked)) = (ap.for_session(), ap.allowance.clone()) {
                let on = if ap.phone { "on" } else { "in" };
                // The card there now: on a phone, another laid while the approval showed has
                // another activation (§8.2).
                if self.allowance(&ap.to, s.key) == asked {
                    self.agent.approved.push(asked);
                    self.transcript.note(
                        Level::Info,
                        format!(
                            "Agents may send {} to the card {on} {} until ApduStudio closes, the \
                             connection ends, or the card is taken out or changes.",
                            s.name, ap.to.reader
                        ),
                    );
                } else {
                    self.transcript.note(
                        Level::Warning,
                        format!(
                            "The card {on} {} changed while the approval showed: {} isn't \
                             allowed for the session, only this once, on the connection to the \
                             card that was there.",
                            ap.to.reader, s.name
                        ),
                    );
                }
            }
        }
        let _ = ap.reply.send(Ok(()));
    }

    /// What "for the session" allows: the commands `key` starts (CLA and INS, and P1-P2 for
    /// `FF C2`) to the card `to` holds now, over its connection. On a phone, the card is also
    /// told apart by the phone's count of cards laid on it: one taken away and laid again, or
    /// another of the same product (the same ATR), asks again.
    fn allowance(&self, to: &Destination, key: Vec<u8>) -> Allowed {
        Allowed {
            reader: to.reader.clone(),
            atr: to.atr.clone(),
            activation: self.phone.phones.activation(&to.reader),
            connection: to.connection,
            key,
        }
    }

    /// The card in `reader` was taken out, or the connection to it lost its card: what agents
    /// were allowed to send it ends.
    pub(super) fn end_allowances(&mut self, reader: &str) {
        self.agent.approved.retain(|a| a.reader != reader);
    }

    /// The exchanges `keep` lets through, as the `exchanges` tool and **Save** give them.
    pub(super) fn exchange_entries(
        &self,
        keep: impl Fn(&super::transcript::Entry) -> bool,
    ) -> Vec<crate::mcp::ExchangeEntry> {
        let mut list = Vec::new();
        for e in self.transcript.entries().filter(|e| keep(e)) {
            let Body::Exchange {
                channel,
                sent,
                reply,
                took,
                verdict,
                plain,
                via,
                round_trip,
                ..
            } = &e.body
            else {
                continue;
            };
            let (source, record) = match self.agent.entries.get(&e.id) {
                // As the agent's call gave it.
                Some((source, r)) => (source.clone(), r.clone()),
                None => {
                    let times = (*took, *round_trip);
                    let r = window_record(*channel, sent, reply, times, verdict, plain, via);
                    ("window".to_string(), r)
                }
            };
            list.push(crate::mcp::ExchangeEntry {
                number: e.id,
                source,
                record,
            });
        }
        list
    }

    /// The `exchanges` tool in the window: the exchanges it shows, the person's too, in the
    /// shape the tool has without the window (`mcp::ExchangeEntry`).
    fn agent_exchanges(&self, args: &Map<String, Value>) -> Reply {
        if let Err(e) = known("exchanges", args) {
            return Reply::error(e);
        }
        let from = match crate::mcp::from_number(args) {
            Ok(n) => n.unwrap_or(0),
            Err(e) => return Reply::error(e),
        };
        let list = self.exchange_entries(|e| e.id >= from);
        let next = self.transcript.next_id();
        let text = if list.is_empty() {
            if from == 0 {
                "ApduStudio's window has no exchange.".to_string()
            } else {
                format!("No exchange from number {from} in ApduStudio's window.")
            }
        } else {
            list.iter()
                .map(|e| serde_json::to_string(e).expect("an exchange is JSON"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        Reply {
            text: format!("{text}\n{}", crate::mcp::next_line(next)),
            data: Some(json!({ "exchanges": list, "next": next })),
            error: false,
        }
    }
}

/// One of the person's exchanges, as the `exchanges` tool gives it: judged as a run judges a
/// command (`runner::Mark`), by its expected answer when it had one, else by its status word.
/// `times`: how long the card took, and the round trip through a phone.
fn window_record(
    channel: Channel,
    sent: &[u8],
    reply: &Result<Vec<u8>, String>,
    (took, round_trip): (Option<Duration>, Option<Duration>),
    verdict: &Verdict,
    plain: &Option<Vec<u8>>,
    via: &Option<super::transcript::Via>,
) -> ExchangeRecord {
    let target = match channel {
        Channel::Card => Target::Card,
        Channel::Escape => Target::Reader,
    };
    let mut r = ExchangeRecord {
        target: Some(target.keyword().into()),
        reader: via.as_ref().map(|v| v.alias.clone()),
        command: Some(hex_spaced(sent)),
        plain: plain.as_deref().map(hex_spaced),
        ..ExchangeRecord::default()
    };
    let (mark, problem) = match (reply, verdict) {
        (_, Verdict::Failed(why)) => (runner::Mark::Failed, Some(why.clone())),
        (Err(_), _) => (runner::Mark::Failed, None),
        (Ok(_), Verdict::Passed) => (runner::Mark::Passed, None),
        (Ok(resp), Verdict::Unchecked) => match runner::unexpected(target, resp) {
            Some((m, why)) => (m, Some(why)),
            None => (runner::Mark::Passed, None),
        },
    };
    match reply {
        Ok(resp) => {
            r.answer(target, resp, took);
            r.round_trip_ms = round_trip.map(runner::millis);
        }
        Err(e) => r.error = Some(e.clone()),
    }
    r.verdict = Some(mark.word().into());
    r.problem = problem;
    r
}
