// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The command line: `run`, `send`, `readers`, `init`, `mcp` and `phone`, with their options.

use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RunArgs {
    pub(super) file: PathBuf,
    pub(super) reader: Option<String>,
    /// `--reader ALIAS=R`: the readers of a script's aliases (`meta.readers`).
    pub(super) aliased: Vec<(String, String)>,
    pub(super) iterations: u32,
    pub(super) share: Share,
    pub(super) proto: Proto,
    pub(super) follow_up: bool,
    pub(super) check_atr: bool,
    pub(super) log: Option<PathBuf>,
    pub(super) disconnect: Disp,
    pub(super) json: bool,
    pub(super) timeout: Option<Duration>,
    /// An agent's time limit for its call (`mcp`): a phone's card gets no more for a command,
    /// as with `timeout` (phone link §9.3).
    pub(super) limit: Option<Duration>,
    pub(super) params: Vec<(String, String)>,
    pub(super) libs: Vec<PathBuf>,
    pub(super) out: Option<PathBuf>,
    pub(super) allow_read: Vec<PathBuf>,
    pub(super) allow_write: Vec<PathBuf>,
    pub(super) no_input: bool,
    /// `--decoder`: registered decoders, before those of the settings.
    pub(super) decoders: Vec<String>,
    /// `--no-decoders`: not those of the settings.
    pub(super) no_decoders: bool,
    /// `--watch`: runs again each time the script or a module it imports changes.
    pub(super) watch: bool,
    /// The window's settings, given by it (its agent's session): none are read from the file.
    pub(super) hosted: bool,
    /// The room for a command's answer, in bytes; the report's times left out.
    pub(super) response_buffer: usize,
    pub(super) no_time: bool,
    /// `send`'s commands, in hex: run as a script of their own, in place of `file`.
    pub(super) sent: Vec<String>,
    /// The window's settings file, whose libraries, decoders and trusted reading commands
    /// follow those of the command line; None: none (the tests, which don't read the
    /// machine's).
    pub(super) settings: Option<PathBuf>,
    /// Who sends the commands (`send`: the person; `run`: a script; an agent's session), and
    /// the numbers their exchanges take: a count from 1, or the window's for its agent.
    pub(super) origin: Origin,
    pub(super) numbers: Numbers,
}

impl RunArgs {
    /// A run of `file` with the defaults.
    pub(super) fn new(file: PathBuf) -> RunArgs {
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
            limit: None,
            params: Vec::new(),
            libs: Vec::new(),
            out: None,
            allow_read: Vec::new(),
            allow_write: Vec::new(),
            no_input: false,
            decoders: Vec::new(),
            no_decoders: false,
            watch: false,
            hosted: false,
            response_buffer: 65536,
            no_time: false,
            sent: Vec::new(),
            settings: None,
            origin: Origin::Script,
            numbers: Numbers::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
    Run(Box<RunArgs>),
    /// `mcp`: the MCP server, its options as a run's (libraries, decoders, permissions).
    Mcp(Box<RunArgs>, Serving),
    /// `readers`, as JSON lines with `--json`.
    Readers(bool),
    /// The folder, and the library folders its editor resolves imports in.
    Init(PathBuf, Vec<PathBuf>),
    /// `phone pair`, `phone list`, `phone forget`.
    Phone(PhoneCommand),
    Help,
    Version,
}

/// How `mcp` serves.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Serving {
    /// Every command goes without the window (`--dangerously-allow-all-commands`).
    pub(super) all: bool,
    /// The commands that go besides the reading ones, without the window (`--allow`).
    pub(super) allow: Vec<String>,
    /// Never through the window (`--no-window`, and `--demo`).
    pub(super) no_window: bool,
}

pub(super) fn parse(args: &[String]) -> Result<Command, String> {
    let mut it = args.iter();
    let first = it.next().map(String::as_str);
    match first {
        None | Some("--help" | "-h" | "help") => return Ok(Command::Help),
        Some("--version" | "-V") => return Ok(Command::Version),
        Some("readers") => {
            return match it.next().map(String::as_str) {
                None => Ok(Command::Readers(false)),
                Some("--help" | "-h") => Ok(Command::Help),
                Some("--json") => match it.next() {
                    None => Ok(Command::Readers(true)),
                    Some(a) => Err(format!("readers takes --json only: {a}")),
                },
                Some(a) => Err(format!("readers takes --json only: {a}")),
            }
        }
        Some("init") => {
            let (mut dir, mut libs) = (None, Vec::new());
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--help" | "-h" => return Ok(Command::Help),
                    "--lib" => match it.next() {
                        Some(l) => libs.push(PathBuf::from(l)),
                        None => return Err("--lib needs a folder".into()),
                    },
                    o if o.starts_with('-') => return Err(format!("unknown option of init: {o}")),
                    d if dir.is_none() => dir = Some(PathBuf::from(d)),
                    d => return Err(format!("init takes one folder: {d}")),
                }
            }
            return Ok(Command::Init(
                dir.unwrap_or_else(|| PathBuf::from(".")),
                libs,
            ));
        }
        Some("run" | "send") => {}
        Some("mcp") => return parse_mcp(it),
        Some("phone") => return parse_phone(it),
        Some(other) => return Err(format!("unknown command: {other}")),
    }
    let sending = first == Some("send");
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
                let v = value("--share")?;
                a.share = match v.parse() {
                    Ok(Share::Direct) | Err(_) => {
                        return Err(format!("--share is shared or exclusive: {v}"))
                    }
                    Ok(s) => s,
                }
            }
            "--protocol" => a.proto = value("--protocol")?.parse().map_err(|e| format!("--{e}"))?,
            "--disconnect" => {
                let v = value("--disconnect")?;
                a.disconnect = v
                    .parse()
                    .map_err(|_| format!("--disconnect is leave, reset or unpower: {v}"))?;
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
                    .filter(|s: &f64| *s > 0.0 && *s <= MAX_SECONDS)
                    .ok_or_else(|| {
                        format!(
                            "--timeout takes a number of seconds above 0, up to {MAX_SECONDS} \
                             (30 days): {v}"
                        )
                    })?;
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
            "--decoder" => a.decoders.push(decoder_arg(value("--decoder")?)),
            "--no-decoders" => a.no_decoders = true,
            "--watch" => a.watch = true,
            "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "--allow-read" => a.allow_read.push(PathBuf::from(value("--allow-read")?)),
            "--allow-write" => a.allow_write.push(PathBuf::from(value("--allow-write")?)),
            "--help" | "-h" => return Ok(Command::Help),
            s if s.starts_with('-') => return Err(format!("unknown option: {s}")),
            s if sending => a.sent.push(s.to_string()),
            s if file.is_none() => file = Some(PathBuf::from(s)),
            s => return Err(format!("one script at a time: {s}")),
        }
    }
    let js_only = !a.params.is_empty()
        || a.out.is_some()
        || !a.allow_read.is_empty()
        || !a.allow_write.is_empty()
        || a.no_input;
    if sending {
        return sent(a, js_only);
    }
    a.file = file.ok_or("run needs a script (.apdu or .js file)")?;
    if js_only && !is_js(&a.file) {
        return Err(
            "--param, --out, --allow-read, --allow-write and --no-input are for JavaScript scripts (.js)"
                .into(),
        );
    }
    Ok(Command::Run(Box::new(a)))
}

/// `send`'s commands checked, as a run of a script of their own.
pub(super) fn sent(mut a: RunArgs, js_only: bool) -> Result<Command, String> {
    if a.sent.is_empty() {
        return Err("send needs a command in hex: send \"00 A4 00 00 02 3F 00\"".into());
    }
    if js_only || a.watch || !a.aliased.is_empty() {
        return Err(
            "send takes the options of run, but --param, --out, --allow-read, \
                    --allow-write, --no-input, --watch and --reader ALIAS=R"
                .into(),
        );
    }
    for c in &a.sent {
        match scenario::parse_hex(c) {
            Ok(b) if b.len() >= 4 => {}
            Ok(_) => {
                return Err(format!(
                    "a command has 4 bytes at least, CLA INS P1 P2: {c} (put a command \
                     written with spaces in quotes)"
                ))
            }
            Err(_) => return Err(format!("not a command in hex: {c}")),
        }
    }
    a.file = PathBuf::from(SENT);
    a.origin = Origin::Person;
    Ok(Command::Run(Box::new(a)))
}

/// What the report calls `send`'s commands, in place of a script's file.
pub(super) const SENT: &str = "the command line";

/// `send`'s commands as a `.apdu` script.
pub(super) fn sent_script(commands: &[String]) -> String {
    let mut s = String::from("apdustudio-script 1\n");
    for c in commands {
        s.push_str(&format!("card: {c}\n"));
    }
    s
}

/// `mcp`'s options.
pub(super) fn parse_mcp(mut it: std::slice::Iter<String>) -> Result<Command, String> {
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
            "--decoder" => a.decoders.push(decoder_arg(value("--decoder")?)),
            "--no-decoders" => a.no_decoders = true,
            "--allow-read" => a.allow_read.push(PathBuf::from(value("--allow-read")?)),
            "--allow-write" => a.allow_write.push(PathBuf::from(value("--allow-write")?)),
            "--dangerously-allow-all-commands" => s.all = true,
            "--allow" => {
                let p = value("--allow")?;
                crate::mcp::guard::allowed_pattern(&p).map_err(|e| format!("--allow {e}"))?;
                s.allow.push(p);
            }
            "--no-window" => s.no_window = true,
            "--help" | "-h" => return Ok(Command::Help),
            o if o.starts_with('-') => return Err(format!("unknown option of mcp: {o}")),
            o => return Err(format!("mcp takes options only: {o}")),
        }
    }
    Ok(Command::Mcp(Box::new(a), s))
}

/// `--decoder`'s module: a file, as a shell completes it (relative to the current folder), else
/// a module of the library folders ("mycards/decoder.js").
fn decoder_arg(v: String) -> String {
    let p = Path::new(&v);
    if p.is_file() {
        if let Ok(full) = std::path::absolute(p) {
            return full.display().to_string();
        }
    }
    v
}
