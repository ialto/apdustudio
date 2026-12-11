// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Agents in the window. `apdustudio-cli mcp` passes the window an agent's calls through the
//! local channel (`mcp::channel`); the window serves them one at a time, when it is free, with
//! the agent's session (`cli::mcp::Local`), to which the reader thread lends the window's
//! service and connection for the call. Its exchanges show as they go, the commands that don't
//! only read wait for the person's approval, and Esc (or Stop) stops the call.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::transcript::{Body, Channel, Level, Verdict};
use super::{ApduStudio, CardInfo};
use crate::cli::mcp::{known, Ask, Card, Local, Watch};
use crate::js::host::Outgoing;
use crate::mcp::channel::{self, Stream};
use crate::mcp::{guard, Cancel, Reply, Tools};
use crate::scenario::{hex_spaced, parse_hex, Target};
use crate::worker::WorkerError;

/// A call from an agent, as the channel brings it.
pub(super) struct Call {
    id: String,
    tool: String,
    args: Map<String, Value>,
    client: String,
    reply: Sender<Value>,
}

/// What the channel's threads pass the window.
pub(super) enum Incoming {
    Call(Call),
    /// The agent cancelled its call (its id).
    Cancel(String),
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
    /// The agent cancelled the call (its client's time limit, for one), not the person.
    by_agent: bool,
}

/// The answer of an approval still asked when the person stops the agent's call.
const STOPPED_BY_PERSON: &str =
    "the person stopped the call in ApduStudio's window before answering";
/// The answer of an approval still asked when the agent cancels its call.
const CANCELLED_BY_AGENT: &str = "the agent cancelled the call before the person answered";

/// Commands that don't only read, from the reader thread, which waits for the answer.
struct Asked {
    script: Option<PathBuf>,
    commands: Vec<Outgoing>,
    reply: Sender<Result<(), String>>,
}

/// The person's approval asked in a dialog: for one command, or for a `.apdu` script's.
pub(super) struct Approval {
    pub(super) client: String,
    pub(super) script: Option<PathBuf>,
    pub(super) commands: Vec<Outgoing>,
    reply: Sender<Result<(), String>>,
}

impl Approval {
    /// What "for the session" would allow: one card command's CLA and INS, and its name.
    pub(super) fn for_session(&self) -> Option<((u8, u8), String)> {
        if self.script.is_some() {
            return None;
        }
        let [c] = &self.commands[..] else {
            return None;
        };
        if c.target != Target::Card || c.apdu.len() < 2 {
            return None;
        }
        let name = guard::name(c.target, &c.apdu);
        let name = name.strip_prefix("a command ").unwrap_or(&name).to_string();
        Some(((c.apdu[0], c.apdu[1]), name))
    }

    fn what(&self) -> String {
        match (&self.script, &self.commands[..]) {
            (Some(p), _) => format!("the run of {}", p.display()),
            (None, [c]) => format!(
                "{}, {}",
                hex_spaced(&c.apdu),
                guard::name(c.target, &c.apdu)
            ),
            (None, _) => "its commands".into(),
        }
    }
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
    /// The channel's name, or why the window doesn't serve agents.
    pub(super) channel: Option<Result<String, String>>,
    /// The agent of the latest call ("Claude Code").
    pub(super) client: Option<String>,
    /// The card commands the person allowed for the session: CLA and INS.
    approved: HashSet<(u8, u8)>,
    /// The exchanges the agent's calls made, by their entry in the transcript.
    entries: HashSet<u64>,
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
            channel: None,
            client: None,
            approved: HashSet::new(),
            entries: HashSet::new(),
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
            };
            if tx.send(Incoming::Call(call)).is_err() {
                break;
            }
            wake(&ctx);
            let reply = answered.recv().unwrap_or_else(|_| {
                Reply::error("ApduStudio's window dropped the call: it was cancelled.").to_json()
            });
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

    /// The exchanges the agent's calls made.
    #[cfg(test)]
    pub(super) fn agent_entries(&self) -> &HashSet<u64> {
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
            }
        }
        self.agent_lines();
        while let Ok(a) = self.agent.asks.try_recv() {
            self.agent_asked(a);
        }
        if self.agent.current.is_none() && self.idle() && self.waiting.is_none() {
            if let Some(c) = self.agent.queue.pop_front() {
                self.start_agent_call(c);
            }
        }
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
            self.agent.cancelled.insert(id);
        }
    }

    /// A new session for the agent: the person approves its commands, the exchanges show its
    /// lines.
    fn agent_session(&self) -> Local {
        let (asks, ctx) = (self.agent.asks_tx.clone(), self.agent.ctx.clone());
        let ask: Ask = Arc::new(move |script: Option<&Path>, commands: &[Outgoing]| {
            let (reply, answer) = mpsc::channel();
            asks.send(Asked {
                script: script.map(Path::to_path_buf),
                commands: commands.to_vec(),
                reply,
            })
            .map_err(|_| "ApduStudio's window closed.".to_string())?;
            wake(&ctx);
            answer
                .recv()
                .unwrap_or_else(|_| Err("the call ended before the person answered".into()))
        });
        let (lines, ctx) = (self.agent.lines_tx.clone(), self.agent.ctx.clone());
        let watch: Watch = Box::new(move |l: &str| {
            let _ = lines.send(l.to_string());
            wake(&ctx);
        });
        Local::window(ask, watch)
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
        let lent = self.connection();
        let before = lent.as_ref().map(|(n, i)| (n.clone(), i.atr.clone()));
        let cancel = Cancel::default();
        let (tool, args, stop) = (c.tool.clone(), c.args, cancel.clone());
        self.status = format!("{who}: {}. Esc stops it.", c.tool);
        self.agent.current = Some(Current {
            id: c.id,
            tool: c.tool,
            client: who,
            cancel,
            reply: c.reply,
            shown: false,
            by_agent: false,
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
        let reply = match r {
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
        self.status = if cur.cancel.cancelled() && !cur.cancel.timed_out() {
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
                self.card_open = false;
                self.card_info = None;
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
                self.waiting = None;
                self.share = info.share;
                self.proto = info.proto;
                self.transcript.note_connected(
                    format!(
                        "{who} connected to {name} ({:?}, protocol {})\nATR {}",
                        info.share,
                        info.protocol,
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
                let channel = match s("target") {
                    Some("reader") => Channel::Escape,
                    _ => Channel::Card,
                };
                let sent = s("command")
                    .and_then(|h| parse_hex(h).ok())
                    .unwrap_or_default();
                let reply = match (s("response"), s("error")) {
                    (Some(r), _) => Ok(parse_hex(r).unwrap_or_default()),
                    (None, Some(e)) => Err(e.to_string()),
                    (None, None) => Err(s("problem").unwrap_or("not sent").to_string()),
                };
                let took = v
                    .get("ms")
                    .and_then(Value::as_f64)
                    .map(|ms| Duration::from_secs_f64(ms / 1000.0));
                let verdict = match s("verdict") {
                    Some("failed") => Verdict::Failed(s("problem").unwrap_or("failed").into()),
                    Some("passed") if s("expected").is_some() => Verdict::Passed,
                    _ => Verdict::Unchecked,
                };
                let log = match &reply {
                    Ok(r) => format!("agent > {}\nagent < {}\n", hex_spaced(&sent), hex_spaced(r)),
                    Err(e) => format!("agent > {}\nfailed  {e}\n", hex_spaced(&sent)),
                };
                let id = self
                    .transcript
                    .exchange(channel, sent, reply, took, verdict);
                self.agent.entries.insert(id);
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
                let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
                let text = format!(
                    "End of the agent's run: {} commands, {} passed, {} warnings, {} failed{}",
                    n("commands"),
                    n("passed"),
                    n("warnings"),
                    n("failed"),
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
        let client = self
            .agent
            .current
            .as_ref()
            .map(|c| c.client.clone())
            .unwrap_or_else(|| "An agent".into());
        let ap = Approval {
            client,
            script: a.script,
            commands: a.commands,
            reply: a.reply,
        };
        if let Some((key, _)) = ap.for_session() {
            if self.agent.approved.contains(&key) {
                let _ = ap.reply.send(Ok(()));
                return;
            }
        }
        self.dialogs.push_back(super::dialogs::Dialog::Agent(ap));
    }

    /// The person's answer: `ok` sends (or runs), `session` allows the command's CLA and INS
    /// for the rest of the session.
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
        if session {
            if let Some((key, name)) = ap.for_session() {
                self.agent.approved.insert(key);
                self.transcript.note(
                    Level::Info,
                    format!("{} may send {name} until ApduStudio closes.", ap.client),
                );
            }
        }
        let _ = ap.reply.send(Ok(()));
    }

    /// The `exchanges` tool in the window: the exchanges it shows, the person's too.
    fn agent_exchanges(&self, args: &Map<String, Value>) -> Reply {
        if let Err(e) = known("exchanges", args) {
            return Reply::error(e);
        }
        let from = match args.get("from") {
            None | Some(Value::Null) => 0,
            Some(v) => match v.as_f64() {
                Some(n) if n >= 0.0 => n as u64,
                _ => return Reply::error(format!("from is a number: {v}")),
            },
        };
        let mut list = Vec::new();
        for e in self.transcript.entries().filter(|e| e.id >= from) {
            let Body::Exchange {
                channel,
                sent,
                reply,
                took,
                verdict,
                ..
            } = &e.body
            else {
                continue;
            };
            let card = *channel == Channel::Card;
            let mut x = json!({
                "number": e.id,
                "source": if self.agent.entries.contains(&e.id) { "agent" } else { "window" },
                "target": if card { "card" } else { "reader" },
                "command": hex_spaced(sent),
            });
            match reply {
                Ok(r) => {
                    x["response"] = json!(hex_spaced(r));
                    if card && r.len() >= 2 {
                        x["sw"] = json!(format!("{:02X}{:02X}", r[r.len() - 2], r[r.len() - 1]));
                    }
                }
                Err(why) => x["error"] = json!(why),
            }
            if let Some(t) = took {
                x["ms"] = json!(crate::mcp::millis(*t));
            }
            match verdict {
                Verdict::Unchecked => {}
                Verdict::Passed => x["verdict"] = json!("passed"),
                Verdict::Failed(why) => {
                    x["verdict"] = json!("failed");
                    x["problem"] = json!(why);
                }
            }
            list.push(x);
        }
        let next = self.transcript.next_id();
        let text = if list.is_empty() {
            if from == 0 {
                "ApduStudio's window has no exchange.".to_string()
            } else {
                format!("No exchange from number {from} in ApduStudio's window.")
            }
        } else {
            list.iter()
                .map(Value::to_string)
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
