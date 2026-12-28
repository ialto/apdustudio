// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What a JavaScript script asks of the program running it, the window or `apdustudio-cli`:
//! the script's thread sends `Request`s and waits for their answers; each program serves them
//! its own way (the window in its frame loop and its reader thread, the terminal at once).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use crate::decode;
use crate::reader::{Disp, Proto, Share};
use crate::scenario::{self, Target};

/// A line a script adds to the exchanges and the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// `console.log`, `console.debug`.
    Log,
    /// `console.info`.
    Info,
    /// `console.warn`.
    Warn,
    /// `console.error`.
    Error,
    /// A file read or written.
    File,
}

impl Note {
    /// The label of its lines in the report and the log.
    pub fn label(self) -> &'static str {
        match self {
            Note::Log => "log",
            Note::Info => "info",
            Note::Warn => "warn",
            Note::Error => "error",
            Note::File => "file",
        }
    }
}

/// What `show()` shows: in the window's detail, as text in the report and the terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Bytes(Vec<u8>),
    /// A decoded tree, its positions in `source` (empty when it has none).
    Tree {
        source: Vec<u8>,
        tree: decode::Field,
    },
    /// A table: its columns' names, and its rows' cells as text.
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Text(String),
}

impl View {
    /// What it is, as the exchanges say it when there is no title.
    pub fn kind(&self) -> &'static str {
        match self {
            View::Bytes(_) => "Bytes",
            View::Tree { .. } => "Decoded tree",
            View::Table { .. } => "Table",
            View::Text(_) => "Text",
        }
    }

    /// As text: a hex dump, the tree's lines, the table's aligned columns.
    pub fn text(&self) -> String {
        match self {
            View::Bytes(b) => crate::iso::hexdump(b),
            View::Tree { source, tree } => decode::to_text(std::slice::from_ref(tree), source),
            View::Table { columns, rows } => {
                let widths: Vec<usize> = (0..columns.len())
                    .map(|i| {
                        rows.iter()
                            .filter_map(|r| r.get(i))
                            .chain([&columns[i]])
                            .map(|c| c.chars().count())
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                let line = |cells: &[String]| {
                    let parts: Vec<String> = cells
                        .iter()
                        .zip(&widths)
                        .map(|(c, w)| format!("{c:w$}"))
                        .collect();
                    format!("{}\n", parts.join("  ").trim_end())
                };
                let mut s = line(columns);
                for r in rows {
                    s.push_str(&line(r));
                }
                s
            }
            View::Text(t) => {
                let mut t = t.clone();
                if !t.ends_with('\n') {
                    t.push('\n');
                }
                t
            }
        }
    }
}

/// A command sent, as the script sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Exchange {
    /// Its number in the run, from 1 (the report's `[n]`).
    pub number: u32,
    /// The whole answer, or why there is none.
    pub reply: Result<Vec<u8>, String>,
    pub took: Duration,
    /// Why the answer isn't the expected one, when one was given.
    pub mismatch: Option<String>,
}

/// The connected card.
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderInfo {
    pub name: String,
    pub atr: Vec<u8>,
    /// What the reader told of the card as it found it: a phone's reader tells it, a PC/SC
    /// reader doesn't (None).
    pub contactless: Option<crate::reader::Contactless>,
}

/// A command a script sends (`send`, `control`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outgoing {
    pub target: Target,
    pub apdu: Vec<u8>,
    /// Its expected answer, if given.
    pub expected: Option<String>,
    /// Follow 61xx and 6Cxx, or not; None: as set.
    pub follow_up: Option<bool>,
    /// The clear command that `apdu` wraps (secure messaging), shown beside it.
    pub plain: Option<Vec<u8>>,
    /// The alias of its reader, in a script with several readers (`meta.readers`).
    pub reader: Option<String>,
    /// The control code of a CCID escape command; None: the one the reader lists.
    pub code: Option<u32>,
}

/// How `reconnect()` connects a reader again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reconnect {
    /// What happens to the card first: left as it is, reset or unpowered.
    pub disposition: Disp,
    /// None: as the reader was connected.
    pub share: Option<Share>,
    pub proto: Option<Proto>,
}

/// What a parameter or a question takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    /// Bytes in hex: exactly `bytes` of them, or between `min` and `max`.
    Hex {
        bytes: Option<usize>,
        min: Option<usize>,
        max: Option<usize>,
    },
    Number {
        min: Option<f64>,
        max: Option<f64>,
    },
    Boolean,
    /// One of these labels.
    Choice(Vec<String>),
    /// A file's path; reading it is allowed.
    File,
}

/// A value given for a parameter or a question.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Number(f64),
    Bool(bool),
    /// The index of the choice, and its label.
    Choice(usize, String),
    /// A file the person chose: the script may read it.
    File(PathBuf),
    /// A file no person chose: the script's default with no one to ask, or an agent's
    /// parameter. The script reads it only where it reads without asking.
    UnchosenFile(PathBuf),
}

impl Value {
    /// The value, a file in it not chosen by the person.
    pub fn unchosen(self) -> Value {
        match self {
            Value::File(p) => Value::UnchosenFile(p),
            v => v,
        }
    }
}

/// A parameter of a script, or a question it asks during the run.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Its name: `params`' key, or a question's `name`; `--param NAME=VALUE` answers it.
    pub name: String,
    pub label: String,
    pub kind: Kind,
    /// The value it takes when none is given, as typed.
    pub default: Option<String>,
}

impl Field {
    /// Reads `text`, as typed in a form, a terminal or `--param`; Err says what is wrong.
    pub fn parse(&self, text: &str) -> Result<Value, String> {
        let t = text.trim();
        match &self.kind {
            Kind::Text => Ok(Value::Text(text.to_string())),
            Kind::Hex { bytes, min, max } => {
                let b = scenario::parse_hex(t).map_err(|e| match e {
                    scenario::HexError::NotHex => "it isn't hexadecimal".to_string(),
                    scenario::HexError::Incomplete => {
                        "it has an odd number of hex digits".to_string()
                    }
                })?;
                let n = b.len();
                if let Some(want) = bytes {
                    if n != *want {
                        return Err(format!("{want} bytes are expected, not {n}"));
                    }
                }
                if min.is_some_and(|m| n < m) || max.is_some_and(|m| n > m) {
                    let range = match (min, max) {
                        (Some(a), Some(b)) => format!("from {a} to {b} bytes"),
                        (Some(a), None) => format!("at least {a} bytes"),
                        (None, Some(b)) => format!("at most {b} bytes"),
                        _ => unreachable!(),
                    };
                    return Err(format!("{range} are expected, not {n}"));
                }
                Ok(Value::Bytes(b))
            }
            Kind::Number { min, max } => {
                let n: f64 = t.parse().map_err(|_| format!("\"{t}\" isn't a number"))?;
                if !n.is_finite() {
                    return Err(format!("\"{t}\" isn't a number"));
                }
                if let Some(m) = min.filter(|m| n < *m) {
                    return Err(format!("at least {m} is expected"));
                }
                if let Some(m) = max.filter(|m| n > *m) {
                    return Err(format!("at most {m} is expected"));
                }
                Ok(Value::Number(n))
            }
            Kind::Boolean => match t.to_ascii_lowercase().as_str() {
                "true" | "yes" | "y" | "1" | "on" => Ok(Value::Bool(true)),
                "false" | "no" | "n" | "0" | "off" => Ok(Value::Bool(false)),
                _ => Err(format!("\"{t}\" isn't yes or no")),
            },
            Kind::Choice(choices) => {
                // Its label (case aside), or its number from 1.
                if let Some(i) = choices.iter().position(|c| c.eq_ignore_ascii_case(t)) {
                    return Ok(Value::Choice(i, choices[i].clone()));
                }
                match t.parse::<usize>() {
                    Ok(n) if (1..=choices.len()).contains(&n) => {
                        Ok(Value::Choice(n - 1, choices[n - 1].clone()))
                    }
                    _ => Err(format!("\"{t}\" isn't one of: {}", choices.join(", "))),
                }
            }
            Kind::File => {
                if t.is_empty() {
                    Err("a file is expected".into())
                } else {
                    Ok(Value::File(PathBuf::from(t)))
                }
            }
        }
    }

    /// What the field takes, for a terminal's question or a form's hint: "4 bytes in hex".
    pub fn hint(&self) -> String {
        match &self.kind {
            Kind::Text => "text".into(),
            Kind::Hex { bytes: Some(n), .. } => format!("{n} bytes in hex"),
            Kind::Hex {
                min: Some(a),
                max: Some(b),
                ..
            } => format!("{a} to {b} bytes in hex"),
            Kind::Hex { min: Some(a), .. } => format!("{a} bytes or more in hex"),
            Kind::Hex { max: Some(b), .. } => format!("up to {b} bytes in hex"),
            Kind::Hex { .. } => "bytes in hex".into(),
            Kind::Number { .. } => "a number".into(),
            Kind::Boolean => "yes or no".into(),
            Kind::Choice(c) => c.join(", "),
            Kind::File => "a file".into(),
        }
    }
}

/// What a script says of itself (`export const meta`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub description: String,
    /// The API version it was written for.
    pub api: u32,
    /// The aliases of its readers (`meta.readers`), when it uses several; empty: the
    /// connected card only.
    pub readers: Vec<String>,
}

/// A position in a script's file.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub file: PathBuf,
    pub line: u32,
    pub column: u32,
}

/// Why a script stopped before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A check (`expect`, `.expect()`) failed, or a command got no answer: counted in the
    /// run, which fails (exit code 1).
    Check,
    /// An error of the script's own: an exception, a question with no answer, a wrong API
    /// call, `--timeout` (exit code 3).
    Script,
}

/// How a script ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Every iteration returned.
    Done,
    /// It couldn't start: a mistake in the file or its imports, a parameter with no value.
    NotStarted(String),
    /// Stop was pressed.
    Stopped,
    /// It stopped on an error.
    Failed {
        failure: Failure,
        /// "TypeError: x is not a function".
        message: String,
        /// The stack, one frame per line, without ApduStudio's own modules.
        stack: String,
        /// Where in the script's files, when known.
        at: Option<Location>,
    },
}

/// What a script asks of the program running it: the script's thread sends it and, when it
/// has a `reply`, waits for the answer. Dropping `reply` unanswered makes the call fail, as
/// Stop does.
#[derive(Debug)]
pub enum Request {
    /// The script is loaded: its parameters' values, in `fields`' order. Err: no run.
    Params {
        meta: Meta,
        fields: Vec<Field>,
        reply: Sender<Result<Vec<Value>, String>>,
    },
    /// The script uses several readers (`meta.readers`): connects each alias's reader before
    /// its function runs, the first one being the connected card. Err: no run.
    Readers {
        aliases: Vec<String>,
        reply: Sender<Result<(), String>>,
    },
    /// Sends a command to the card (`Target::Card`, following 61xx and 6Cxx as asked, else as
    /// set) or to the reader (a CCID escape command), in the reader of its alias. The exchange
    /// is judged, counted, reported and shown as a `.apdu` script's command, under the current
    /// step.
    Send {
        cmd: Outgoing,
        reply: Sender<Result<Exchange, String>>,
    },
    /// The tree a script decoded from `source` for exchange `number` (`send`'s `decode`: the
    /// answer's data).
    Decoded {
        number: u32,
        source: Vec<u8>,
        tree: decode::Field,
    },
    /// Gives exchange `number` of this iteration its expected answer after the fact
    /// (`.expect()`, `.check()`): it is judged again. The reply says why the answer isn't
    /// the expected one.
    Amend {
        number: u32,
        expected: String,
        reply: Sender<Result<Option<String>, String>>,
    },
    /// The reader and ATR of an alias (None: the first reader).
    Reader {
        alias: Option<String>,
        reply: Sender<Result<ReaderInfo, String>>,
    },
    /// Connects an alias's reader again (`reconnect()`): the card reset, unpowered or left
    /// as it is first. A disconnected reader is connected anew.
    Reconnect {
        alias: Option<String>,
        how: Reconnect,
        reply: Sender<Result<ReaderInfo, String>>,
    },
    /// Disconnects an alias's reader (`disconnect()`).
    Disconnect {
        alias: Option<String>,
        disposition: Disp,
        reply: Sender<Result<(), String>>,
    },
    /// The default function is called for the first time, at this moment: the run's time
    /// counts from here, without the forms and questions before it.
    Begin(Instant),
    /// The description of the next command (`step()`).
    Step(String),
    /// A line in the exchanges and the report.
    Note(Note, String),
    /// A check (`expect`): counted, reported and shown.
    Check { passed: bool, text: String },
    /// Asks the user for `field`'s value (`prompt`, `confirm`, `choose`). Err when nobody
    /// can answer.
    Ask {
        field: Field,
        reply: Sender<Result<Value, String>>,
    },
    /// Asks the user for several values at once (`form`), in one dialog. Err when nobody can
    /// answer.
    Form {
        title: String,
        fields: Vec<Field>,
        reply: Sender<Result<Vec<Value>, String>>,
    },
    /// Shows a value (`show()`): in the exchanges, the report and the terminal.
    Show { title: String, view: View },
    /// Whether the script may read (or write) `path`, outside what it may without asking:
    /// the window asks the user, a terminal says no.
    Allow {
        write: bool,
        path: PathBuf,
        reply: Sender<bool>,
    },
    /// How far the script is (`progress()`).
    Progress { done: f64, total: f64, text: String },
    /// The script's function returned: the iteration ends. The reply says whether another
    /// one follows.
    IterationDone { reply: Sender<bool> },
    /// An entry of the window's console was evaluated: its value as text (None for
    /// `undefined`), or its error.
    Evaluated(Result<Option<String>, String>),
    /// The script ended: its last request.
    Finished(End),
}

/// A program that serves a script's requests one at a time, waiting for each: the terminal,
/// and the tests. (The window serves them in its frame loop.)
pub trait Host {
    fn params(&mut self, meta: &Meta, fields: &[Field]) -> Result<Vec<Value>, String>;
    fn readers(&mut self, aliases: &[String]) -> Result<(), String>;
    fn begin(&mut self, at: Instant);
    fn send(&mut self, cmd: &Outgoing) -> Result<Exchange, String>;
    fn decoded(&mut self, number: u32, source: &[u8], tree: &decode::Field);
    fn amend(&mut self, number: u32, expected: &str) -> Result<Option<String>, String>;
    fn reader(&mut self, alias: Option<&str>) -> Result<ReaderInfo, String>;
    fn reconnect(&mut self, alias: Option<&str>, how: Reconnect) -> Result<ReaderInfo, String>;
    fn disconnect(&mut self, alias: Option<&str>, disposition: Disp) -> Result<(), String>;
    fn step(&mut self, text: &str);
    fn note(&mut self, note: Note, text: &str);
    fn check(&mut self, passed: bool, text: &str);
    fn ask(&mut self, field: &Field) -> Result<Value, String>;
    fn form(&mut self, title: &str, fields: &[Field]) -> Result<Vec<Value>, String>;
    fn show(&mut self, title: &str, view: &View);
    fn allow(&mut self, write: bool, path: &Path) -> bool;
    fn progress(&mut self, done: f64, total: f64, text: &str);
    fn iteration_done(&mut self) -> bool;
}

/// Serves the script's `requests` with `host` until it ends; returns how it ended.
pub fn serve(requests: &Receiver<Request>, host: &mut dyn Host) -> End {
    loop {
        match serve_until(requests, host) {
            Served::Evaluated(_) => {}
            Served::Finished(end) => return end,
        }
    }
}

/// How `serve_until` stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum Served {
    /// A console's entry was evaluated: its value, or its error.
    Evaluated(Result<Option<String>, String>),
    /// The script, or the console, ended.
    Finished(End),
}

/// Serves the requests until a console's entry is evaluated or the engine ends.
pub fn serve_until(requests: &Receiver<Request>, host: &mut dyn Host) -> Served {
    // A reply nobody waits for any more (the script was stopped) is dropped.
    while let Ok(req) = requests.recv() {
        match req {
            Request::Params {
                meta,
                fields,
                reply,
            } => drop(reply.send(host.params(&meta, &fields))),
            Request::Readers { aliases, reply } => drop(reply.send(host.readers(&aliases))),
            Request::Begin(at) => host.begin(at),
            Request::Send { cmd, reply } => drop(reply.send(host.send(&cmd))),
            Request::Decoded {
                number,
                source,
                tree,
            } => host.decoded(number, &source, &tree),
            Request::Amend {
                number,
                expected,
                reply,
            } => drop(reply.send(host.amend(number, &expected))),
            Request::Reader { alias, reply } => drop(reply.send(host.reader(alias.as_deref()))),
            Request::Reconnect { alias, how, reply } => {
                drop(reply.send(host.reconnect(alias.as_deref(), how)))
            }
            Request::Disconnect {
                alias,
                disposition,
                reply,
            } => drop(reply.send(host.disconnect(alias.as_deref(), disposition))),
            Request::Step(text) => host.step(&text),
            Request::Note(note, text) => host.note(note, &text),
            Request::Check { passed, text } => host.check(passed, &text),
            Request::Ask { field, reply } => drop(reply.send(host.ask(&field))),
            Request::Form {
                title,
                fields,
                reply,
            } => drop(reply.send(host.form(&title, &fields))),
            Request::Show { title, view } => host.show(&title, &view),
            Request::Allow { write, path, reply } => drop(reply.send(host.allow(write, &path))),
            Request::Progress { done, total, text } => host.progress(done, total, &text),
            Request::IterationDone { reply } => drop(reply.send(host.iteration_done())),
            Request::Evaluated(v) => return Served::Evaluated(v),
            Request::Finished(end) => return Served::Finished(end),
        }
    }
    Served::Finished(End::Failed {
        failure: Failure::Script,
        message: "the script's thread ended without a word".into(),
        stack: String::new(),
        at: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(kind: Kind) -> Field {
        Field {
            name: "x".into(),
            label: "X".into(),
            kind,
            default: None,
        }
    }

    #[test]
    fn values_are_read_by_their_kind() {
        let hex = field(Kind::Hex {
            bytes: Some(4),
            min: None,
            max: None,
        });
        assert_eq!(
            hex.parse("31 32 33 34"),
            Ok(Value::Bytes(vec![0x31, 0x32, 0x33, 0x34]))
        );
        assert_eq!(hex.parse("3132"), Err("4 bytes are expected, not 2".into()));
        assert_eq!(
            hex.parse("31 3"),
            Err("it has an odd number of hex digits".into())
        );
        let range = field(Kind::Hex {
            bytes: None,
            min: Some(1),
            max: Some(2),
        });
        assert!(range
            .parse("010203")
            .unwrap_err()
            .contains("from 1 to 2 bytes"));
        let n = field(Kind::Number {
            min: Some(1.0),
            max: Some(10.0),
        });
        assert_eq!(n.parse(" 4 "), Ok(Value::Number(4.0)));
        assert_eq!(n.parse("11"), Err("at most 10 is expected".into()));
        assert!(n.parse("four").is_err());
        let b = field(Kind::Boolean);
        assert_eq!(b.parse("Yes"), Ok(Value::Bool(true)));
        assert_eq!(b.parse("0"), Ok(Value::Bool(false)));
        let c = field(Kind::Choice(vec!["Alpha".into(), "Beta".into()]));
        assert_eq!(c.parse("beta"), Ok(Value::Choice(1, "Beta".into())));
        assert_eq!(c.parse("1"), Ok(Value::Choice(0, "Alpha".into())));
        assert!(c.parse("3").unwrap_err().contains("Alpha, Beta"));
    }
}
