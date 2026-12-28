// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The MCP server (Model Context Protocol): an agent works with the card in a reader through
//! ApduStudio's tools, in a session that stays open between its calls. JSON-RPC 2.0, one
//! message per line on standard input and output (`apdustudio-cli mcp`). This module speaks
//! the protocol, lists the tools and serves the prompts (`prompts`); `cli` serves the tools,
//! or hands them to the window when it is open (`channel`), and `guard` says which commands go
//! without the person's approval.

pub mod channel;
pub mod guard;
pub mod prompts;

use std::io::{BufRead, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// The protocol versions this server speaks, the latest first. A client asking for another
/// one gets the latest.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What the agent's model reads first: what ApduStudio is, and its rules, with `guard` (what
/// becomes of a command that doesn't only read, as the server was started: `Tools::guard`)
/// after the reading commands.
pub fn instructions(guard: &str) -> String {
    format!("{ABOUT} {guard}{LIBRARIES}{WINDOW}")
}

/// The instructions up to the rule of the commands that don't only read.
const ABOUT: &str = "\
ApduStudio sends commands (APDUs) to smart cards through PC/SC, in a session that stays open \
between your calls: connect to a reader, send commands, run scripts (.apdu, .js), evaluate \
JavaScript with its API.

Any card may be on the reader, a test card or a real one: the person answers for the cards \
they use and for what they have you do with them. The commands, the answers and what a script \
prints (keys included) reach your model.

Reading commands go at once: SELECT, READ BINARY, READ RECORD, GET DATA, GET CHALLENGE and \
GET RESPONSE in the ISO/IEC 7816-4 interindustry class, PC/SC's GET DATA and READ BINARY \
(class FF), and the commands the person's libraries declare as reading (apdustudio.json) once \
the person trusts them.";

/// What becomes of a command that doesn't only read, by default.
pub const ASKED: &str = "\
Any other command (one that writes, verifies a PIN or authenticates, whose counters can block a \
card, or a CCID escape command) waits for the person's approval in ApduStudio's window, and is \
refused when the window isn't open.";

/// The instructions after the rule of the commands that don't only read.
const LIBRARIES: &str = "

ApduStudio stays generic: what a family of cards needs (GlobalPlatform, Calypso, EMV...) lives \
in JavaScript libraries, in the person's library folders. Use them with import() in eval, or \
in scripts you run. The API's declarations, with a word on each function: the reference tool; \
the reference with examples: docs/js-api.md in https://github.com/ialto/apdustudio.";

/// The instructions' end: the person comes first in the window.
const WINDOW: &str = "

With ApduStudio's window open, your calls go through it, beside the person. A call that needs \
the card doesn't start while the window waits for their answer (a script's form or question, \
a wait for a card): it is told so at once. While their run or command goes on, it waits up to \
5 seconds, then is told the same. Call again once they are done; readers, exchanges, describe \
and reference answer meanwhile.";

/// A tool's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// What the model reads.
    pub text: String,
    /// The same, structured (`structuredContent`). Some clients give the agent this part alone
    /// when there is one: it holds all that the text says, in fields, the words the text adds
    /// in `notes` (`Reply::note`).
    pub data: Option<Value>,
    /// The tool failed: the model should read why.
    pub error: bool,
}

impl Reply {
    pub fn text(text: impl Into<String>) -> Reply {
        Reply {
            text: text.into(),
            ..Reply::default()
        }
    }

    pub fn error(text: impl Into<String>) -> Reply {
        Reply {
            text: text.into(),
            data: None,
            error: true,
        }
    }

    /// Adds `note` to the text, before it or after it, and to the structured part's `notes`
    /// when there is one, in the same place: a client that gives the agent that part alone
    /// tells it too.
    pub fn note(&mut self, note: &str, before: bool) {
        self.text = if before {
            format!("{note}\n{}", self.text)
        } else {
            format!("{}\n\n{note}", self.text.trim_end())
        };
        if let Some(Value::Object(d)) = &mut self.data {
            if let Value::Array(notes) = d.entry("notes").or_insert_with(|| json!([])) {
                let note = json!(note.trim_end());
                if before {
                    notes.insert(0, note);
                } else {
                    notes.push(note);
                }
            }
        }
    }

    /// As a `tools/call` result.
    pub fn to_json(&self) -> Value {
        let mut r = json!({
            "content": [{ "type": "text", "text": self.text }],
            "isError": self.error,
        });
        if let Some(d @ Value::Object(_)) = &self.data {
            r["structuredContent"] = d.clone();
        }
        r
    }

    /// Back from a `tools/call` result (the window's answers).
    pub fn from_json(v: &Value) -> Reply {
        let text = v["content"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        Reply {
            text,
            data: v.get("structuredContent").cloned(),
            error: v["isError"].as_bool().unwrap_or(false),
        }
    }
}

/// Tells a running tool that its call is cancelled (the client's `notifications/cancelled`,
/// or its time limit): sets a flag and calls the hook the tool set, which stops its script.
#[derive(Clone, Default)]
pub struct Cancel(Arc<CancelState>);

#[derive(Default)]
struct CancelState {
    cancelled: AtomicBool,
    timed_out: AtomicBool,
    hook: Mutex<Option<Box<dyn Fn() + Send>>>,
    paused: Mutex<Paused>,
}

/// When the clock of `Cancel::after` stops (`Cancel::pause`).
#[derive(Default)]
struct Paused {
    /// The pauses going on.
    depth: u32,
    /// Since when, while one goes on.
    since: Option<Instant>,
    /// The time stopped by those that ended.
    total: Duration,
}

/// How often a stopped clock looks whether it goes again.
const PAUSED_POLL: Duration = Duration::from_millis(50);

impl Cancel {
    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// Whether the cancel came from the time limit (`after`).
    pub fn timed_out(&self) -> bool {
        self.0.timed_out.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
        if let Ok(h) = self.0.hook.lock() {
            if let Some(h) = h.as_ref() {
                h();
            }
        }
    }

    /// Calls `hook` on a cancel (at once if the call is cancelled already), until
    /// `clear_hook`. The flag is read once the hook is set: a cancel in between calls it.
    pub fn on_cancel(&self, hook: impl Fn() + Send + 'static) {
        let Ok(mut h) = self.0.hook.lock() else {
            return hook();
        };
        let h = h.insert(Box::new(hook));
        if self.cancelled() {
            h();
        }
    }

    pub fn clear_hook(&self) {
        if let Ok(mut h) = self.0.hook.lock() {
            *h = None;
        }
    }

    /// Cancels the call after `limit`, unless the returned watchdog is dropped first. The time
    /// the clock is stopped (`pause`) doesn't count.
    pub fn after(&self, limit: Duration) -> Watchdog {
        let (tx, rx) = mpsc::channel::<()>();
        let me = self.clone();
        let (start, before) = (Instant::now(), self.stopped_for());
        std::thread::spawn(move || me.watch(&rx, limit, start, before));
        Watchdog(Some(tx))
    }

    /// The watchdog's thread: waits for `limit` from `start`, or for the watchdog's end (`rx`).
    /// `before` is how long the clock had been stopped at `start`.
    fn watch(&self, rx: &mpsc::Receiver<()>, limit: Duration, start: Instant, before: Duration) {
        loop {
            let stopped = self.stopped_for().saturating_sub(before);
            let used = start.elapsed().saturating_sub(stopped);
            let wait = if self.paused() {
                PAUSED_POLL
            } else {
                limit.saturating_sub(used)
            };
            // The watchdog's end counts first: a loaded machine can run this thread past the limit
            // of a call that ended in time.
            if !matches!(rx.recv_timeout(wait), Err(mpsc::RecvTimeoutError::Timeout)) {
                return;
            }
            if wait.is_zero() {
                self.time_out();
                return;
            }
        }
    }

    /// Stops the call as its time limit does (`after`).
    pub fn time_out(&self) {
        self.0.timed_out.store(true, Ordering::Relaxed);
        self.cancel();
    }

    /// Stops the clock of `after` until the returned pause is dropped: while the person reads an
    /// approval, the time limit, which is the card's, waits.
    pub fn pause(&self) -> Pause {
        let mut p = self.paused_state();
        p.depth += 1;
        if p.depth == 1 {
            p.since = Some(Instant::now());
        }
        Pause(self.clone())
    }

    fn paused_state(&self) -> std::sync::MutexGuard<'_, Paused> {
        self.0
            .paused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn paused(&self) -> bool {
        self.paused_state().depth > 0
    }

    /// How long the clock has been stopped in all, the pause going on included.
    fn stopped_for(&self) -> Duration {
        let p = self.paused_state();
        p.total + p.since.map_or(Duration::ZERO, |t| t.elapsed())
    }
}

/// Ends `Cancel::after`'s wait when dropped.
pub struct Watchdog(#[allow(dead_code)] Option<mpsc::Sender<()>>);

/// The clock of `Cancel::after` stopped, until this is dropped (`Cancel::pause`).
pub struct Pause(Cancel);

impl Drop for Pause {
    fn drop(&mut self) {
        let mut p = self.0.paused_state();
        p.depth = p.depth.saturating_sub(1);
        if p.depth == 0 {
            if let Some(t) = p.since.take() {
                p.total += t.elapsed();
            }
        }
    }
}

/// What serves the tools: the terminal program, or the window through it.
pub trait Tools {
    /// The client said who it is (`initialize`'s `clientInfo`).
    fn client(&mut self, _name: &str) {}
    /// What becomes of a command that doesn't only read, for the agent's instructions: by
    /// default the window asks the person, and without it the command is refused.
    fn guard(&self) -> String {
        ASKED.to_string()
    }
    /// Calls the tool `name` with `args`; `cancel` says when the client gives up.
    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply;
    /// A call panicked (a bug): drops what it may have left half done, and says what for
    /// the agent.
    fn recover(&mut self) -> Option<String> {
        None
    }
}

/// The issues of ApduStudio, where a bug is reported.
pub const ISSUES: &str = "https://github.com/ialto/apdustudio/issues";

/// An exchange's time in milliseconds, to the microsecond (20.085, not 20.084999999999997).
pub use crate::runner::millis;

/// One exchange of the `exchanges` tool, the same with the window open or not: its number, the
/// call that made it ("send", "run x.js", "eval") or "window" for the person's, and what it
/// did.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ExchangeEntry {
    pub number: u64,
    pub source: String,
    #[serde(flatten)]
    pub record: crate::runner::ExchangeRecord,
}

/// Where a tool call's exchanges came from, as the `exchanges` tool says it: the tool, and
/// for `run` the script's file name.
pub fn exchange_source(tool: &str, args: &serde_json::Map<String, serde_json::Value>) -> String {
    match args.get("script").and_then(serde_json::Value::as_str) {
        Some(p) if tool == "run" => format!(
            "run {}",
            std::path::Path::new(p)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        ),
        _ => tool.to_string(),
    }
}

/// The `exchanges` tool's `from`: a whole number, written as a number or as text.
pub fn from_number(
    args: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<u64>, String> {
    use serde_json::Value;
    let n = match args.get("from") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(_) => None,
    };
    match n {
        Some(n) if n >= 0.0 && n.fract() == 0.0 => Ok(Some(n as u64)),
        _ => Err(format!(
            "from is a whole number: {}",
            args.get("from")
                .map(ToString::to_string)
                .unwrap_or_default()
        )),
    }
}

/// The exchanges reply's last line: the `next` of its data, for the clients that show the
/// agent the text only.
pub fn next_line(next: u64) -> String {
    format!("next: {next} (the number to ask from next time)")
}

/// Calls `tools`' `name`; a panic (a bug) becomes an error for the agent, and the server
/// goes on serving instead of ending with it (the client would only see its connection close).
pub(crate) fn call_safely(
    tools: &mut dyn Tools,
    name: &str,
    args: &Map<String, Value>,
    cancel: &Cancel,
) -> Reply {
    match panic::catch_unwind(AssertUnwindSafe(|| tools.call(name, args, cancel))) {
        Ok(r) => r,
        Err(p) => {
            let why = crate::worker::panic_text(p.as_ref());
            let done = tools.recover().map(|d| format!(" {d}")).unwrap_or_default();
            Reply::error(format!(
                "{name} failed on an internal error of ApduStudio: {why}. It goes on \
                 serving.{done} This is a bug: please report it at {ISSUES}."
            ))
        }
    }
}

/// The output both threads write messages to.
pub type Output = Arc<Mutex<dyn Write + Send>>;

/// Writes one message on its own line.
fn send(out: &Output, msg: &Value) {
    if let Ok(mut o) = out.lock() {
        let _ = writeln!(o, "{msg}");
        let _ = o.flush();
    }
}

fn answer(out: &Output, id: &Value, result: Value) {
    send(
        out,
        &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    );
}

fn failure(out: &Output, id: &Value, code: i64, message: &str) {
    send(
        out,
        &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    );
}

/// JSON-RPC's error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// The call being served and its cancel, and the calls cancelled before they started.
#[derive(Default)]
struct Calls {
    current: Option<(Value, Cancel)>,
    cancelled: Vec<Value>,
}

type Current = Arc<Mutex<Calls>>;

/// Serves MCP on `input` and `output` with `tools` until the input ends. A thread reads the
/// messages, so that a cancel or a ping is seen while a tool runs; the calls are served one
/// at a time, in their order.
pub fn serve(input: Box<dyn BufRead + Send>, output: Output, tools: &mut dyn Tools) {
    let (tx, rx) = mpsc::channel::<Value>();
    let current: Current = Arc::default();
    let reader = {
        let out = output.clone();
        let current = current.clone();
        std::thread::Builder::new()
            .name("mcp input".into())
            .spawn(move || read_messages(input, &out, &current, &tx))
    };
    if reader.is_err() {
        return;
    }
    for msg in rx {
        handle(&msg, &output, &current, tools);
    }
}

/// Reads `input`'s messages: answers pings and cancels the current call at once, and hands
/// the others to the loop that serves them.
fn read_messages(
    mut input: Box<dyn BufRead + Send>,
    out: &Output,
    current: &Current,
    tx: &mpsc::Sender<Value>,
) {
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match input.read_until(b'\n', &mut raw) {
            // The end of the input cancels nothing: the calls already read are served, as a
            // client that writes its requests then closes its input expects (see "Agents over
            // MCP" under "What 1.2.0 implements" in docs/js-scripts.md).
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // A line that isn't UTF-8 is a message to refuse, not the end of the session.
        let Ok(line) = std::str::from_utf8(&raw) else {
            failure(out, &Value::Null, PARSE_ERROR, "not UTF-8 text");
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        let msgs = match serde_json::from_str::<Value>(line) {
            Ok(Value::Array(items)) if items.is_empty() => {
                failure(out, &Value::Null, INVALID_REQUEST, "an empty batch");
                continue;
            }
            Ok(Value::Array(items)) => items,
            Ok(m) => vec![m],
            Err(e) => {
                failure(out, &Value::Null, PARSE_ERROR, &format!("not JSON: {e}"));
                continue;
            }
        };
        for m in msgs {
            if !m.is_object() {
                failure(
                    out,
                    &Value::Null,
                    INVALID_REQUEST,
                    "a message is a JSON object",
                );
                continue;
            }
            match m["method"].as_str() {
                Some("notifications/cancelled") => {
                    let id = &m["params"]["requestId"];
                    if let Ok(mut c) = current.lock() {
                        match &c.current {
                            Some((cur, cancel)) if cur == id => cancel.cancel(),
                            _ => {
                                // Those that came after their call ended stay: the last only.
                                if c.cancelled.len() >= 100 {
                                    c.cancelled.remove(0);
                                }
                                c.cancelled.push(id.clone());
                            }
                        }
                    }
                }
                Some("ping") if m.get("id").is_some() => answer(out, &m["id"], json!({})),
                _ => {
                    if tx.send(m).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// Serves one message.
fn handle(msg: &Value, out: &Output, current: &Current, tools: &mut dyn Tools) {
    let id = msg.get("id");
    let Some(method) = msg["method"].as_str() else {
        // An answer to a request of ours (none is sent), or nonsense.
        if let Some(id) = id {
            if msg.get("result").is_none() && msg.get("error").is_none() {
                failure(out, id, INVALID_REQUEST, "a request needs a method");
            }
        }
        return;
    };
    let params = &msg["params"];
    let Some(id) = id else {
        // Notifications (initialized, cancelled after the fact...): nothing to answer.
        return;
    };
    match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS
                .iter()
                .find(|v| **v == asked)
                .unwrap_or(&VERSIONS[0]);
            let client = params["clientInfo"]["title"]
                .as_str()
                .or(params["clientInfo"]["name"].as_str())
                .unwrap_or("an agent");
            tools.client(client);
            answer(
                out,
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "prompts": { "listChanged": false },
                    },
                    "serverInfo": {
                        "name": "apdustudio",
                        "title": "ApduStudio",
                        "version": crate::app::APP_VERSION,
                    },
                    "instructions": instructions(&tools.guard()),
                }),
            );
        }
        "tools/list" => answer(out, id, json!({ "tools": list() })),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return failure(out, id, INVALID_PARAMS, "tools/call needs a tool's name");
            };
            if !TOOLS.iter().any(|t| t.name == name) {
                return failure(out, id, INVALID_PARAMS, &format!("unknown tool: {name}"));
            }
            let args = match &params["arguments"] {
                Value::Object(m) => m.clone(),
                Value::Null => Map::new(),
                _ => return failure(out, id, INVALID_PARAMS, "arguments must be an object"),
            };
            let cancel = Cancel::default();
            if let Ok(mut c) = current.lock() {
                if let Some(i) = c.cancelled.iter().position(|x| x == id) {
                    // Cancelled before it started: no answer, as for any cancelled request.
                    c.cancelled.remove(i);
                    return;
                }
                c.current = Some((id.clone(), cancel.clone()));
            }
            let reply = call_safely(tools, name, &args, &cancel);
            if let Ok(mut c) = current.lock() {
                c.current = None;
            }
            if !cancel.cancelled() || cancel.timed_out() {
                answer(out, id, reply.to_json());
            }
        }
        "prompts/list" => answer(out, id, json!({ "prompts": prompts::list() })),
        "prompts/get" => match prompts::get(params) {
            Ok(r) => answer(out, id, r),
            Err(e) => failure(out, id, INVALID_PARAMS, &e),
        },
        _ => failure(
            out,
            id,
            METHOD_NOT_FOUND,
            &format!("ApduStudio serves tools and prompts, not {method}"),
        ),
    }
}

/// A tool, as `tools/list` gives it.
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Its arguments' JSON Schema properties, as JSON text.
    pub properties: &'static str,
    pub required: &'static [&'static str],
    /// It changes nothing (MCP's readOnlyHint).
    pub read_only: bool,
    /// It may undo what was done (MCP's destructiveHint), for a tool that changes something.
    pub destructive: bool,
}

/// The tools. Their arguments are checked by whoever serves them.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "readers",
        title: "Readers",
        description: "Lists the smart card readers, with the card in each (its ATR), and says \
            which one the session is connected to.",
        properties: "{}",
        required: &[],
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "connect",
        title: "Connect",
        description: "Connects the session to the card in a reader. The session's earlier \
            connection ends first, its card left as it is. Returns the reader, the protocol \
            and the ATR, decoded.",
        properties: r#"{
            "reader": { "type": "string", "description": "The reader: its name, part of it, or its number in readers. Default: the first reader." },
            "share": { "type": "string", "enum": ["shared", "exclusive", "direct"], "description": "Default shared. direct reaches the reader without a card." },
            "protocol": { "type": "string", "enum": ["any", "t0", "t1"], "description": "Default any." }
        }"#,
        required: &[],
        read_only: false,
        // It writes nothing to the card.
        destructive: false,
    },
    Tool {
        name: "disconnect",
        title: "Disconnect",
        description: "Ends the session's connection to the card.",
        properties: r#"{
            "disposition": { "type": "string", "enum": ["leave", "reset", "unpower"], "description": "What happens to the card. Default leave." }
        }"#,
        required: &[],
        read_only: false,
        // reset and unpower end what the card holds for the session (a secure channel, say).
        destructive: true,
    },
    Tool {
        name: "send",
        title: "Send a command",
        description: "Sends one command to the connected card (an APDU in hex), or to its \
            reader as a CCID escape command (to: reader). Returns the answer, its status \
            word and meaning, and the command and the answer decoded by ISO/IEC 7816-4 and \
            by the registered decoders. Reading commands go at once; any other waits for the \
            person's approval in ApduStudio's window, and is refused without the window. \
            With no connection, connects to the first reader.",
        properties: r#"{
            "command": { "type": "string", "description": "The command in hex, spaces allowed: 00 A4 04 00 06 F04150445501 00" },
            "to": { "type": "string", "enum": ["card", "reader"], "description": "Default card." },
            "code": { "type": "integer", "description": "An escape command's control code. Default: the one the reader lists." },
            "follow_up": { "type": "boolean", "description": "Send GET RESPONSE after 61xx, and the command again with the right Le after 6Cxx, giving the whole answer. Default true; in ApduStudio's window, as its \"Follow 61xx / 6Cxx\" box says." },
            "timeout": { "type": "number", "description": "Seconds to wait for the answer: then ApduStudio stops waiting, and says so. Default 60." }
        }"#,
        required: &["command"],
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "describe",
        title: "Describe a script",
        description: "Describes a script (.apdu or .js) without running it: its description, \
            its parameters and their kinds, its readers, its commands.",
        properties: r#"{
            "script": { "type": "string", "description": "The script's path, best absolute: a relative one is read from the folder ApduStudio was started in." }
        }"#,
        required: &["script"],
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "run",
        title: "Run a script",
        description: "Runs a script (.apdu or .js) on the connected card, as `apdustudio-cli \
            run --json` does: returns its JSON lines (the exchanges, messages, checks, files \
            and summary) and its exit code (0 passed, 1 a command or check failed, 2 not \
            run, 3 the script's own error). A parameter or question with no value given \
            takes its default, else stops the run. Its commands are filtered as send's. \
            With no connection, connects to the first reader.",
        properties: r#"{
            "script": { "type": "string", "description": "The script's path, best absolute: a relative one is read from the folder ApduStudio was started in." },
            "params": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Parameters and answers to questions, by name, as text: { \"aid\": \"F04150445501\" }" },
            "readers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "The reader of each alias of a script's meta.readers but the first: { \"sam\": \"SAM\" }" },
            "iterations": { "type": "integer", "minimum": 1, "description": "Default 1." },
            "timeout": { "type": "number", "description": "Seconds before the run stops, a command the reader hasn't answered too. Default 300." }
        }"#,
        required: &["script"],
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "eval",
        title: "Evaluate JavaScript",
        description: "Evaluates JavaScript in the session's console, as ApduStudio's window \
            does: the functions of apdustudio, apdustudio/crypto and apdustudio/ui are \
            globals (reader, apdu, bytes, hex, tlv, expect, aes, cmac, rsa, ec...), and the \
            modules too (crypto, decode, ui, fs). Variables last from one call to the next, so \
            a let or const declared again fails: put the code in a block { ... } to keep its \
            names to itself. TextEncoder and TextDecoder (UTF-8) are there, as fromText and \
            toText. await and import() work at the top level, import() from the library folders. \
            reader() is the connected card. Returns the value, and what the code did as \
            JSON lines (exchanges, console lines, checks). Its commands are filtered as \
            send's.",
        properties: r#"{
            "code": { "type": "string", "description": "JavaScript: let r = reader().send(\"00 84 00 00 08\"); r.data" },
            "timeout": { "type": "number", "description": "Seconds before it stops, a command the reader hasn't answered too. Default 60." }
        }"#,
        required: &["code"],
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "exchanges",
        title: "Exchanges",
        description: "The session's exchanges, numbered, from number `from`: those of send, \
            run and eval, and with the window open those the person sent too. Each gives \
            the command, the answer, its status word and time, and where it came from; \
            `next` is the number to ask from next time.",
        properties: r#"{
            "from": { "type": "integer", "minimum": 1, "description": "The first exchange's number. Default 1." }
        }"#,
        required: &[],
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "reference",
        title: "The JavaScript API",
        description: "The JavaScript API's declarations (TypeScript, with a word on each \
            function and its options): what eval and scripts can call. The file \
            apdustudio-cli init writes as apdustudio.d.ts, for this version of ApduStudio. \
            Read it before writing code for eval or a script.",
        properties: r#"{
            "module": { "type": "string", "enum": ["apdustudio", "apdustudio/crypto", "apdustudio/decode", "apdustudio/ui", "apdustudio/fs"], "description": "One module only. Default: all of them." }
        }"#,
        required: &[],
        read_only: true,
        destructive: false,
    },
];

/// The tools as `tools/list` gives them.
pub fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|t| {
            let properties: Value =
                serde_json::from_str(t.properties).unwrap_or_else(|_| json!({}));
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": t.required,
                    "additionalProperties": false,
                },
                "annotations": {
                    "title": t.title,
                    "readOnlyHint": t.read_only,
                    "destructiveHint": t.destructive,
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
