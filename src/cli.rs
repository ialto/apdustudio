// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli`: runs a script without a window, for scripts, test benches and agents. It
//! prints the run's report as it goes (or JSON lines with `--json`) and ends with an exit code
//! a script can test: 0 when no command or check failed (a warning doesn't fail a run), 1 when
//! one failed, 2 when the run couldn't start, 3 when a JavaScript script stopped on an error of
//! its own, 64 for a mistake in the command line. It uses the same runner as the window, so a
//! script passes or fails in both alike.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::card;
use crate::decode;
use crate::journal::Journal;
use crate::js::decoders::{Decoders, Job, Out, Tree};
use crate::js::engine::{self, Options};
use crate::js::host::{
    self, End, Exchange, Failure, Field, Host, Kind, Meta, Note, Outgoing, ReaderInfo, Reconnect,
    Value, View,
};
use crate::js::readers::{self, Conn, Readers};
use crate::js::session::{tree_text, Session};
use crate::mcp::Cancel;
use crate::reader::{self, CardLink, CardSystem, Disp, Proto, Share, SystemOpener};
use crate::runner::{self, AtrCheck, Done, Mark, Outcome, Run, Step, Summary};
use crate::scenario::{self, Target};

/// No command or check failed; some commands may have a warning status word
/// (`runner::Mark::Warning`).
pub const PASSED: u8 = 0;
/// At least one command or check failed (an unexpected answer, an error status word with no
/// answer expected, no answer at all, a skipped command, a failed `expect`).
pub const FAILED: u8 = 1;
/// The run couldn't start: no service, no reader, no card, an unreadable file, another ATR, a
/// parameter with no value.
pub const NOT_RUN: u8 = 2;
/// The script stopped on an error of its own: an exception, a question with no answer, the
/// time limit (`--timeout`).
pub const SCRIPT_ERROR: u8 = 3;
/// The command line is wrong.
pub const USAGE_ERROR: u8 = 64;

pub const USAGE: &str = "\
Runs ApduStudio scripts (.apdu and .js files) from a terminal or another program.

Usage:
  apdustudio-cli run FILE [options]   Run a script on the card in a reader
  apdustudio-cli readers              List the readers, and the card in each
  apdustudio-cli mcp [options]        Serve an agent (Claude Code, any MCP client) on
                                      standard input and output: its tools send
                                      commands, run scripts and evaluate JavaScript
  apdustudio-cli init [DIR]           Write apdustudio.d.ts and jsconfig.json in DIR
                                      (default: here), for an editor to check .js scripts
  apdustudio-cli --help | --version

Add --demo to any command to use a simulated reader and card instead of PC/SC.

Options of run:
  --reader R           The reader: its name, part of its name, or its number in
                       the readers list (default: the first reader)
  --reader ALIAS=R     The reader of an alias of a JavaScript script's meta.readers
                       (asked when missing); its first alias is the connected card
  --iterations N       Run the script N times (default 1)
  --share MODE         shared (default) or exclusive
  --protocol P         any (default), t0 or t1
  --follow-up          Send GET RESPONSE after 61xx, and the command again with the
                       right Le after 6Cxx; the whole answer is compared
  --no-atr-check       Run even if the card's ATR isn't the script's atr: line
  --log FILE           Write the log, in the window's format, to FILE
  --disconnect D       leave (default), reset or unpower the card at the end
  --json               Write the run as JSON lines (exchanges, messages, checks,
                       files, summary) instead of the report
  --timeout SECONDS    Stop the run after that time (exit code 3)
  --decoder MODULE     A JavaScript module that decodes every exchange (a file, or a
                       path in the library folders); those set in the window follow
  --no-decoders        Not the decoders set in the window
  --lib DIR            A library folder, for imports such as \"calypso/intercode.js\";
                       those set in the window follow
  --watch              Run again each time the script, or a module it imports, is
                       saved; Ctrl+C ends (the log holds the last run)

Options of run for JavaScript scripts (.js):
  --param NAME=VALUE   A parameter's value, or a question's answer
  --out DIR            The output folder (default: out/ beside the script)
  --allow-read PATH    Let the script read PATH (a file, or a folder and its files)
  --allow-write PATH   Let the script write PATH
  --no-input           Never ask: a value that isn't given takes its default, else
                       stops the run

Options of mcp:
  --allow-all-commands Let every command go (default: only those that read: SELECT,
                       READ BINARY, READ RECORD, GET DATA, GET CHALLENGE, GET RESPONSE,
                       and those the libraries declare in apdustudio.json)
  --no-window          Serve here even when ApduStudio's window is open (--demo too)
  --lib, --decoder, --no-decoders, --allow-read, --allow-write
                       As for run
When ApduStudio's window is open, the agent works there, with its connection,
library folders and decoders: the person sees its exchanges and approves the
commands that don't only read; the options above don't apply.

With no expected answer, a command fails on an error status word (64xx to 6Fxx)
and has a warning on 62xx, 63xx or a status word outside ISO/IEC 7816-4.

Exit codes: 0 no command or check failed (warnings don't fail a run), 1 a command
or a check failed, 2 the run couldn't start, 3 the script stopped on an error of
its own, 64 the command line is wrong.
";

#[derive(Clone, Debug, PartialEq)]
struct RunArgs {
    file: PathBuf,
    reader: Option<String>,
    /// `--reader ALIAS=R`: the readers of a script's aliases (`meta.readers`).
    aliased: Vec<(String, String)>,
    iterations: u32,
    share: Share,
    proto: Proto,
    follow_up: bool,
    check_atr: bool,
    log: Option<PathBuf>,
    disconnect: Disp,
    json: bool,
    timeout: Option<Duration>,
    params: Vec<(String, String)>,
    libs: Vec<PathBuf>,
    out: Option<PathBuf>,
    allow_read: Vec<PathBuf>,
    allow_write: Vec<PathBuf>,
    no_input: bool,
    /// `--decoder`: registered decoders, before those of the settings.
    decoders: Vec<String>,
    /// `--no-decoders`: not those of the settings.
    no_decoders: bool,
    /// `--watch`: runs again each time the script or a module it imports changes.
    watch: bool,
}

impl RunArgs {
    /// A run of `file` with the defaults.
    fn new(file: PathBuf) -> RunArgs {
        RunArgs {
            file,
            reader: None,
            aliased: Vec::new(),
            iterations: 1,
            share: Share::Shared,
            proto: Proto::Any,
            follow_up: false,
            check_atr: true,
            log: None,
            disconnect: Disp::Leave,
            json: false,
            timeout: None,
            params: Vec::new(),
            libs: Vec::new(),
            out: None,
            allow_read: Vec::new(),
            allow_write: Vec::new(),
            no_input: false,
            decoders: Vec::new(),
            no_decoders: false,
            watch: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Run(Box<RunArgs>),
    /// `mcp`: the MCP server, its options as a run's (libraries, decoders, permissions).
    Mcp(Box<RunArgs>, Serving),
    Readers,
    Init(PathBuf),
    Help,
    Version,
}

/// How `mcp` serves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Serving {
    /// Every command goes without the window (`--allow-all-commands`).
    all: bool,
    /// Never through the window (`--no-window`, and `--demo`).
    no_window: bool,
}

/// Whether `p` is a JavaScript script.
fn is_js(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("js") || e.eq_ignore_ascii_case("mjs"))
}

fn parse(args: &[String]) -> Result<Command, String> {
    let mut it = args.iter();
    let first = it.next().map(String::as_str);
    match first {
        None | Some("--help" | "-h" | "help") => return Ok(Command::Help),
        Some("--version" | "-V") => return Ok(Command::Version),
        Some("readers") => {
            return match it.next() {
                None => Ok(Command::Readers),
                Some(a) => Err(format!("readers takes no argument: {a}")),
            }
        }
        Some("init") => {
            let dir = it
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            return match it.next() {
                None => Ok(Command::Init(dir)),
                Some(a) => Err(format!("init takes one folder: {a}")),
            };
        }
        Some("run") => {}
        Some("mcp") => return parse_mcp(it),
        Some(other) => return Err(format!("unknown command: {other}")),
    }
    let mut file = None;
    let mut a = RunArgs::new(PathBuf::new());
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--reader" => {
                let v = value("--reader")?;
                match v
                    .split_once('=')
                    .filter(|(alias, _)| engine::is_alias(alias))
                {
                    Some((alias, _)) if a.aliased.iter().any(|(x, _)| x == alias) => {
                        return Err(format!("--reader {alias}=... is given twice"));
                    }
                    Some((alias, r)) => a.aliased.push((alias.to_string(), r.to_string())),
                    None => a.reader = Some(v),
                }
            }
            "--iterations" => {
                let v = value("--iterations")?;
                a.iterations = v
                    .parse()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| format!("--iterations takes a number from 1: {v}"))?;
            }
            "--share" => {
                a.share = match value("--share")?.to_ascii_lowercase().as_str() {
                    "shared" => Share::Shared,
                    "exclusive" => Share::Exclusive,
                    v => return Err(format!("--share is shared or exclusive: {v}")),
                }
            }
            "--protocol" => {
                a.proto = match value("--protocol")?.to_ascii_lowercase().as_str() {
                    "any" => Proto::Any,
                    "t0" | "t=0" => Proto::T0,
                    "t1" | "t=1" => Proto::T1,
                    v => return Err(format!("--protocol is any, t0 or t1: {v}")),
                }
            }
            "--disconnect" => {
                a.disconnect = match value("--disconnect")?.to_ascii_lowercase().as_str() {
                    "leave" => Disp::Leave,
                    "reset" => Disp::Reset,
                    "unpower" => Disp::PowerDown,
                    v => return Err(format!("--disconnect is leave, reset or unpower: {v}")),
                }
            }
            "--follow-up" => a.follow_up = true,
            "--no-atr-check" => a.check_atr = false,
            "--log" => a.log = Some(PathBuf::from(value("--log")?)),
            "--json" => a.json = true,
            "--no-input" => a.no_input = true,
            "--timeout" => {
                let v = value("--timeout")?;
                let secs: f64 = v
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| format!("--timeout takes a number of seconds above 0: {v}"))?;
                a.timeout = Some(Duration::from_secs_f64(secs));
            }
            "--param" => {
                let v = value("--param")?;
                let (name, val) = v
                    .split_once('=')
                    .ok_or_else(|| format!("--param takes NAME=VALUE: {v}"))?;
                a.params.push((name.trim().to_string(), val.to_string()));
            }
            "--lib" => a.libs.push(PathBuf::from(value("--lib")?)),
            "--decoder" => a.decoders.push(value("--decoder")?.to_string()),
            "--no-decoders" => a.no_decoders = true,
            "--watch" => a.watch = true,
            "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "--allow-read" => a.allow_read.push(PathBuf::from(value("--allow-read")?)),
            "--allow-write" => a.allow_write.push(PathBuf::from(value("--allow-write")?)),
            s if s.starts_with('-') => return Err(format!("unknown option: {s}")),
            s if file.is_none() => file = Some(PathBuf::from(s)),
            s => return Err(format!("one script at a time: {s}")),
        }
    }
    a.file = file.ok_or("run needs a script (.apdu or .js file)")?;
    let js_only = !a.params.is_empty()
        || a.out.is_some()
        || !a.allow_read.is_empty()
        || !a.allow_write.is_empty()
        || a.no_input;
    if js_only && !is_js(&a.file) {
        return Err(
            "--param, --out, --allow-read, --allow-write and --no-input are for JavaScript scripts (.js)"
                .into(),
        );
    }
    Ok(Command::Run(Box::new(a)))
}

/// `mcp`'s options.
fn parse_mcp(mut it: std::slice::Iter<String>) -> Result<Command, String> {
    let mut a = RunArgs::new(PathBuf::new());
    let mut s = Serving::default();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--lib" => a.libs.push(PathBuf::from(value("--lib")?)),
            "--decoder" => a.decoders.push(value("--decoder")?.to_string()),
            "--no-decoders" => a.no_decoders = true,
            "--allow-read" => a.allow_read.push(PathBuf::from(value("--allow-read")?)),
            "--allow-write" => a.allow_write.push(PathBuf::from(value("--allow-write")?)),
            "--allow-all-commands" => s.all = true,
            "--no-window" => s.no_window = true,
            o if o.starts_with('-') => return Err(format!("unknown option of mcp: {o}")),
            o => return Err(format!("mcp takes options only: {o}")),
        }
    }
    Ok(Command::Mcp(Box::new(a), s))
}

/// The reader `wanted` names among `readers`: its exact name, its number, or the only one
/// whose name holds it (case ignored).
fn pick_reader(readers: &[String], wanted: Option<&str>) -> Result<String, String> {
    let Some(w) = wanted else {
        return readers
            .first()
            .cloned()
            .ok_or_else(|| "Cannot find a smart card reader.".to_string());
    };
    if let Some(r) = readers.iter().find(|r| *r == w) {
        return Ok(r.clone());
    }
    if let Some(r) = w.parse::<usize>().ok().and_then(|i| readers.get(i)) {
        return Ok(r.clone());
    }
    let low = w.to_lowercase();
    let found: Vec<&String> = readers
        .iter()
        .filter(|r| r.to_lowercase().contains(&low))
        .collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("No reader matches \"{w}\".")),
        _ => Err(format!(
            "More than one reader matches \"{w}\": name it in full."
        )),
    }
}

/// Runs the command line `args` (without the program's name) on the smart card service that
/// `open` gives. Questions are read from `input` (None: no terminal to ask); the report goes
/// to `out`, questions, progress and errors to `err`. Returns the exit code.
pub fn main(
    args: &[String],
    open: SystemOpener,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let cmd = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "apdustudio-cli: {e}\nSee apdustudio-cli --help.");
            return USAGE_ERROR;
        }
    };
    match cmd {
        Command::Help => {
            let _ = write!(out, "{USAGE}");
            PASSED
        }
        Command::Version => {
            let _ = writeln!(
                out,
                "apdustudio-cli {} ({})",
                crate::app::APP_VERSION,
                crate::app::build_label()
            );
            PASSED
        }
        Command::Readers => list_readers(&open, out, err),
        Command::Init(dir) => match init(&dir) {
            Ok(written) => {
                for f in written {
                    let _ = writeln!(out, "wrote {}", f.display());
                }
                PASSED
            }
            Err(e) => {
                let _ = writeln!(err, "apdustudio-cli: {e}");
                NOT_RUN
            }
        },
        Command::Mcp(a, s) => mcp::serve_stdio(*a, s, open, err),
        Command::Run(a) if a.watch => watch(&a, &open, input, out, err, &mut wait_for_change),
        Command::Run(a) => run_once(&a, &open, input, out, err, &mut Vec::new()),
    }
}

/// Runs the script once and returns its exit code; `files` gets the files of the modules it
/// imports.
fn run_once(
    a: &RunArgs,
    open: &SystemOpener,
    input: Option<&mut (dyn BufRead + '_)>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    files: &mut Vec<PathBuf>,
) -> u8 {
    let ran = if is_js(&a.file) {
        run_js(a, open, input, out, err, files)
    } else {
        run(a, open, out)
    };
    match ran {
        Ok(code) => code,
        Err(e) => {
            if a.json {
                let line = json(&[
                    ("type", J::s("error")),
                    ("message", J::s(&e)),
                    ("exit", J::I(NOT_RUN as i64)),
                ]);
                let _ = writeln!(out, "{line}");
            }
            let _ = writeln!(err, "apdustudio-cli: {e}");
            NOT_RUN
        }
    }
}

/// `--watch`: runs the script, then again each time `wait` gives a file of it that changed,
/// until it gives none (in a terminal, never: Ctrl+C ends). Returns the last run's exit code.
fn watch(
    a: &RunArgs,
    open: &SystemOpener,
    mut input: Option<&mut (dyn BufRead + '_)>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    wait: &mut dyn FnMut(&[PathBuf]) -> Option<PathBuf>,
) -> u8 {
    loop {
        let mut files = vec![a.file.clone()];
        let code = run_once(a, open, input.as_deref_mut(), out, err, &mut files);
        files[1..].sort();
        files.dedup();
        let modules = match files.len() - 1 {
            0 => String::new(),
            1 => " or the module it imports".to_string(),
            n => format!(" or the {n} modules it imports"),
        };
        let name = a.file.file_name().unwrap_or_default().to_string_lossy();
        let _ = out.flush();
        let _ = writeln!(
            err,
            "apdustudio-cli: exit code {code}; waiting for a change to {name}{modules} (Ctrl+C ends)"
        );
        let Some(changed) = wait(&files) else {
            return code;
        };
        let shown = changed.display().to_string();
        if a.json {
            let line = json(&[("type", J::s("watch")), ("changed", J::s(&shown))]);
            let _ = writeln!(out, "{line}");
        } else {
            let _ = writeln!(out, "=== {shown} changed: the run starts again\n");
        }
    }
}

/// How often `--watch` looks at the files, and how long a change must last.
const POLL: Duration = Duration::from_millis(250);
const SETTLE: Duration = Duration::from_millis(150);

/// Each file's time and size; None when it is missing.
fn stamps(files: &[PathBuf]) -> Vec<Option<(SystemTime, u64)>> {
    files
        .iter()
        .map(|f| {
            let m = std::fs::metadata(f).ok()?;
            Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
        })
        .collect()
}

/// Waits for one of `files` to change, and to stay so for a moment with the script there (an
/// editor may write in several steps, or replace the file); returns it.
fn wait_for_change(files: &[PathBuf]) -> Option<PathBuf> {
    let before = stamps(files);
    loop {
        std::thread::sleep(POLL);
        let mut now = stamps(files);
        if now == before {
            continue;
        }
        loop {
            std::thread::sleep(SETTLE);
            let again = stamps(files);
            if again == now && again.first().is_some_and(Option::is_some) {
                break;
            }
            now = again;
        }
        let i = before.iter().zip(&now).position(|(b, n)| b != n);
        return Some(files[i.unwrap_or(0)].clone());
    }
}

/// The declarations of the API (`apdustudio.d.ts`), for editors and agents.
pub const DTS: &str = include_str!("js/apdustudio.d.ts");

const JSCONFIG: &str = r#"{
  "compilerOptions": {
    "checkJs": true,
    "module": "es2022",
    "target": "es2022",
    "moduleResolution": "bundler",
    "lib": ["es2022"],
    "types": []
  },
  "include": ["**/*.js", "apdustudio.d.ts"]
}
"#;

/// Writes `apdustudio.d.ts`, and `jsconfig.json` if there is none, in `dir`.
fn init(dir: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    let mut written = Vec::new();
    let dts = dir.join("apdustudio.d.ts");
    std::fs::write(&dts, DTS).map_err(|e| format!("can't write {}: {e}", dts.display()))?;
    written.push(dts);
    let cfg = dir.join("jsconfig.json");
    if !cfg.exists() {
        std::fs::write(&cfg, JSCONFIG)
            .map_err(|e| format!("can't write {}: {e}", cfg.display()))?;
        written.push(cfg);
    }
    Ok(written)
}

fn list_readers(open: &SystemOpener, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut system = match open() {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(err, "apdustudio-cli: {}", card::error_text(e));
            return NOT_RUN;
        }
    };
    let names = match system.readers() {
        Ok(n) => n,
        Err(e) => {
            let _ = writeln!(err, "apdustudio-cli: {}", card::error_text(e));
            return NOT_RUN;
        }
    };
    let states = system.reader_states(&names).unwrap_or_default();
    for (i, name) in names.iter().enumerate() {
        let st = states.iter().find(|s| &s.name == name);
        let card = match st.map(|s| (reader::card_present(s.state), s)) {
            Some((Some(true), s)) if !s.atr.is_empty() => format!("card, ATR {}", hex(&s.atr)),
            Some((Some(true), _)) => "card".to_string(),
            Some((Some(false), _)) => "no card".to_string(),
            // Windows' while a Direct connection holds the reader.
            Some((None, _)) => "state unavailable".to_string(),
            None => "state unknown".to_string(),
        };
        let _ = writeln!(out, "{i}  {name}  ({card})");
    }
    PASSED
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------- JSON lines

/// A value of `--json`'s lines.
enum J {
    S(String),
    I(i64),
    F(f64),
    B(bool),
    Null,
    /// JSON already written: an object or an array.
    Raw(String),
}

impl J {
    fn s(t: &str) -> J {
        J::S(t.to_string())
    }

    fn opt(t: Option<&str>) -> J {
        t.map(J::s).unwrap_or(J::Null)
    }
}

fn json_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// One JSON object, on one line.
fn json(fields: &[(&str, J)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(k, v)| {
            let v = match v {
                J::S(t) => json_text(t),
                J::I(n) => n.to_string(),
                J::F(x) if x.is_finite() => format!("{}", (x * 1000.0).round() / 1000.0),
                J::F(_) | J::Null => "null".into(),
                J::B(b) => b.to_string(),
                J::Raw(r) => r.clone(),
            };
            format!("{}:{v}", json_text(k))
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// A decoded tree as JSON, in the form scripts see it (`Field` in `apdustudio.d.ts`): name,
/// value, meaning, bytes or bits (`[first, length]`), reference, problem, children.
fn tree_json(f: &decode::Field) -> String {
    let mut o: Vec<(&str, J)> = vec![("name", J::s(&f.name))];
    match &f.value {
        None => {}
        Some(decode::Value::Number(n)) => o.push(("value", J::F(*n))),
        // A BigInt, whole: JSON numbers lose digits past 2^53.
        Some(decode::Value::Integer(i)) => o.push(("value", J::s(i))),
        Some(decode::Value::Text(t)) => o.push(("value", J::s(t))),
        Some(decode::Value::Bool(b)) => o.push(("value", J::B(*b))),
        Some(decode::Value::Bytes(b)) => o.push(("value", J::S(hex(b)))),
    }
    if !f.meaning.is_empty() {
        o.push(("meaning", J::s(&f.meaning)));
    }
    match f.at {
        decode::Span::None => {}
        decode::Span::Bytes { first, len } => o.push(("bytes", J::Raw(format!("[{first},{len}]")))),
        decode::Span::Bits { first, len } => o.push(("bits", J::Raw(format!("[{first},{len}]")))),
    }
    if !f.reference.is_empty() {
        o.push(("reference", J::s(&f.reference)));
    }
    if let Some(p) = &f.problem {
        o.push(("problem", J::s(p)));
    }
    if !f.children.is_empty() {
        let kids: Vec<String> = f.children.iter().map(tree_json).collect();
        o.push(("children", J::Raw(format!("[{}]", kids.join(",")))));
    }
    json(&o)
}

fn verdict(m: Mark) -> &'static str {
    match m {
        Mark::Passed => "passed",
        Mark::Warning => "warning",
        Mark::Failed => "failed",
    }
}

/// An exchange's JSON line; `plain` is the clear command it wraps, if a script gave it.
fn exchange_json(
    iteration: u32,
    done: &Done,
    step: &str,
    expected: Option<&str>,
    plain: Option<&[u8]>,
) -> String {
    let mut f = vec![
        ("type", J::s("exchange")),
        ("iteration", J::I(iteration as i64)),
        ("number", J::I(done.index as i64 + 1)),
        ("step", if step.is_empty() { J::Null } else { J::s(step) }),
    ];
    match &done.outcome {
        Outcome::Skipped(why) => {
            f.push(("verdict", J::s("failed")));
            f.push(("problem", J::s(why)));
        }
        Outcome::Sent {
            target,
            reader,
            apdu,
            reply,
            mismatch,
            ..
        } => {
            f.push(("target", J::s(target.keyword())));
            // The alias of its reader, in a script with several (meta.readers).
            if let Some(alias) = reader {
                f.push(("reader", J::s(alias)));
            }
            f.push(("command", J::S(hex(apdu))));
            if let Some(p) = plain {
                f.push(("plain", J::S(hex(p))));
            }
            match reply {
                Ok((r, took)) => {
                    f.push(("response", J::S(hex(r))));
                    let sw = (*target == Target::Card && r.len() >= 2)
                        .then(|| format!("{:02X}{:02X}", r[r.len() - 2], r[r.len() - 1]));
                    f.push(("sw", J::opt(sw.as_deref())));
                    f.push(("ms", J::F(took.as_secs_f64() * 1000.0)));
                }
                Err(e) => f.push(("error", J::s(e))),
            }
            f.push(("expected", J::opt(expected)));
            f.push(("verdict", J::s(verdict(done.mark))));
            f.push(("problem", J::opt(mismatch.as_deref())));
        }
    }
    json(&f)
}

fn summary_json(s: &Summary, stopped: Option<&str>, exit: u8) -> String {
    json(&[
        ("type", J::s("summary")),
        ("commands", J::I((s.passed + s.warnings + s.failed) as i64)),
        ("passed", J::I(s.passed as i64)),
        ("warnings", J::I(s.warnings as i64)),
        ("failed", J::I(s.failed as i64)),
        ("checks_failed", J::I(s.checks_failed as i64)),
        ("stopped", J::opt(stopped)),
        ("exit", J::I(exit as i64)),
    ])
}

// ---------------------------------------------------------------- runs

/// The connected card: the reader's name, the link and the ATR (None if unreadable), and the
/// service, for a script's other readers.
struct Connected {
    name: String,
    link: Box<dyn CardLink>,
    atr: Option<Vec<u8>>,
    system: Box<dyn CardSystem>,
}

/// Connects to the card in the reader `wanted` names (None: the first reader).
fn connect(a: &RunArgs, wanted: Option<&str>, open: &SystemOpener) -> Result<Connected, String> {
    let mut system = open().map_err(card::error_text)?;
    let readers = system.readers().map_err(card::error_text)?;
    let name = pick_reader(&readers, wanted)?;
    let link = system
        .connect(&name, a.share, a.proto)
        .map_err(|e| format!("{name}: {}", card::error_text(e)))?;
    let atr = link.status().ok().map(|s| s.atr);
    Ok(Connected {
        name,
        link,
        atr,
        system,
    })
}

/// The connected card's reader for a JavaScript script: `--reader R`, or the reader that
/// `--reader ALIAS=R` gives its first alias. Each `--reader ALIAS=R` must name one of the
/// script's aliases (read from it first).
fn first_reader(a: &RunArgs, opts: &Options) -> Result<Option<String>, String> {
    if a.aliased.is_empty() {
        return Ok(a.reader.clone());
    }
    // A script that can't load says why when it runs.
    let Ok((meta, _)) = engine::describe(&a.file, opts.clone()) else {
        return Ok(a.reader.clone());
    };
    for (alias, _) in &a.aliased {
        if !meta.readers.contains(alias) {
            return Err(if meta.readers.is_empty() {
                format!("--reader {alias}=...: the script names no readers (meta.readers)")
            } else {
                format!(
                    "--reader {alias}=...: the script's readers are {}",
                    meta.readers.join(", ")
                )
            });
        }
    }
    match a
        .aliased
        .iter()
        .find(|(x, _)| meta.readers.first() == Some(x))
    {
        Some((alias, r)) => match &a.reader {
            Some(other) => Err(format!(
                "--reader {other} and --reader {alias}={r} both name the connected card's reader: \
                 give one"
            )),
            None => Ok(Some(r.clone())),
        },
        None => Ok(a.reader.clone()),
    }
}

/// The library folders set in the window, after those of --lib. The tests don't read the
/// settings of the machine they run on.
fn saved_libraries() -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    crate::settings::default_path()
        .map(|p| crate::settings::load(&p).0.libraries)
        .unwrap_or_default()
}

/// The decoders set in the window.
fn saved_decoders() -> Vec<String> {
    if cfg!(test) {
        return Vec::new();
    }
    crate::settings::default_path()
        .map(|p| crate::settings::load(&p).0.decoders)
        .unwrap_or_default()
}

/// Who decoded a tree that `send`'s `decode` gave.
const SCRIPT: &str = "the script";

/// The registered decoders of a run: `--decoder`, then those of the settings.
struct Decoding {
    decoders: Decoders,
    reader: String,
    /// Exchanges sent to them.
    count: u64,
}

impl Decoding {
    fn start(a: &RunArgs, reader: &str, atr: Option<&[u8]>) -> Option<Decoding> {
        let mut modules = a.decoders.clone();
        if !a.no_decoders {
            modules.extend(saved_decoders());
        }
        if modules.is_empty() {
            return None;
        }
        let libs = a.libs.iter().cloned().chain(saved_libraries()).collect();
        let decoders = Decoders::start(modules, libs);
        decoders.send(Job::Connected {
            reader: reader.to_string(),
            atr: atr.unwrap_or_default().to_vec(),
        });
        Some(Decoding {
            decoders,
            reader: reader.to_string(),
            count: 0,
        })
    }

    /// A card connected in `reader`, or reset: the decoders start again for it.
    fn connected(&self, reader: &str, atr: &[u8]) {
        self.decoders.send(Job::Connected {
            reader: reader.to_string(),
            atr: atr.to_vec(),
        });
    }

    /// Exchange `done`'s trees (`reader` the name of the reader it went to, None: the
    /// connected card's); the decoders' console lines and why one can't decode go to
    /// `note(label, text)`.
    fn trees(
        &mut self,
        done: &Done,
        reader: Option<&str>,
        note: &mut dyn FnMut(&str, &str),
    ) -> Vec<Tree> {
        let Outcome::Sent {
            target,
            apdu,
            reply: Ok((r, _)),
            ..
        } = &done.outcome
        else {
            return Vec::new();
        };
        self.count += 1;
        let job = Job::Exchange {
            id: self.count,
            reader: reader.unwrap_or(&self.reader).to_string(),
            target: *target,
            command: apdu.clone(),
            reply: r.clone(),
        };
        let mut others = Vec::new();
        let trees = self.decoders.decode_now(job, &mut others);
        for o in others {
            match o {
                Out::Loaded(status) => {
                    for s in status {
                        if let Some(e) = s.error {
                            note("warn", &format!("the decoder {} can't decode: {e}", s.name));
                        }
                    }
                }
                Out::Message { by, note: n, text } => note(n.label(), &format!("{by}: {text}")),
                Out::Decoded { .. } => {}
            }
        }
        trees
    }
}

/// A registered decoder's tree as a JSON line.
fn decoded_json(iteration: u32, number: u32, by: &str, of: &str, tree: &decode::Field) -> String {
    json(&[
        ("type", J::s("decoded")),
        ("iteration", J::I(iteration as i64)),
        ("number", J::I(number as i64)),
        ("by", J::s(by)),
        ("of", J::s(of)),
        ("tree", J::Raw(tree_json(tree))),
    ])
}

/// What a tree's positions count in: the command, or the answer's data.
fn of_what(t: &Tree, done: &Done) -> &'static str {
    match &done.outcome {
        Outcome::Sent { apdu, .. } if *apdu == t.source => "command",
        _ => "answer",
    }
}

/// Says which card the run uses: the report's first lines, or a JSON line.
fn announce(a: &RunArgs, c: &Connected, out: &mut dyn Write) {
    let atr = c.atr.as_deref().map(hex);
    if a.json {
        let line = json(&[
            ("type", J::s("start")),
            ("script", J::S(a.file.display().to_string())),
            ("reader", J::s(&c.name)),
            ("atr", J::opt(atr.as_deref())),
        ]);
        let _ = writeln!(out, "{line}");
    } else {
        let _ = writeln!(
            out,
            "Reader: {}\nATR: {}\n",
            c.name,
            atr.as_deref().unwrap_or("(unreadable)")
        );
    }
}

fn settings(a: &RunArgs) -> runner::Settings {
    runner::Settings {
        response_buffer: 65536,
        no_time: false,
        follow_up: a.follow_up,
    }
}

/// The log's first lines.
fn log_head(name: &str) -> String {
    format!(
        "{} {} log\nReader: {name}\n\n",
        crate::app::APP_NAME,
        crate::app::APP_VERSION
    )
}

/// Why a run passed its time limit.
const TIMED_OUT: &str = "Stopped: the run passed its time limit (--timeout).";

/// Runs a `.apdu` script; Err when it couldn't start.
fn run(a: &RunArgs, open: &SystemOpener, out: &mut dyn Write) -> Result<u8, String> {
    let sc =
        scenario::load(&a.file).map_err(|e| format!("can't read {}: {e}", a.file.display()))?;
    if sc.commands.is_empty() {
        return Err(format!("{} has no command.", a.file.display()));
    }
    if let Some((alias, _)) = a.aliased.first() {
        return Err(format!(
            "--reader {alias}=...: aliases are for JavaScript scripts (meta.readers)"
        ));
    }
    let journal = match &a.log {
        Some(p) => Some(open_log(p)?),
        None => None,
    };
    let c = connect(a, a.reader.as_deref(), open)?;
    let (ran, _, link) = run_apdu_on(a, &sc, c, journal, out, None);
    finish(link, a.disconnect, out);
    ran
}

/// Why an agent's run stopped early (`mcp`).
const CANCELLED: &str = "Stopped: the agent's call was cancelled, or passed its time limit.";

/// Runs the `.apdu` script `sc` on the card `c`; gives back the exit code (Err: it couldn't
/// start), the service and the link. `cancel` stops it between two commands.
fn run_apdu_on(
    a: &RunArgs,
    sc: &scenario::Scenario,
    c: Connected,
    mut journal: Option<Journal>,
    out: &mut dyn Write,
    cancel: Option<&Cancel>,
) -> (Result<u8, String>, Box<dyn CardSystem>, Box<dyn CardLink>) {
    announce(a, &c, out);
    let Connected {
        name,
        mut link,
        atr,
        system,
    } = c;
    if a.check_atr {
        if let Some(exp) = &sc.atr_expected {
            match runner::check_atr(exp, atr.clone()) {
                AtrCheck::Matches => {}
                AtrCheck::Unreadable => {
                    return (Err("the card's ATR can't be read".into()), system, link);
                }
                AtrCheck::Differs => {
                    let why = format!(
                        "the card's ATR isn't the script's ({exp}); --no-atr-check runs anyway"
                    );
                    return (Err(why), system, link);
                }
            }
        }
    }
    let settings = settings(a);
    let mut decoding = Decoding::start(a, &name, atr.as_deref());
    let file = a.file.display().to_string();
    let (mut run, first) = Run::start(&file, a.iterations);
    let mut log = |text: &str| {
        if let Some(j) = journal.as_mut() {
            let _ = j.write(text);
        }
    };
    log(&log_head(&name));
    log(&first);
    let started = Instant::now();
    let mut printed = 0usize;
    let mut iteration = 1u32;
    let mut timed_out = None;
    let exchange = |iteration: u32, done: &Done| {
        let cmd = sc.commands.get(done.index);
        exchange_json(
            iteration,
            done,
            cmd.map(|c| c.description.trim()).unwrap_or_default(),
            cmd.and_then(|c| c.expected.as_deref()),
            None,
        )
    };
    let summary = loop {
        if a.timeout.is_some_and(|t| started.elapsed() >= t) {
            timed_out = Some(TIMED_OUT);
            break run.stop(TIMED_OUT, settings, &mut log);
        }
        if cancel.is_some_and(|c| c.cancelled()) {
            timed_out = Some(CANCELLED);
            break run.stop(CANCELLED, settings, &mut log);
        }
        let step = run.step(&sc.commands, Some(link.as_mut()), settings, &mut log);
        // The registered decoders' trees: in the report under the exchange (the run's last
        // command, after a failed VERIFY, has its summary already: JSON only).
        let decoded = match (&step, decoding.as_mut()) {
            (
                Step::Command { done, .. }
                | Step::Finished {
                    last: Some(done), ..
                },
                Some(d),
            ) => {
                let in_report = matches!(step, Step::Command { .. });
                let trees = d.trees(done, None, &mut |label, text| {
                    if in_report {
                        run.note(label, text, &mut log);
                    }
                });
                if in_report {
                    for t in &trees {
                        run.note(
                            "decoded",
                            &tree_text(Some(&t.by), &t.source, &t.tree),
                            &mut log,
                        );
                    }
                }
                trees
            }
            _ => Vec::new(),
        };
        if a.json {
            let lines = |done: &Done, iteration: u32, out: &mut dyn Write| {
                let _ = writeln!(out, "{}", exchange(iteration, done));
                for t in &decoded {
                    let number = done.index as u32 + 1;
                    let line = decoded_json(iteration, number, &t.by, of_what(t, done), &t.tree);
                    let _ = writeln!(out, "{line}");
                }
            };
            match &step {
                Step::Command { done, .. } => lines(done, iteration, out),
                Step::Iteration { .. } => iteration += 1,
                Step::Finished { last, .. } => {
                    if let Some(done) = last {
                        lines(done, iteration, out);
                    }
                }
            }
        } else {
            // The report grows by each command's lines: print what's new.
            let report = run.report();
            let _ = write!(out, "{}", report.get(printed..).unwrap_or_default());
            printed = report.len();
        }
        if let Step::Finished { summary, .. } = step {
            break summary;
        }
    };
    let code = if timed_out.is_some() {
        SCRIPT_ERROR
    } else if summary.failed == 0 {
        PASSED
    } else {
        FAILED
    };
    if a.json {
        let line = summary_json(&summary, timed_out, code);
        let _ = writeln!(out, "{line}");
    } else {
        let _ = write!(out, "{}", summary.report.get(printed..).unwrap_or_default());
        let _ = writeln!(out);
    }
    (Ok(code), system, link)
}

/// Serves a JavaScript script's requests in the terminal.
struct Terminal<'a, 'i> {
    args: &'a RunArgs,
    session: Session,
    system: Box<dyn CardSystem>,
    /// The connected card's link; None once the script disconnected it.
    link: Option<Box<dyn CardLink>>,
    readers: Readers,
    /// Which `--param`s were used.
    used: Vec<bool>,
    input: Option<&'a mut (dyn BufRead + 'i)>,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    journal: Option<Journal>,
    /// How much of the report is printed.
    printed: usize,
    iteration: u32,
    /// The current step, for the JSON lines.
    step: String,
    decoding: Option<Decoding>,
    /// Refuses the commands an agent may not send (`mcp`), saying why.
    guard: Option<&'a Guard<'a>>,
}

/// Says why a command may not go (`mcp`'s reading commands).
type Guard<'a> = dyn Fn(&Outgoing) -> Result<(), String> + 'a;

/// Writes to the log, if there is one.
fn logger(journal: &mut Option<Journal>) -> impl FnMut(&str) + '_ {
    move |t: &str| {
        if let Some(j) = journal.as_mut() {
            let _ = j.write(t);
        }
    }
}

impl Terminal<'_, '_> {
    /// Prints the report's new lines (not with `--json`).
    fn flush(&mut self) {
        if !self.args.json {
            let report = self.session.report();
            let _ = write!(
                self.out,
                "{}",
                report.get(self.printed..).unwrap_or_default()
            );
            self.printed = report.len();
        }
    }

    /// A JSON line (with `--json`).
    fn line(&mut self, fields: &[(&str, J)]) {
        if self.args.json {
            let _ = writeln!(self.out, "{}", json(fields));
        }
    }

    /// The `--param` given for `name`, if any.
    fn given(&mut self, name: &str) -> Option<String> {
        let i = self.args.params.iter().rposition(|(n, _)| n == name)?;
        self.used[i] = true;
        Some(self.args.params[i].1.clone())
    }

    /// Asks `f` in the terminal until a valid answer comes.
    fn question(&mut self, f: &Field) -> Result<Value, String> {
        let Some(input) = self.input.as_mut() else {
            return Err("no terminal to ask".into());
        };
        loop {
            let default = f
                .default
                .as_deref()
                .map(|d| format!(" [{d}]"))
                .unwrap_or_default();
            let _ = write!(self.err, "{} ({}){default}: ", f.label, f.hint());
            let _ = self.err.flush();
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => return Err(format!("no answer to \"{}\"", f.label)),
                Ok(_) => {}
            }
            let typed = line.trim_end_matches(['\r', '\n']);
            let text = match (typed.trim().is_empty(), &f.default) {
                (true, Some(d)) => d.clone(),
                (true, None) if f.kind != Kind::Text => continue,
                _ => typed.to_string(),
            };
            match f.parse(&text) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let _ = writeln!(self.err, "  {e}");
                }
            }
        }
    }

    /// The reader of `alias`, asked in the terminal among `available`; Err with no terminal.
    fn ask_reader(&mut self, alias: &str, available: &[String]) -> Result<String, String> {
        let missing = || {
            format!(
                "the script's reader \"{alias}\" isn't given: add --reader {alias}=R \
                 (apdustudio-cli readers lists them)"
            )
        };
        if self.args.no_input {
            return Err(missing());
        }
        let Some(input) = self.input.as_mut() else {
            return Err(missing());
        };
        let _ = writeln!(self.err, "Readers:");
        for (i, r) in available.iter().enumerate() {
            let _ = writeln!(self.err, "  {i}  {r}");
        }
        loop {
            let _ = write!(self.err, "Reader of {alias} (its number or name): ");
            let _ = self.err.flush();
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => return Err(missing()),
                Ok(_) => {}
            }
            let typed = line.trim();
            if typed.is_empty() {
                continue;
            }
            match pick_reader(available, Some(typed)) {
                Ok(r) => return Ok(r),
                Err(e) => {
                    let _ = writeln!(self.err, "  {e}");
                }
            }
        }
    }

    /// `f`'s value: `--param`, else a question in a terminal, else its default.
    fn value(&mut self, f: &Field, what: &str) -> Result<Value, String> {
        if let Some(text) = self.given(&f.name) {
            return f
                .parse(&text)
                .map_err(|e| format!("--param {}: {e}", f.name));
        }
        if self.input.is_some() && !self.args.no_input {
            return self.question(f);
        }
        match &f.default {
            Some(d) => f.parse(d),
            None => Err(format!(
                "{what} \"{}\" has no value: give it with --param {}=VALUE",
                f.label, f.name
            )),
        }
    }
}

impl Host for Terminal<'_, '_> {
    fn params(&mut self, meta: &Meta, fields: &[Field]) -> Result<Vec<Value>, String> {
        if !meta.description.is_empty() {
            self.line(&[
                ("type", J::s("script")),
                ("description", J::s(&meta.description)),
            ]);
        }
        fields
            .iter()
            .map(|f| self.value(f, "the parameter"))
            .collect()
    }

    fn readers(&mut self, aliases: &[String]) -> Result<(), String> {
        let available = self.system.readers().map_err(card::error_text)?;
        let mut names = Vec::new();
        for alias in &aliases[1..] {
            let name = match self.args.aliased.iter().find(|(a, _)| a == alias) {
                Some((_, r)) => pick_reader(&available, Some(r))
                    .map_err(|e| format!("--reader {alias}={r}: {e}"))?,
                None => self.ask_reader(alias, &available)?,
            };
            names.push(name);
        }
        self.readers
            .connect(self.system.as_mut(), aliases, &names)?;
        let text = self.readers.connected_text(&mut self.link);
        self.note(Note::Info, &text);
        if let Some(d) = &self.decoding {
            for e in &self.readers.extras {
                let atr = e.link.as_ref().and_then(|l| l.status().ok()).map(|s| s.atr);
                d.connected(&e.conn.name, &atr.unwrap_or_default());
            }
        }
        Ok(())
    }

    fn begin(&mut self, at: std::time::Instant) {
        self.session.begin(at);
    }

    fn send(&mut self, cmd: &Outgoing) -> Result<Exchange, String> {
        if let Some(g) = self.guard {
            if let Err(why) = g(cmd) {
                self.note(Note::Error, &why);
                return Err(why);
            }
        }
        let alias = cmd.reader.as_deref();
        let name = self.readers.name(alias)?;
        let link = self.readers.link(&mut self.link, alias)?;
        let (ex, done) = self.session.send(cmd, link, &mut logger(&mut self.journal));
        if self.args.json {
            let step = std::mem::take(&mut self.step);
            let line = exchange_json(
                self.iteration,
                &done,
                &step,
                cmd.expected.as_deref(),
                cmd.plain.as_deref(),
            );
            let _ = writeln!(self.out, "{line}");
        }
        if let Some(d) = self.decoding.as_mut() {
            let session = &mut self.session;
            let journal = &mut self.journal;
            let trees = d.trees(&done, Some(&name), &mut |label, text| {
                session.report_note(label, text, &mut logger(journal))
            });
            for t in trees {
                self.session.decoded(
                    Some(&t.by),
                    &t.source,
                    &t.tree,
                    &mut logger(&mut self.journal),
                );
                if self.args.json {
                    let of = of_what(&t, &done);
                    let line = decoded_json(self.iteration, ex.number, &t.by, of, &t.tree);
                    let _ = writeln!(self.out, "{line}");
                }
            }
        }
        self.flush();
        Ok(ex)
    }

    fn decoded(&mut self, number: u32, source: &[u8], tree: &decode::Field) {
        self.session
            .decoded(None, source, tree, &mut logger(&mut self.journal));
        if self.args.json {
            let line = decoded_json(self.iteration, number, SCRIPT, "answer", tree);
            let _ = writeln!(self.out, "{line}");
        }
        self.flush();
    }

    fn amend(&mut self, number: u32, expected: &str) -> Result<Option<String>, String> {
        let (why, done) = self
            .session
            .amend(number, expected, &mut logger(&mut self.journal))?;
        self.line(&[
            ("type", J::s("amend")),
            ("iteration", J::I(self.iteration as i64)),
            ("number", J::I(number as i64)),
            ("expected", J::s(expected)),
            ("verdict", J::s(verdict(done.mark))),
            ("problem", J::opt(why.as_deref())),
        ]);
        self.flush();
        Ok(why)
    }

    fn reader(&mut self, alias: Option<&str>) -> Result<ReaderInfo, String> {
        self.readers.info(&mut self.link, alias)
    }

    fn reconnect(&mut self, alias: Option<&str>, how: Reconnect) -> Result<ReaderInfo, String> {
        let info = self
            .readers
            .reconnect(self.system.as_mut(), &mut self.link, alias, how)?;
        let label = self.readers.label(alias);
        self.note(
            Note::Info,
            &readers::reconnected_text(&label, how.disposition, &info),
        );
        if how.disposition != Disp::Leave {
            if let Some(d) = &self.decoding {
                d.connected(&info.name, &info.atr);
            }
        }
        Ok(info)
    }

    fn disconnect(&mut self, alias: Option<&str>, disposition: Disp) -> Result<(), String> {
        self.readers
            .disconnect(&mut self.link, alias, disposition)?;
        let label = self.readers.label(alias);
        self.note(Note::Info, &readers::disconnected_text(&label, disposition));
        Ok(())
    }

    fn step(&mut self, text: &str) {
        self.session.step(text);
        self.step = text.trim().to_string();
    }

    fn note(&mut self, note: Note, text: &str) {
        self.session
            .note(note, text, &mut logger(&mut self.journal));
        let kind = if note == Note::File {
            "file"
        } else {
            "message"
        };
        self.line(&[
            ("type", J::s(kind)),
            ("level", J::s(note.label())),
            ("text", J::s(text)),
        ]);
        self.flush();
    }

    fn check(&mut self, passed: bool, text: &str) {
        self.session
            .check(passed, text, &mut logger(&mut self.journal));
        self.line(&[
            ("type", J::s("check")),
            ("passed", J::B(passed)),
            ("text", J::s(text)),
        ]);
        self.flush();
    }

    fn ask(&mut self, field: &Field) -> Result<Value, String> {
        self.value(field, "the question")
    }

    fn form(&mut self, title: &str, fields: &[Field]) -> Result<Vec<Value>, String> {
        if self.input.is_some() && !self.args.no_input && !title.is_empty() {
            let _ = writeln!(self.err, "{title}");
        }
        fields
            .iter()
            .map(|f| self.value(f, "the question"))
            .collect()
    }

    fn show(&mut self, title: &str, view: &View) {
        self.session
            .show(title, view, &mut logger(&mut self.journal));
        let (kind, value) = match view {
            View::Bytes(b) => ("bytes", J::S(hex(b))),
            View::Tree { source, tree } => {
                self.line(&[
                    ("type", J::s("show")),
                    ("title", J::s(title)),
                    ("kind", J::s("tree")),
                    ("bytes", J::S(hex(source))),
                    ("value", J::Raw(tree_json(tree))),
                ]);
                self.flush();
                return;
            }
            View::Table { columns, rows } => {
                let list = |cells: &[String]| {
                    let parts: Vec<String> = cells.iter().map(|c| json_text(c)).collect();
                    format!("[{}]", parts.join(","))
                };
                let rows: Vec<String> = rows.iter().map(|r| list(r)).collect();
                let v = format!(
                    "{{\"columns\":{},\"rows\":[{}]}}",
                    list(columns),
                    rows.join(",")
                );
                ("table", J::Raw(v))
            }
            View::Text(t) => ("text", J::s(t)),
        };
        self.line(&[
            ("type", J::s("show")),
            ("title", J::s(title)),
            ("kind", J::s(kind)),
            ("value", value),
        ]);
        self.flush();
    }

    fn allow(&mut self, _: bool, _: &Path) -> bool {
        // In a terminal, --allow-read and --allow-write allow; nothing is asked.
        false
    }

    fn progress(&mut self, done: f64, total: f64, text: &str) {
        if self.args.json {
            self.line(&[
                ("type", J::s("progress")),
                ("done", J::F(done)),
                ("total", J::F(total)),
                ("text", J::s(text)),
            ]);
        } else {
            let sep = if text.is_empty() { "" } else { ": " };
            let _ = writeln!(self.err, "progress {done} of {total}{sep}{text}");
        }
    }

    fn iteration_done(&mut self) -> bool {
        let (more, _) = self.session.iteration_done(&mut logger(&mut self.journal));
        if more {
            self.iteration += 1;
        }
        self.flush();
        more
    }
}

/// Runs a JavaScript script; Err when it couldn't start.
fn run_js<'a, 'i>(
    a: &'a RunArgs,
    open: &SystemOpener,
    input: Option<&'a mut (dyn BufRead + 'i)>,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    files: &mut Vec<PathBuf>,
) -> Result<u8, String> {
    if !a.file.is_file() {
        return Err(format!("can't read {}: no such file", a.file.display()));
    }
    let journal = match &a.log {
        Some(p) => Some(open_log(p)?),
        None => None,
    };
    let opts = js_options(a);
    let wanted = first_reader(a, &opts)?;
    let loaded = Arc::new(Mutex::new(Vec::new()));
    let opts = Options {
        loaded: Some(loaded.clone()),
        ..opts
    };
    let c = connect(a, wanted.as_deref(), open)?;
    let lent = Lent {
        journal,
        input,
        guard: None,
        cancel: None,
    };
    let (code, _, link) = run_js_on(a, opts, c, lent, out, err);
    if let Ok(f) = loaded.lock() {
        files.extend(f.iter().cloned());
    }
    if let Some(link) = link {
        finish(link, a.disconnect, out);
    }
    Ok(code)
}

/// The engine's options for the run `a`: its libraries (then those set in the window), its
/// output folder, permissions and time limit.
fn js_options(a: &RunArgs) -> Options {
    Options {
        libs: a.libs.iter().cloned().chain(saved_libraries()).collect(),
        out: a.out.clone(),
        allow_read: a.allow_read.clone(),
        allow_write: a.allow_write.clone(),
        timeout: a.timeout,
        ..Options::default()
    }
}

/// What a JavaScript run uses beside its arguments: the log, the terminal to ask in, and for
/// an agent's run (`mcp`) the guard on its commands and its cancel.
struct Lent<'a, 'i> {
    journal: Option<Journal>,
    input: Option<&'a mut (dyn BufRead + 'i)>,
    guard: Option<&'a Guard<'a>>,
    cancel: Option<&'a Cancel>,
}

/// Runs the JavaScript script `a.file` on the card `c`; gives back the exit code, the service
/// and the link (None once the script disconnected it). The other readers of the script are
/// disconnected.
fn run_js_on<'a, 'i>(
    a: &'a RunArgs,
    opts: Options,
    c: Connected,
    lent: Lent<'a, 'i>,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
) -> (u8, Box<dyn CardSystem>, Option<Box<dyn CardLink>>) {
    let Lent {
        mut journal,
        input,
        guard,
        cancel,
    } = lent;
    announce(a, &c, out);
    let file = a.file.display().to_string();
    let decoding = Decoding::start(a, &c.name, c.atr.as_deref());
    let (session, first) = Session::start(&file, a.iterations, settings(a));
    {
        let mut log = logger(&mut journal);
        log(&log_head(&c.name));
        log(&first);
    }
    let mut t = Terminal {
        args: a,
        session,
        system: c.system,
        link: Some(c.link),
        readers: Readers::new(Conn {
            name: c.name,
            share: a.share,
            proto: a.proto,
        }),
        used: vec![false; a.params.len()],
        input,
        out,
        err,
        journal,
        printed: 0,
        iteration: 1,
        step: String::new(),
        decoding,
        guard,
    };
    t.flush();
    let handle = engine::start(&a.file, opts);
    if let Some(c) = cancel {
        c.on_cancel(handle.stopper());
    }
    let end = host::serve(&handle.requests, &mut t);
    if let Some(c) = cancel {
        c.clear_hook();
    }
    drop(handle);
    let summary = t.session.finish(&end, &mut logger(&mut t.journal));
    let code = match &end {
        End::Done if summary.failed == 0 && summary.checks_failed == 0 => PASSED,
        End::Done => FAILED,
        End::NotStarted(_) => NOT_RUN,
        End::Stopped => SCRIPT_ERROR,
        End::Failed {
            failure: Failure::Check,
            ..
        } => FAILED,
        End::Failed { .. } => SCRIPT_ERROR,
    };
    if let End::Failed {
        failure: Failure::Script,
        message,
        stack,
        at,
    } = &end
    {
        let file = at.as_ref().map(|p| p.file.to_string_lossy().into_owned());
        t.line(&[
            ("type", J::s("error")),
            ("message", J::s(message)),
            ("stack", J::s(stack)),
            ("file", J::opt(file.as_deref())),
            ("line", at.as_ref().map_or(J::Null, |p| J::I(p.line as i64))),
            (
                "column",
                at.as_ref().map_or(J::Null, |p| J::I(p.column as i64)),
            ),
        ]);
    }
    let stopped = match &end {
        End::Done => None,
        End::NotStarted(why) => Some(why.clone()),
        End::Stopped if cancel.is_some() => Some(CANCELLED.to_string()),
        End::Stopped => Some(runner::STOPPED_BY_USER.to_string()),
        End::Failed { message, .. } => Some(message.clone()),
    };
    if a.json {
        let line = summary_json(&summary, stopped.as_deref(), code);
        let _ = writeln!(t.out, "{line}");
    } else {
        let rest = summary.report.get(t.printed..).unwrap_or_default();
        let _ = write!(t.out, "{rest}");
        let _ = writeln!(t.out);
    }
    if let End::NotStarted(why) = &end {
        let _ = writeln!(t.err, "apdustudio-cli: {why}");
    }
    for (i, (name, _)) in a.params.iter().enumerate() {
        if !t.used[i] {
            let _ = writeln!(
                t.err,
                "apdustudio-cli: --param {name} is no parameter or question of the script"
            );
        }
    }
    for e in t.readers.close(a.disconnect) {
        let _ = writeln!(t.out, "Disconnect: {e}");
    }
    (code, t.system, t.link)
}

fn open_log(p: &Path) -> Result<Journal, String> {
    Journal::create(p).map_err(|e| format!("can't write the log {}: {e}", p.display()))
}

/// Ends the connection; a failure is said, not fatal.
fn finish(link: Box<dyn CardLink>, disp: Disp, out: &mut dyn Write) {
    if let Err((_, e)) = link.disconnect(disp) {
        let _ = writeln!(out, "Disconnect: {}", card::error_text(e));
    }
}

pub(crate) mod mcp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    /// A script of its own, in the system's temporary folder: `body` after the header.
    fn scenario_file(name: &str, body: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdu-studio-cli-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.apdu");
        let text = format!("{} {}\n{body}", scenario::HEADER, scenario::VERSION);
        std::fs::write(&p, text).expect("write the script");
        p
    }

    fn cli(f: &FakeSystem, line: &[String]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main(line, f.opener(), None, &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    const READER: &str = "Test Reader 0";
    const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];

    #[test]
    fn the_command_line_is_read_or_refused() {
        assert_eq!(parse(&args("")), Ok(Command::Help));
        assert_eq!(parse(&args("--version")), Ok(Command::Version));
        assert_eq!(parse(&args("readers")), Ok(Command::Readers));
        let Ok(Command::Run(a)) = parse(&args(
            "run t.apdu --reader 1 --iterations 3 --share exclusive --protocol T1 --follow-up \
             --no-atr-check --log out.log --disconnect unpower",
        )) else {
            panic!("not read");
        };
        assert_eq!(a.file, PathBuf::from("t.apdu"));
        assert_eq!(a.reader.as_deref(), Some("1"));
        assert_eq!(
            (a.iterations, a.share, a.proto, a.disconnect),
            (3, Share::Exclusive, Proto::T1, Disp::PowerDown)
        );
        assert!(a.follow_up && !a.check_atr);
        let Ok(Command::Mcp(a, s)) = parse(&args(
            "mcp --lib libs --decoder d.js --allow-read data --allow-all-commands --no-window",
        )) else {
            panic!("mcp not read");
        };
        assert_eq!(a.libs, [PathBuf::from("libs")]);
        assert_eq!(a.decoders, ["d.js"]);
        assert_eq!(a.allow_read, [PathBuf::from("data")]);
        assert_eq!(
            s,
            Serving {
                all: true,
                no_window: true
            }
        );
        assert_eq!(
            parse(&args("mcp")),
            Ok(Command::Mcp(
                Box::new(RunArgs::new(PathBuf::new())),
                Serving::default()
            ))
        );
        for bad in [
            "run",
            "run a.apdu b.apdu",
            "run a.apdu --iterations 0",
            "run a.apdu --share direct",
            "run a.apdu --reader",
            "run a.apdu --frobnicate",
            "explode",
            "readers now",
            "mcp --frobnicate",
            "mcp now",
            "mcp --lib",
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn readers_are_picked_by_name_number_or_part_of_the_name() {
        let r: Vec<String> = ["ACME Contact 0", "ACME Contactless 0", "Other SAM 1"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick_reader(&r, None), Ok("ACME Contact 0".into()));
        assert_eq!(pick_reader(&r, Some("2")), Ok("Other SAM 1".into()));
        assert_eq!(
            pick_reader(&r, Some("contact")),
            Err("More than one reader matches \"contact\": name it in full.".into())
        );
        assert_eq!(
            pick_reader(&r, Some("ACME Contact 0")),
            Ok("ACME Contact 0".into())
        );
        assert_eq!(
            pick_reader(&r, Some("contactless")),
            Ok("ACME Contactless 0".into())
        );
        assert!(pick_reader(&r, Some("nothing")).is_err());
        assert!(pick_reader(&[], None).is_err());
    }

    #[test]
    fn a_run_that_passes_exits_0_and_one_that_fails_exits_1() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
        f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x02], &[0x6A, 0x82]);
        let good = scenario_file(
            "good",
            "atr: 3B021450\n\nstep: MF\ncard: 00A40000023F00\nexpect: 9000\n",
        );
        let (code, out, err) = cli(
            &f,
            &[
                "run".into(),
                good.display().to_string(),
                "--iterations".into(),
                "2".into(),
            ],
        );
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains(&format!("Reader: {READER}")), "{out}");
        assert!(
            out.contains("Result: 2 commands, 2 passed, 0 failed"),
            "{out}"
        );
        assert!(f.sent().contains(&Sent::Disconnect(Disp::Leave)));
        let bad = scenario_file(
            "bad",
            "card: 00A40000023F00\nexpect: 9000\ncard: 00B0000002\nexpect: 9000\n",
        );
        let (code, out, _) = cli(&f, &["run".into(), bad.display().to_string()]);
        assert_eq!(code, FAILED, "{out}");
        assert!(
            out.contains("Result: 2 commands, 1 passed, 1 failed"),
            "{out}"
        );
        // With nothing expected, an error status word fails the run; a warning doesn't.
        f.answer(&[0x00, 0xB0, 0x00, 0x01, 0x02], &[0x62, 0x82]);
        let error = scenario_file("error", "card: 00B0000002\n");
        let (code, out, _) = cli(&f, &["run".into(), error.display().to_string()]);
        assert_eq!(code, FAILED, "{out}");
        assert!(out.contains("SW 6A82, an error"), "{out}");
        let warning = scenario_file("warning", "card: 00B0000102\n");
        let (code, out, _) = cli(&f, &["run".into(), warning.display().to_string()]);
        assert_eq!(code, PASSED, "{out}");
        assert!(
            out.contains("Result: 1 command, 0 passed, 1 warning, 0 failed"),
            "{out}"
        );
        for p in [good, bad, error, warning] {
            if let Some(d) = p.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn a_run_that_cannot_start_exits_2_and_says_why() {
        let f = FakeSystem::with_card(READER, &ATR);
        let other = scenario_file("atr", "atr: 3B00\ncard: 00A40000023F00\n");
        let (code, _, err) = cli(&f, &["run".into(), other.display().to_string()]);
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("isn't the script's"), "{err}");
        assert!(
            !f.sent().iter().any(|s| matches!(s, Sent::Transmit(_))),
            "nothing was sent to the card"
        );
        // With --no-atr-check it runs.
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
        let (code, _, _) = cli(
            &f,
            &[
                "run".into(),
                other.display().to_string(),
                "--no-atr-check".into(),
            ],
        );
        assert_eq!(code, PASSED);
        let (code, _, err) = cli(&f, &args("run no-such-file.apdu"));
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("can't read no-such-file.apdu"), "{err}");
        // A mistake in the script names its line, and nothing is sent.
        let sent = f.sent().len();
        let broken = scenario_file("broken", "card: 00A4\ncrad: 00\n");
        let (code, _, err) = cli(&f, &["run".into(), broken.display().to_string()]);
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("line 3: unknown keyword"), "{err}");
        assert_eq!(f.sent().len(), sent);
        if let Some(d) = broken.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
        let (code, _, err) = cli(
            &f,
            &[
                "run".into(),
                other.display().to_string(),
                "--reader".into(),
                "nothing".into(),
            ],
        );
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("No reader matches"), "{err}");
        let (code, _, err) = cli(&f, &args("run"));
        assert_eq!(code, USAGE_ERROR);
        assert!(
            err.contains(
                "run needs a script (.apdu or .js file)
See apdustudio-cli --help."
            ),
            "{err}"
        );
        if let Some(d) = other.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// A JavaScript script of its own, in the system's temporary folder.
    fn js_file(name: &str, source: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdu-studio-cli-js-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.js");
        std::fs::write(&p, source).expect("write the script");
        p
    }

    fn run_line(f: &FakeSystem, script: &Path, rest: &str) -> (u8, String, String) {
        let mut line = vec!["run".to_string(), script.display().to_string()];
        line.extend(args(rest));
        cli(f, &line)
    }

    const CHALLENGE: &str = r#"
import { reader, apdu, expect } from "apdustudio";
export const meta = { description: "A challenge" };
export const params = { length: { type: "number", min: 1, max: 8 } };
export default function ({ length }) {
  const r = reader().send(apdu(0x00, 0x84, 0x00, 0x00, null, length), { step: "Challenge" }).expect("90 00");
  expect(r.data).toHaveLength(length);
  console.log("challenge", r.data);
}
"#;

    #[test]
    fn a_javascript_run_exits_with_its_result() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        f.answer(&[0x00, 0x84, 0x00, 0x00, 0x04], &[0x6D, 0x00]);
        let p = js_file("challenge", CHALLENGE);
        let (code, out, err) = run_line(&f, &p, "--param length=8");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains("[1] Challenge"), "{out}");
        assert!(
            out.contains("log     challenge 01 02 03 04 05 06 07 08"),
            "{out}"
        );
        assert!(out.contains("Checks: 1, 1 passed, 0 failed"), "{out}");
        // A failed expectation: 1.
        let (code, out, _) = run_line(&f, &p, "--param length=4");
        assert_eq!(code, FAILED, "{out}");
        assert!(out.contains("failed  SW 6D00, expected 9000"), "{out}");
        // A parameter with no value and nobody to ask: 2; a wrong one too.
        let (code, _, err) = run_line(&f, &p, "");
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("--param length=VALUE"), "{err}");
        let (code, _, err) = run_line(&f, &p, "--param length=9");
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("--param length: at most 8"), "{err}");
        // A --param that names nothing is said.
        let (_, _, err) = run_line(&f, &p, "--param length=8 --param lenght=8");
        assert!(err.contains("--param lenght is no parameter"), "{err}");
        // An error of the script's own: 3, with its place.
        let broken = js_file("broken", "export default function () {\n  null.x;\n}\n");
        let (code, out, _) = run_line(&f, &broken, "");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(
            out.contains("Stopped by an error of the script: TypeError"),
            "{out}"
        );
        assert!(out.contains("t.js:2:"), "{out}");
        // The time limit: 3.
        let endless = js_file("endless", "export default function () { for (;;) {} }\n");
        let (code, out, _) = run_line(&f, &endless, "--timeout 0.2");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("time limit"), "{out}");
        // A question answered with --param, or not at all.
        let ask = js_file(
            "ask",
            "import { prompt } from \"apdustudio/ui\";\nexport default function () { console.log(prompt(\"PIN\", { name: \"pin\", type: \"hex\", bytes: 2 })); }\n",
        );
        let (code, out, _) = run_line(&f, &ask, "--param pin=1234");
        assert_eq!(code, PASSED, "{out}");
        assert!(out.contains("log     12 34"), "{out}");
        let (code, out, _) = run_line(&f, &ask, "--no-input");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("the question \"PIN\" has no value"), "{out}");
        // In a terminal, the question is asked until the answer fits.
        let mut typed: &[u8] = b"12\n1234\n";
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let line = vec!["run".to_string(), ask.display().to_string()];
        let code = main(&line, f.opener(), Some(&mut typed), &mut o, &mut e);
        let (o, e) = (String::from_utf8_lossy(&o), String::from_utf8_lossy(&e));
        assert_eq!(code, PASSED, "{o}{e}");
        assert!(e.contains("PIN (2 bytes in hex): "), "{e}");
        assert!(e.contains("2 bytes are expected, not 1"), "{e}");
        for s in [p, broken, endless, ask] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn several_readers_are_given_by_alias() {
        const SAM: &str = "SAM Reader 1";
        let f = FakeSystem::with_card(READER, &ATR);
        f.add_reader(SAM, &[0x3B, 0x8F]);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        f.answer_in(
            SAM,
            &[0x80, 0x8A, 0x00, 0x00, 0x08, 1, 2, 3, 4, 5, 6, 7, 8],
            &[0xC1, 0x90, 0x00],
        );
        let p = js_file(
            "readers",
            r#"
import { reader, apdu } from "apdustudio";
export const meta = { readers: ["card", "sam"] };
export default function () {
  const challenge = reader("card").send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  reader("sam").send(apdu(0x80, 0x8A, 0x00, 0x00, challenge)).expect("90 00");
}
"#,
        );
        let (code, out, err) = run_line(&f, &p, "--reader sam=SAM");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains("card is Test Reader 0, ATR 3B 02 14 50; sam is SAM Reader 1, ATR 3B 8F"),
            "{out}"
        );
        assert!(out.contains("    sam     80 8A 00 00 08 01"), "{out}");
        assert!(f.sent_to(SAM).len() == 1);
        // The first alias names the connected card's reader.
        let (code, out, err) = run_line(&f, &p, "--reader card=0 --reader sam=1 --json");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(r#""target":"card","reader":"sam","command":"80 8A 00 00 08"#),
            "{out}"
        );
        for (line, why) in [
            (
                "--reader 0 --reader card=0 --reader sam=1",
                "both name the connected card's reader",
            ),
            (
                "--reader pin=1",
                "--reader pin=...: the script's readers are card, sam",
            ),
            ("--reader sam=0", "card and sam are both Test Reader 0"),
            (
                "--reader sam=Nothing",
                "--reader sam=Nothing: No reader matches",
            ),
            (
                "",
                "the script's reader \"sam\" isn't given: add --reader sam=R",
            ),
        ] {
            let (code, out, err) = run_line(&f, &p, line);
            assert_eq!(code, NOT_RUN, "{line}: {out}{err}");
            assert!(err.contains(why), "{line}: {err}");
        }
        // In a terminal, the reader is asked until one fits.
        let mut typed: &[u8] = b"7\nsam\n";
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let line = vec!["run".to_string(), p.display().to_string()];
        let code = main(&line, f.opener(), Some(&mut typed), &mut o, &mut e);
        let (o, e) = (String::from_utf8_lossy(&o), String::from_utf8_lossy(&e));
        assert_eq!(code, PASSED, "{o}{e}");
        assert!(e.contains("  1  SAM Reader 1\n"), "{e}");
        assert!(e.contains("Reader of sam (its number or name): "), "{e}");
        assert!(e.contains("No reader matches \"7\""), "{e}");
        // A .apdu script has no aliases.
        let apdu = scenario_file("aliases", "card: 00 84 00 00 08\n");
        let (code, _, err) = cli(&f, &args(&format!("run {} --reader sam=1", apdu.display())));
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("aliases are for JavaScript scripts"), "{err}");
        assert!(matches!(
            parse(&args("run x.js --reader sam=1 --reader sam=2")),
            Err(e) if e.contains("given twice")
        ));
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// The examples run on the demo's reader and card, as their comments say.
    #[test]
    fn the_javascript_examples_run_with_the_demo() {
        let f = crate::demo::system();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("js");
        let p = dir.join("card-and-sam.js");
        let (code, out, err) = run_line(&f, &p, "--reader sam=SAM");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains("sam is ApduStudio Demo SAM 0"), "{out}");
        assert!(
            out.contains("Result: 3 commands, 3 passed, 0 failed"),
            "{out}"
        );
    }

    #[test]
    fn json_lines_tell_the_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        let p = js_file("json", CHALLENGE);
        let (code, out, err) = run_line(&f, &p, "--param length=8 --json");
        assert_eq!(code, PASSED, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[0].starts_with(r#"{"type":"start","script":"#),
            "{out}"
        );
        assert!(
            lines[0].ends_with(r#""reader":"Test Reader 0","atr":"3B 02 14 50"}"#),
            "{out}"
        );
        assert_eq!(lines[1], r#"{"type":"script","description":"A challenge"}"#);
        assert!(
            lines[2].starts_with(
                r#"{"type":"exchange","iteration":1,"number":1,"step":"Challenge","target":"card","command":"00 84 00 00 08","response":"01 02 03 04 05 06 07 08 90 00","sw":"9000","ms":"#
            ),
            "{out}"
        );
        assert!(
            lines[2].ends_with(r#""expected":null,"verdict":"passed","problem":null}"#),
            "{out}"
        );
        assert!(
            lines[3].starts_with(
                r#"{"type":"amend","iteration":1,"number":1,"expected":"90 00","verdict":"passed""#
            ),
            "{out}"
        );
        assert!(
            lines[4].starts_with(r#"{"type":"check","passed":true,"text":"toHaveLength 8"#),
            "{out}"
        );
        assert_eq!(
            lines[5],
            r#"{"type":"message","level":"log","text":"challenge 01 02 03 04 05 06 07 08"}"#
        );
        assert_eq!(
            lines[6],
            r#"{"type":"summary","commands":1,"passed":1,"warnings":0,"failed":0,"checks_failed":0,"stopped":null,"exit":0}"#
        );
        // A .apdu script too.
        let apdu = scenario_file("json", "step: MF\ncard: 00A40000023F00\nexpect: 9000\n");
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x6A, 0x82]);
        let (code, out, _) = run_line(&f, &apdu, "--json");
        assert_eq!(code, FAILED);
        assert!(out.contains(r#""step":"MF","target":"card""#), "{out}");
        assert!(
            out.contains(
                r#""expected":"9000","verdict":"failed","problem":"byte 1 is 6A, expected 90"}"#
            ),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"summary","commands":1,"passed":0,"warnings":0,"failed":1"#),
            "{out}"
        );
        // The options of JavaScript scripts are refused for .apdu ones.
        let (code, _, err) = run_line(&f, &apdu, "--param x=1");
        assert_eq!(code, USAGE_ERROR);
        assert!(err.contains("are for JavaScript scripts"), "{err}");
        for s in [p, apdu] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn json_lines_carry_the_plain_command_and_the_decoded_tree() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xB2, 0x01, 0x3C, 0x01], &[0x2A, 0x90, 0x00]);
        let p = js_file(
            "decoded",
            r#"
import { reader, Bits } from "apdustudio";
import { show } from "apdustudio/ui";
export default function () {
  const r = reader().send("00 B2 01 3C 01", {
    plain: "00B2013C00",
    decode: (d) => ({ name: "Record", children: [new Bits(d).field("Count", 8, "forty-two")] }),
  });
  show(r.data, "Data");
  show([{ n: 1 }], "Rows");
}
"#,
        );
        let (code, out, err) = run_line(&f, &p, "--json");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(r#""command":"00 B2 01 3C 01","plain":"00 B2 01 3C 00","response""#),
            "{out}"
        );
        assert!(
            out.contains(
                r#"{"type":"decoded","iteration":1,"number":1,"by":"the script","of":"answer","tree":{"name":"Record","children":[{"name":"Count","value":42,"meaning":"forty-two","bytes":[0,1]}]}}"#
            ),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"show","title":"Data","kind":"bytes","value":"2A"}"#),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"show","title":"Rows","kind":"table","value":{"columns":["n"],"rows":[["1"]]}}"#),
            "{out}"
        );
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn registered_decoders_decode_the_exchanges_of_a_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xB2, 0x01, 0x3C, 0x01], &[0x2A, 0x90, 0x00]);
        let decoder = js_file(
            "decoder",
            r#"
export function decode(exchange, context) {
  if (exchange.command[1] !== 0xB2) return null;
  console.log("SFI", context.sfi);
  return { name: "Record", children: [{ name: "Count", value: exchange.data[0], bytes: [0, 1] }] };
}
"#,
        );
        let apdu = scenario_file("decoded", "card: 00B2013C01\n");
        let arg = format!("--decoder {}", decoder.display());
        let (code, out, err) = run_line(&f, &apdu, &arg);
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains("    log     t.js: SFI 7\n    decoded t.js\n"),
            "{out}"
        );
        assert!(out.contains("Count  42"), "{out}");
        let (code, out, err) = run_line(&f, &apdu, &format!("{arg} --json"));
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(
                r#"{"type":"decoded","iteration":1,"number":1,"by":"t.js","of":"answer","tree":{"name":"Record","children":[{"name":"Count","value":42,"bytes":[0,1]}]}}"#
            ),
            "{out}"
        );
        // A decoder that can't be found is said, and the run goes on.
        let (code, out, _) = run_line(&f, &apdu, "--decoder nowhere/decoder.js");
        assert_eq!(code, PASSED);
        assert!(
            out.contains("warn    the decoder nowhere/decoder.js can't decode: can't find"),
            "{out}"
        );
        for s in [decoder, apdu] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn watch_runs_again_when_the_script_or_a_module_changes() {
        let f = FakeSystem::with_card(READER, &ATR);
        let p = js_file(
            "watch",
            "import { word } from \"./word.js\";\nexport default function () { console.log(word); }\n",
        );
        let module = p.with_file_name("word.js");
        std::fs::write(&module, "export const word = \"first\";\n").unwrap();
        let line = vec![
            "run".to_string(),
            p.display().to_string(),
            "--watch".to_string(),
        ];
        let Ok(Command::Run(a)) = parse(&line) else {
            panic!("--watch is read");
        };
        assert!(a.watch);
        let mut seen = Vec::new();
        let mut wait = |files: &[PathBuf]| {
            seen.push(files.to_vec());
            match seen.len() {
                1 => {
                    std::fs::write(&module, "export const word = \"second\";\n").unwrap();
                    Some(module.clone())
                }
                _ => None,
            }
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = watch(&a, &f.opener(), None, &mut out, &mut err, &mut wait);
        let (out, err) = (
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        );
        assert_eq!(code, PASSED, "{out}{err}");
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].len(), 2, "{:?}", seen[0]);
        assert!(seen[0][1].ends_with("word.js"), "{:?}", seen[0]);
        let first = out.find("log     first").expect(&out);
        let again = out
            .find("word.js changed: the run starts again")
            .expect(&out);
        let second = out.find("log     second").expect(&out);
        assert!(first < again && again < second, "{out}");
        assert!(
            err.contains("waiting for a change to t.js or the module it imports (Ctrl+C ends)"),
            "{err}"
        );
    }

    #[test]
    fn a_change_is_seen_once_it_settles() {
        let dir = std::env::temp_dir().join(format!("apdu-studio-cli-poll-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("t.js");
        let module = dir.join("m.js");
        std::fs::write(&script, "a").unwrap();
        std::fs::write(&module, "b").unwrap();
        let files = vec![script.clone(), module.clone()];
        let writer = {
            let module = module.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                std::fs::write(&module, "bb").unwrap();
            })
        };
        let start = Instant::now();
        assert_eq!(wait_for_change(&files), Some(module));
        assert!(start.elapsed() >= Duration::from_millis(400));
        writer.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn init_writes_the_declarations_for_editors() {
        let dir = std::env::temp_dir().join(format!("apdu-studio-cli-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = FakeSystem::with_card(READER, &ATR);
        let (code, out, _) = cli(&f, &["init".into(), dir.display().to_string()]);
        assert_eq!(code, PASSED);
        assert!(
            out.contains("apdustudio.d.ts") && out.contains("jsconfig.json"),
            "{out}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("apdustudio.d.ts")).unwrap(),
            DTS
        );
        // jsconfig.json is kept once written.
        std::fs::write(dir.join("jsconfig.json"), "{}").unwrap();
        let (_, out, _) = cli(&f, &["init".into(), dir.display().to_string()]);
        assert!(!out.contains("jsconfig.json"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readers_are_listed_with_their_card() {
        let f = FakeSystem::with_card(READER, &ATR);
        let (code, out, _) = cli(&f, &args("readers"));
        assert_eq!(code, PASSED);
        assert_eq!(out, format!("0  {READER}  (card, ATR 3B 02 14 50)\n"));
    }
}
