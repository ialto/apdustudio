// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli mcp`: the MCP server's tools. Its session holds the connection to the card
//! between the agent's calls, and a console engine for `eval`.
//!
//! When ApduStudio's window is open, the calls go to it through the local channel
//! (`mcp::channel`): the window serves them with a session of its own, to which it lends its
//! connection, and the person approves there the commands that don't only read. Without the
//! window, this program serves them, and only the commands that read go (`mcp::guard`),
//! unless `--allow-all-commands`.

use std::io::{self, BufReader};
use std::path::Path;

use serde_json::{json, Map, Value};

use super::*;
use crate::js::engine::Console;
use crate::js::host::Served;
use crate::mcp::guard::{self, Guard as Reading};
use crate::mcp::{self as protocol, channel, Reply, Tools};
use crate::reader::{Error, ReaderStatus};
use crate::scenario::parse_hex;

/// Serves MCP on the standard input and output until the input ends.
pub(super) fn serve_stdio(a: RunArgs, s: Serving, open: SystemOpener, err: &mut dyn Write) -> u8 {
    let _ = writeln!(
        err,
        "apdustudio-cli {}: MCP server on standard input and output{}{}",
        crate::app::APP_VERSION,
        if s.all {
            "; every command goes (--allow-all-commands)"
        } else {
            ""
        },
        if s.no_window {
            "; never through the window"
        } else {
            ""
        }
    );
    let permit = if s.all { Permit::All } else { Permit::Reading };
    let mut tools = Attaching::new(Local::new(a, permit, open), channel::default_name());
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

impl Tools for Attaching {
    fn client(&mut self, name: &str) {
        if !name.trim().is_empty() {
            self.client = name.trim().to_string();
        }
    }

    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply {
        let window = (!self.no_window)
            .then(|| channel::connect(&self.channel))
            .flatten();
        let Some(mut window) = window else {
            let mut r = self.local.call(name, args, cancel);
            if self.attached == Some(true) {
                r.text = format!(
                    "(ApduStudio's window closed: apdustudio-cli serves the session again, \
                     with a connection of its own; it sends reading commands only.)\n{}",
                    r.text
                );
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
            r.text = format!(
                "(ApduStudio's window is open: it serves the session, with its connection. The \
                 person sees your calls there, and approves the commands that don't only \
                 read.)\n{}",
                r.text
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
/// commands are in (asked once, before it runs); None: one command, about to go.
pub(crate) type Ask = Arc<dyn Fn(Option<&Path>, &[Outgoing]) -> Result<(), String> + Send + Sync>;

/// Which commands go.
#[derive(Clone)]
pub(crate) enum Permit {
    /// Those that read (no window).
    Reading,
    /// Every one (`--allow-all-commands`).
    All,
    /// Those that read, and those the person approves (the window).
    Ask(Ask),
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
    /// The session's exchanges, numbered from 1.
    exchanges: Vec<Value>,
    watch: Option<Watch>,
}

/// The default time limits of `run` and `eval`, in seconds.
const RUN_LIMIT: f64 = 300.0;
const EVAL_LIMIT: f64 = 60.0;

impl Local {
    pub(super) fn new(base: RunArgs, permit: Permit, open: SystemOpener) -> Local {
        Local {
            base,
            permit,
            open,
            system: None,
            card: None,
            decoding: None,
            decoded_for: None,
            console: None,
            exchanges: Vec::new(),
            watch: None,
        }
    }

    /// The window's session: the person approves the commands that don't only read (`ask`),
    /// and the window shows the lines of each call as they come (`watch`). Its service and
    /// connection are the window's, lent for each call.
    pub(crate) fn window(ask: Ask, watch: Watch) -> Local {
        let mut l = Local::new(
            RunArgs::new(PathBuf::new()),
            Permit::Ask(ask),
            Box::new(|| Err(Error::NoService)),
        );
        l.watch = Some(watch);
        l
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
    }

    /// And takes them back after the call, as the call left them.
    pub(crate) fn give_back(&mut self) -> (Option<Box<dyn CardSystem>>, Option<Card>) {
        self.decoded_for = self.card.as_ref().map(|c| (c.name.clone(), c.atr.clone()));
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
            .chain(saved_libraries())
            .collect()
    }

    /// Ok when `cmd` may go: it reads, every command may (`--allow-all-commands`), or the
    /// person approves it.
    fn allowed(permit: &Permit, reading: &Reading, cmd: &Outgoing) -> Result<(), String> {
        if reading.reading(cmd.target, &cmd.apdu).is_some() {
            return Ok(());
        }
        match permit {
            Permit::All => Ok(()),
            Permit::Ask(ask) => ask(None, std::slice::from_ref(cmd)),
            Permit::Reading => Err(format!(
                "ApduStudio didn't send {}, {}: it isn't a reading command. Without \
                 ApduStudio's window, an agent sends reading commands only; in the window, the \
                 person approves the others. (apdustudio-cli mcp --allow-all-commands lets \
                 every command go.)",
                hex(&cmd.apdu),
                guard::name(cmd.target, &cmd.apdu)
            )),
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
        self.close();
        let system = self.system()?;
        let link = system
            .connect(&name, share, proto)
            .map_err(|e| format!("{name}: {}", card::error_text(e)))?;
        let status = link.status().ok();
        let atr = status.as_ref().map(|s| s.atr.clone());
        let protocol = status
            .and_then(|s| s.protocol)
            .map(|p| format!("{p:?}"))
            .unwrap_or_else(|| "undefined".into());
        self.decoding = Decoding::start(&self.base, &name, atr.as_deref());
        let mut text = format!(
            "Connected to {name} ({}, protocol {protocol}).",
            share_word(share)
        );
        if let Some(atr) = atr.as_deref().filter(|a| !a.is_empty()) {
            text.push_str(&format!(
                "\nATR {}\n{}",
                hex(atr),
                decode::to_text(&decode::atr(atr), atr).trim_end()
            ));
        }
        self.card = Some(Card {
            name,
            link,
            atr,
            share,
            proto,
            protocol,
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

    /// Records the exchanges of JSON lines (`--json`'s), numbered on from the session's.
    fn record(&mut self, lines: &str, source: &str) {
        for l in lines.lines() {
            let Ok(Value::Object(mut v)) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            if v.get("type").and_then(Value::as_str) != Some("exchange") {
                continue;
            }
            for k in ["type", "iteration", "number", "step", "expected"] {
                v.remove(k);
            }
            let mut e = Map::new();
            e.insert("number".into(), json!(self.exchanges.len() + 1));
            e.insert("source".into(), json!(source));
            e.extend(v);
            self.exchanges.push(Value::Object(e));
        }
    }

    // ------------------------------------------------------------------------ tools

    fn readers(&mut self) -> Result<Reply, String> {
        let names = self.reader_names()?;
        let states: Vec<ReaderStatus> = self.system()?.reader_states(&names).unwrap_or_default();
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
                // Windows' while a Direct connection holds the reader.
                (None, _) if st.is_some() => "state unavailable".into(),
                _ => "state unknown".into(),
            };
            let here = connected.as_deref() == Some(name.as_str());
            text.push_str(&format!(
                "{i}  {name}  ({card}){}\n",
                if here { "  <- connected" } else { "" }
            ));
            list.push(json!({ "number": i, "name": name, "card": present, "atr": atr, "connected": here }));
        }
        if names.is_empty() {
            text.push_str("No reader.\n");
        }
        let reading = Reading::load(&self.libraries());
        if !reading.declared.is_empty() {
            text.push_str(&format!(
                "\nThe libraries declare {} reading command(s):\n",
                reading.declared.len()
            ));
            for d in &reading.declared {
                text.push_str(&format!("  {}\n", d.name));
            }
        }
        for p in &reading.problems {
            text.push_str(&format!("\nA library's {}: {p}\n", guard::FILE_NAME));
        }
        Ok(Reply {
            text: text.trim_end().to_string(),
            data: Some(json!({ "readers": list })),
            error: false,
        })
    }

    fn connect(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        let share = match text(args, "share")? {
            None | Some("shared") => Share::Shared,
            Some("exclusive") => Share::Exclusive,
            Some("direct") => Share::Direct,
            Some(v) => return Err(format!("share is shared, exclusive or direct: {v}")),
        };
        let proto = match text(args, "protocol")? {
            None | Some("any") => Proto::Any,
            Some("t0") => Proto::T0,
            Some("t1") => Proto::T1,
            Some(v) => return Err(format!("protocol is any, t0 or t1: {v}")),
        };
        let wanted = text(args, "reader")?.map(str::to_string);
        let text = self.connect_to(wanted.as_deref(), share, proto)?;
        let c = self.card.as_ref().expect("connected above");
        Ok(Reply {
            text,
            data: Some(json!({ "reader": c.name, "atr": c.atr.as_deref().map(hex) })),
            error: false,
        })
    }

    fn disconnect(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        let disp = disposition(text(args, "disposition")?)?;
        let Some(c) = self.card.take() else {
            return Ok(Reply::text("The session has no connection."));
        };
        self.decoding = None;
        let name = c.name.clone();
        match c.link.disconnect(disp) {
            Ok(()) => Ok(Reply::text(readers::disconnected_text(&name, disp))),
            Err((link, e)) => {
                self.card = Some(Card { link, ..c });
                Err(format!("{name}: {}", card::error_text(e)))
            }
        }
    }

    fn send(&mut self, args: &Map<String, Value>) -> Result<Reply, String> {
        let command = text(args, "command")?.ok_or("send needs a command, in hex")?;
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
        let code = number(args, "code")?.map(|n| n as u32);
        let follow_up = flag(args, "follow_up")?.unwrap_or(true);
        let out = Outgoing {
            target,
            apdu: apdu.clone(),
            follow_up: Some(follow_up),
            code,
            ..Outgoing::default()
        };
        Self::allowed(&self.permit, &Reading::load(&self.libraries()), &out)?;
        let connected = self.ensure_card()?;
        let card = self.card.as_mut().expect("connected above");
        let (mut session, _) = Session::start("agent", 1, settings(&self.base));
        let (ex, done) = session.send(&out, Some(card.link.as_mut()), &mut |_| {});
        let number = self.exchanges.len() + 1;
        let line = exchange_json(1, &done, "", None, None);
        self.show(&line);
        self.record(&line, "send");
        let mut text = connected.unwrap_or_default();
        let mut data = json!({ "number": number, "command": hex(&apdu) });
        if let Outcome::Sent { legs, .. } = &done.outcome {
            if !legs.is_empty() {
                for l in legs {
                    text.push_str(&format!("> {}\n< {}\n", hex(&l.sent), hex(&l.reply)));
                }
                text.push_str("The whole answer:\n");
            } else {
                text.push_str(&format!("> {}\n", hex(&apdu)));
            }
        }
        match &ex.reply {
            Err(e) => {
                text.push_str(&format!("No answer: {e}"));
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
                data["ms"] = json!(ex.took.as_secs_f64() * 1000.0);
                if target == Target::Card {
                    if let Some((a, b, meaning)) = crate::iso::sw_of(r) {
                        let m = meaning.unwrap_or_else(|| "not defined by ISO/IEC 7816-4".into());
                        text.push_str(&format!("Status word {a:02X}{b:02X}: {m}\n"));
                        data["sw"] = json!(format!("{a:02X}{b:02X}"));
                        data["meaning"] = json!(m);
                        data["data"] = json!(hex(&r[..r.len() - 2]));
                    }
                    let c = decode::command(&apdu);
                    text.push_str(&format!("\nCommand:\n{}", decode::to_text(&c, &apdu)));
                    let resp = decode::response_to(Some(&apdu), r);
                    text.push_str(&format!("\nAnswer:\n{}", decode::to_text(&resp, r)));
                }
            }
        }
        if let Some(d) = self.decoding.as_mut() {
            let mut notes = Vec::new();
            let trees = d.trees(&done, None, &mut |label, t| {
                notes.push(format!("{label}: {t}"))
            });
            for t in trees {
                text.push_str(&format!(
                    "\nDecoded by {}\n",
                    tree_text(Some(&t.by), &t.source, &t.tree)
                ));
            }
            for n in notes {
                text.push_str(&format!("\n{n}"));
            }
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
        let reading = Reading::load(&self.libraries());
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
        if !path.is_file() {
            return Err(format!("can't read {}: no such file", path.display()));
        }
        let reading = Reading::load(&self.libraries());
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
                .filter(|c| !c.incomplete)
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
                    Permit::All => {}
                    Permit::Ask(ask) => ask(Some(&path), &others)
                        .map_err(|e| format!("ApduStudio didn't run {}: {e}", path.display()))?,
                    Permit::Reading => {
                        let list: Vec<String> = others
                            .iter()
                            .map(|o| format!("  {} {}", o.target.keyword(), hex(&o.apdu)))
                            .collect();
                        return Err(format!(
                            "ApduStudio didn't run {}: these commands aren't reading commands, \
                             and without ApduStudio's window an agent sends reading commands \
                             only (in the window, the person approves the others):\n{}",
                            path.display(),
                            list.join("\n")
                        ));
                    }
                }
            }
            Some(sc)
        };
        let connected = self.ensure_card()?;
        let card = self.card.take().expect("connected above");
        let system = self.system.take().expect("opened to connect");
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
        let (ran, system, link) = match &sc {
            None => {
                let check = |o: &Outgoing| Self::allowed(&permit, &reading, o);
                let lent = Lent {
                    journal: None,
                    input: None,
                    guard: Some(&check),
                    cancel: Some(cancel),
                };
                let (code, system, link) =
                    run_js_on(&a, js_options(&a), c, lent, &mut out, &mut err);
                (Ok(code), system, link)
            }
            Some(sc) => {
                let (ran, system, link) = run_apdu_on(&a, sc, c, None, &mut out, Some(cancel));
                (ran, system, Some(link))
            }
        };
        drop(watchdog);
        self.system = Some(system);
        match link {
            Some(link) => self.card = Some(Card { link, ..card }),
            None => self.decoding = None,
        }
        let code = ran?;
        let lines = String::from_utf8_lossy(&out.kept).into_owned();
        let source = format!(
            "run {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.record(&lines, &source);
        let mut text = connected.unwrap_or_default();
        text.push_str(&lines);
        let err = String::from_utf8_lossy(&err);
        if !err.trim().is_empty() {
            text.push_str(&format!("\n{}", err.trim_end()));
        }
        if cancel.timed_out() {
            text.push_str(&format!(
                "\nThe run passed its time limit ({limit} s): timeout sets another."
            ));
        }
        Ok(Reply {
            text: text.trim_end().to_string(),
            data: Some(json!({ "exit": code })),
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
            let dir = std::env::current_dir().unwrap_or_default();
            let console = engine::console(&dir, js_options(&a));
            if !console.eval(&code) {
                return Err("the console's engine can't start".into());
            }
            self.console = Some(console);
        }
        let reading = Reading::load(&self.libraries());
        let permit = self.permit.clone();
        let check = |o: &Outgoing| Self::allowed(&permit, &reading, o);
        let (link, conn, atr, protocol) = match self.card.take() {
            Some(c) => (
                Some(c.link),
                Conn {
                    name: c.name,
                    share: c.share,
                    proto: c.proto,
                },
                c.atr,
                c.protocol,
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
            ),
        };
        let system = self
            .system
            .take()
            .or_else(|| (self.open)().ok())
            .unwrap_or_else(|| Box::new(Absent));
        let (session, _) = Session::start("console", 1, settings(&a));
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
            self.card = Some(Card {
                name,
                link,
                atr,
                share: conn_share(&others),
                proto: conn_proto(&others),
                protocol,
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
        lines.push_str(&format!("{value}\n"));
        let err = String::from_utf8_lossy(&err);
        if !err.trim().is_empty() {
            lines.push_str(err.trim_end());
        }
        Ok(Reply {
            text: lines.trim_end().to_string(),
            data: Some(value),
            error,
        })
    }

    fn exchanges_from(&self, args: &Map<String, Value>) -> Result<Reply, String> {
        let from = number(args, "from")?.unwrap_or(1.0).max(1.0) as usize;
        let list: Vec<&Value> = self.exchanges.iter().skip(from - 1).collect();
        let next = self.exchanges.len() + 1;
        let text = if list.is_empty() {
            format!(
                "No exchange from number {from}: the session has {}.",
                self.exchanges.len()
            )
        } else {
            list.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(Reply {
            text: format!("{text}\n{}", protocol::next_line(next as u64)),
            data: Some(json!({ "exchanges": list, "next": next })),
            error: false,
        })
    }
}

impl Tools for Local {
    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply {
        if let Err(e) = known(name, args) {
            return Reply::error(e);
        }
        let r = match name {
            "readers" => self.readers(),
            "connect" => self.connect(args),
            "disconnect" => self.disconnect(args),
            "send" => self.send(args),
            "describe" => self.describe(args),
            "run" => self.run(args, cancel),
            "eval" => self.eval(args, cancel),
            "exchanges" => self.exchanges_from(args),
            _ => Err(format!("unknown tool: {name}")),
        };
        r.unwrap_or_else(Reply::error)
    }

    fn recover(&mut self) -> Option<String> {
        // The call may have left its connection, its decoders or its console half way.
        let name = self.card.as_ref().map(|c| c.name.clone());
        self.close();
        self.decoded_for = None;
        self.console = None;
        name.map(|n| {
            format!("Its connection to {n} was closed, to be safe: connect again to go on.")
        })
    }
}

/// The share mode and protocol the first reader was connected with.
fn conn_share(r: &Readers) -> Share {
    r.first.share
}

fn conn_proto(r: &Readers) -> Proto {
    r.first.proto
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

fn share_word(s: Share) -> &'static str {
    match s {
        Share::Shared => "shared",
        Share::Exclusive => "exclusive",
        Share::Direct => "direct",
    }
}

fn disposition(v: Option<&str>) -> Result<Disp, String> {
    Ok(match v {
        None | Some("leave") => Disp::Leave,
        Some("reset") => Disp::Reset,
        Some("unpower") => Disp::PowerDown,
        Some(v) => return Err(format!("disposition is leave, reset or unpower: {v}")),
    })
}

/// The arguments of `name` are among its schema's.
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
        Some(s) if s.is_finite() && s > 0.0 => Ok(s),
        Some(s) => Err(format!("timeout is a number of seconds above 0: {s}")),
    }
}

#[cfg(test)]
mod tests;
