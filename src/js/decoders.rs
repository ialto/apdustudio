// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The registered decoders: JavaScript modules, named in the settings, that decode every
//! exchange (typed by hand, sent by a `.apdu` or a JavaScript script). They run in an engine and
//! a thread of their own, each exchange once, when it arrives, within 64 MB and 100 ms. Their
//! context is what ISO/IEC 7816-4 tells of the card's state (`Track`), kept here from the
//! exchanges.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rquickjs::{Context, Ctx, Function, Module, Object, Runtime, TypedArray, Value};

use super::engine::{failure, resolve, set_console, Modules, State};
use super::fs::Places;
use super::host::{End, Note, Request};
use super::tree;
use crate::decode::{self, Span};
use crate::iso;
use crate::scenario::Target;

/// The decoders' engine memory.
pub const MEMORY: usize = 64 << 20;
/// Each decoder's time for an exchange.
pub const TIME: Duration = Duration::from_millis(100);
/// The longest a decoder's module may take to load (its top level).
pub const LOAD_TIME: Duration = Duration::from_secs(1);
const THREAD_STACK: usize = 8 << 20;
const JS_STACK: usize = 4 << 20;
/// The module that runs them (`lib/decoders.js`).
const RUNNER: &str = "apdustudio:decoders";

/// What ISO/IEC 7816-4 tells of a card's state, from its exchanges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub atr: Vec<u8>,
    /// The application last selected by its name (SELECT, P1 04).
    pub application: Option<Vec<u8>>,
    /// The file last selected by its identifier or path (SELECT, P1 00 to 09).
    pub file: Option<Vec<u8>>,
}

impl Track {
    /// Follows a SELECT that succeeded.
    pub fn follow(&mut self, command: &[u8], reply: &[u8]) {
        let ok = matches!(reply, [.., 0x90, 0x00] | [.., 0x61, _]);
        let Some(c) = iso::parse_command(command) else {
            return;
        };
        if !ok || c.cla == 0xFF || c.ins != 0xA4 {
            return;
        }
        match c.p1 {
            0x04 => {
                self.application = Some(c.data.to_vec());
                self.file = None;
            }
            // The MF, when no identifier is given.
            0x00 if c.data.is_empty() => self.file = Some(vec![0x3F, 0x00]),
            0x00..=0x02 | 0x08 | 0x09 => self.file = Some(c.data.to_vec()),
            // The parent DF: its identifier isn't in the command.
            0x03 => self.file = None,
            _ => {}
        }
    }
}

/// Where a command reads or writes, per ISO/IEC 7816-4: its short EF identifier, its record,
/// its offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    pub sfi: Option<u8>,
    pub record: Option<u8>,
    pub offset: Option<u16>,
}

pub fn reach(command: &[u8]) -> Reach {
    let Some(&[cla, ins, p1, p2]) = command.first_chunk::<4>() else {
        return Reach::default();
    };
    if cla == 0xFF {
        return Reach::default();
    }
    // In P2's bits 8 to 4: 0 is the current EF, 31 is reserved.
    let sfi_p2 = Some(p2 >> 3).filter(|s| (1..31).contains(s));
    match ins {
        // READ RECORD(S), UPDATE RECORD, APPEND RECORD.
        0xB2 | 0xB3 | 0xDC | 0xDD => Reach {
            sfi: sfi_p2,
            record: Some(p1),
            offset: None,
        },
        0xE2 => Reach {
            sfi: sfi_p2,
            ..Reach::default()
        },
        // READ BINARY, UPDATE BINARY, WRITE BINARY: an SFI in P1 when its bit 8 is set.
        0xB0 | 0xD6 | 0xD0 if p1 & 0x80 != 0 => Reach {
            sfi: Some(p1 & 0x1F).filter(|s| *s != 0),
            record: None,
            offset: Some(u16::from(p2)),
        },
        0xB0 | 0xD6 | 0xD0 => Reach {
            offset: Some(u16::from_be_bytes([p1 & 0x7F, p2])),
            ..Reach::default()
        },
        _ => Reach::default(),
    }
}

/// A decoder as loaded: its name, and why it can't decode, if so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub name: String,
    pub error: Option<String>,
}

/// A tree a decoder gave: its positions count in `source` (the command, or the answer's data).
/// A decoder that failed gives a tree that says why (`problem`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub by: String,
    pub source: Vec<u8>,
    pub tree: decode::Field,
}

pub enum Job {
    /// A card connected in `reader` (or was reset): what was selected, and the decoders'
    /// states, start again.
    Connected { reader: String, atr: Vec<u8> },
    Exchange {
        id: u64,
        reader: String,
        target: Target,
        command: Vec<u8>,
        reply: Vec<u8>,
    },
}

pub enum Out {
    /// The decoders, as loaded.
    Loaded(Vec<Status>),
    /// Exchange `id`'s trees.
    Decoded { id: u64, trees: Vec<Tree> },
    /// A line of a decoder's console.
    Message {
        by: String,
        note: Note,
        text: String,
    },
}

/// The registered decoders, running.
pub struct Decoders {
    jobs: Option<Sender<Job>>,
    pub results: Receiver<Out>,
    thread: Option<JoinHandle<()>>,
    /// Stops the JavaScript running on the thread, which then ends.
    stop: Arc<AtomicBool>,
}

impl Drop for Decoders {
    fn drop(&mut self) {
        // The thread ends at its next job, or now if a decoder runs.
        self.stop.store(true, Ordering::Relaxed);
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// A decoder's name as the detail shows it: its file's name, or the library path given.
pub fn name_of(module: &str) -> String {
    let p = Path::new(module);
    if p.is_absolute() || module.starts_with('.') {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| module.to_string())
    } else {
        module.to_string()
    }
}

impl Decoders {
    /// Starts the decoders `modules` (files, or paths in the library folders `libs`).
    pub fn start(modules: Vec<String>, libs: Vec<PathBuf>) -> Decoders {
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        let names: Vec<String> = modules.iter().map(|m| name_of(m)).collect();
        let failed = out_tx.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name("decoders".into())
            .stack_size(THREAD_STACK)
            .spawn(move || serve(&modules, &libs, &jobs_rx, &out_tx, &stopped));
        let thread = match thread {
            Ok(t) => Some(t),
            Err(e) => {
                let why = format!("the decoders' thread can't start: {e}");
                let status = names
                    .into_iter()
                    .map(|name| Status {
                        name,
                        error: Some(why.clone()),
                    })
                    .collect();
                let _ = failed.send(Out::Loaded(status));
                None
            }
        };
        Decoders {
            jobs: Some(jobs_tx),
            results: out_rx,
            thread,
            stop,
        }
    }

    pub fn send(&self, job: Job) {
        if let Some(j) = &self.jobs {
            let _ = j.send(job);
        }
    }

    /// Decodes an exchange and waits for its trees (the terminal). What else comes meanwhile
    /// (the decoders' status, their console lines) is added to `others`.
    pub fn decode_now(&self, job: Job, others: &mut Vec<Out>) -> Vec<Tree> {
        let id = match &job {
            Job::Exchange { id, .. } => Some(*id),
            Job::Connected { .. } => None,
        };
        self.send(job);
        let Some(id) = id else {
            return Vec::new();
        };
        while let Ok(o) = self.results.recv() {
            match o {
                Out::Decoded { id: i, trees } if i == id => return trees,
                Out::Decoded { .. } => {}
                o => others.push(o),
            }
        }
        Vec::new()
    }
}

/// A decoder that loaded: its index, name and function.
struct Loaded<'js> {
    index: usize,
    name: String,
    decode: Function<'js>,
}

/// A tree that says why decoder `by` gave none.
fn failed(by: &str, source: &[u8], why: String) -> Tree {
    let mut tree = decode::field(Span::None, by, "", "");
    tree.problem = Some(format!("the decoder failed: {why}"));
    Tree {
        by: by.to_string(),
        source: source.to_vec(),
        tree,
    }
}

fn serve(
    modules: &[String],
    libs: &[PathBuf],
    jobs: &Receiver<Job>,
    out: &Sender<Out>,
    stop: &Arc<AtomicBool>,
) {
    let names: Vec<String> = modules.iter().map(|m| name_of(m)).collect();
    let all_failed = |why: String| {
        let status = names
            .iter()
            .map(|name| Status {
                name: name.clone(),
                error: Some(why.clone()),
            })
            .collect();
        let _ = out.send(Out::Loaded(status));
    };
    let rt = match Runtime::new() {
        Ok(r) => r,
        Err(e) => return all_failed(format!("the JavaScript engine can't start: {e}")),
    };
    rt.set_memory_limit(MEMORY);
    rt.set_max_stack_size(JS_STACK);
    // The end of the decoder running, in nanoseconds from `epoch`; 0 when none runs.
    let epoch = Instant::now();
    let deadline = Arc::new(AtomicU64::new(0));
    {
        let d = deadline.clone();
        let stop = stop.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            let end = d.load(Ordering::Relaxed);
            stop.load(Ordering::Relaxed) || (end != 0 && epoch.elapsed().as_nanos() as u64 >= end)
        })));
    }
    // A decoder reads in its own folder and in the library folders.
    let files: Vec<Result<String, String>> = modules.iter().map(|m| resolve("", m, libs)).collect();
    let first = files
        .iter()
        .flatten()
        .next()
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut places = Places::new(&first, libs, None);
    for f in files.iter().flatten() {
        if let Some(dir) = Path::new(f).parent() {
            places.grant(false, dir);
        }
    }
    let libs = places.libs.clone();
    rt.set_loader(
        Modules {
            libs: libs.clone(),
            loaded: None,
        },
        Modules { libs, loaded: None },
    );
    let ctx = match Context::full(&rt) {
        Ok(c) => c,
        Err(e) => return all_failed(format!("the JavaScript engine can't start: {e}")),
    };
    let (req_tx, req_rx) = mpsc::sync_channel::<Request>(super::engine::DECODER_QUEUE);
    ctx.with(|ctx| {
        if ctx
            .store_userdata(State::for_decoders(req_tx, places))
            .is_err()
        {
            return all_failed("the JavaScript engine can't start".into());
        }
        let runner = match load_runner(&ctx) {
            Ok(r) => r,
            Err(e) => return all_failed(why(&ctx, e)),
        };
        let mut loaded = Vec::new();
        let mut status = Vec::new();
        for (index, (name, file)) in names.iter().zip(&files).enumerate() {
            let decode = match file {
                Err(e) => Err(format!("can't find {name}: {e}")),
                Ok(f) => {
                    // Its top level may never end: it gets a time limit too.
                    let end = epoch.elapsed() + LOAD_TIME;
                    deadline.store(end.as_nanos() as u64, Ordering::Relaxed);
                    let r = load(&ctx, f);
                    let late = epoch.elapsed() >= end;
                    deadline.store(0, Ordering::Relaxed);
                    r.map_err(|e| {
                        if late {
                            format!("it took more than {} s to load", LOAD_TIME.as_secs())
                        } else {
                            e
                        }
                    })
                }
            };
            let error = match decode {
                Ok(decode) => {
                    loaded.push(Loaded {
                        index,
                        name: name.clone(),
                        decode,
                    });
                    None
                }
                Err(e) => Some(e),
            };
            // What its top level wrote.
            drain(&req_rx, name, out);
            status.push(Status {
                name: name.clone(),
                error,
            });
        }
        let _ = out.send(Out::Loaded(status));
        let mut tracks: HashMap<String, Track> = HashMap::new();
        // For each reader, an answer that GET RESPONSE brings in parts.
        let mut parts: HashMap<String, Option<Parts>> = HashMap::new();
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Connected { reader, atr } => {
                    let _ = runner.reset.call::<_, ()>((reader.as_str(),));
                    parts.remove(&reader);
                    tracks.insert(
                        reader,
                        Track {
                            atr,
                            ..Track::default()
                        },
                    );
                }
                Job::Exchange {
                    id,
                    reader,
                    target,
                    command,
                    reply,
                } => {
                    let (command, reply) = match target {
                        Target::Card => {
                            let pending = parts.entry(reader.clone()).or_default();
                            match whole(pending, &command, &reply) {
                                Some(w) => w,
                                None => {
                                    let _ = out.send(Out::Decoded {
                                        id,
                                        trees: Vec::new(),
                                    });
                                    continue;
                                }
                            }
                        }
                        Target::Reader => (command, reply),
                    };
                    let track = tracks.entry(reader.clone()).or_default();
                    let mut trees = Vec::new();
                    for d in &loaded {
                        let start = epoch.elapsed() + TIME;
                        deadline.store(start.as_nanos() as u64, Ordering::Relaxed);
                        let r = run_one(&ctx, &runner, d, &reader, track, target, &command, &reply);
                        let late = epoch.elapsed() >= start;
                        deadline.store(0, Ordering::Relaxed);
                        drain(&req_rx, &d.name, out);
                        let data = data_of(target, &reply);
                        match r {
                            Ok(t) => trees.extend(t),
                            Err(_) if late => trees.push(failed(
                                &d.name,
                                data,
                                format!("it took more than {} ms", TIME.as_millis()),
                            )),
                            Err(e) => trees.push(failed(&d.name, data, why(&ctx, e))),
                        }
                    }
                    if target == Target::Card {
                        track.follow(&command, &reply);
                    }
                    let _ = out.send(Out::Decoded { id, trees });
                }
            }
        }
    });
}

/// An answer coming in parts: the command that asked for it, and its data so far.
type Parts = (Vec<u8>, Vec<u8>);

/// A card's answer that GET RESPONSE commands bring in parts (61xx), put together, so that
/// decoders get it whole with the command that asked for it: None while parts are to come.
fn whole(pending: &mut Option<Parts>, command: &[u8], reply: &[u8]) -> Option<Parts> {
    let get_response = matches!(command, [cla, 0xC0, 0x00, 0x00, ..] if *cla != 0xFF);
    let (sent, mut data) = match pending.take() {
        Some(p) if get_response => p,
        _ => (command.to_vec(), Vec::new()),
    };
    let [body @ .., sw1, sw2] = reply else {
        return Some((sent, reply.to_vec()));
    };
    data.extend_from_slice(body);
    if *sw1 == 0x61 {
        *pending = Some((sent, data));
        return None;
    }
    data.extend([*sw1, *sw2]);
    Some((sent, data))
}

/// An answer's data: without the status word for a card.
fn data_of(target: Target, reply: &[u8]) -> &[u8] {
    match target {
        Target::Card => &reply[..reply.len().saturating_sub(2)],
        Target::Reader => reply,
    }
}

/// Passes on the console lines of decoder `by`.
fn drain(requests: &Receiver<Request>, by: &str, out: &Sender<Out>) {
    while let Ok(r) = requests.try_recv() {
        if let Request::Note(note, text) = r {
            let _ = out.send(Out::Message {
                by: by.to_string(),
                note,
                text,
            });
        }
    }
}

/// Why `e` was thrown, with the place in the decoder.
fn why(ctx: &Ctx, e: rquickjs::Error) -> String {
    match failure(ctx, e) {
        End::Failed { message, stack, .. } => match stack.lines().next() {
            Some(at) => format!("{message} ({})", at.trim_start_matches("at ")),
            None => message,
        },
        _ => "it failed".into(),
    }
}

struct Runner<'js> {
    run: Function<'js>,
    reset: Function<'js>,
}

fn load_runner<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Runner<'js>> {
    set_console(ctx)?;
    let (m, p) = Module::declare(ctx.clone(), RUNNER, include_str!("lib/decoders.js"))?.eval()?;
    p.finish::<()>()?;
    let ns = m.namespace()?;
    Ok(Runner {
        run: ns.get("run")?,
        reset: ns.get("reset")?,
    })
}

/// Loads the decoder in module `file`: its `decode` function.
fn load<'js>(ctx: &Ctx<'js>, file: &str) -> Result<Function<'js>, String> {
    let ns: rquickjs::Result<Object> = (|| {
        let p = Module::import(ctx, file)?;
        p.finish::<Object>()
    })();
    let ns = ns.map_err(|e| why(ctx, e))?;
    ns.get::<_, Value>("decode")
        .ok()
        .and_then(|v| v.into_function())
        .ok_or_else(|| {
            "it exports no decode function: export function decode(exchange, context) { ... }"
                .to_string()
        })
}

fn bytes<'js>(ctx: &Ctx<'js>, b: &[u8]) -> rquickjs::Result<TypedArray<'js, u8>> {
    TypedArray::new_copy(ctx.clone(), b)
}

/// Runs one decoder on an exchange: its trees.
#[allow(clippy::too_many_arguments)]
fn run_one<'js>(
    ctx: &Ctx<'js>,
    runner: &Runner<'js>,
    d: &Loaded<'js>,
    reader: &str,
    track: &Track,
    target: Target,
    command: &[u8],
    reply: &[u8],
) -> rquickjs::Result<Vec<Tree>> {
    let c = Object::new(ctx.clone())?;
    c.set("reader", reader)?;
    c.set("atr", bytes(ctx, &track.atr)?)?;
    if let Some(a) = &track.application {
        c.set("application", bytes(ctx, a)?)?;
    }
    if let Some(f) = &track.file {
        c.set("file", bytes(ctx, f)?)?;
    }
    if target == Target::Card {
        let r = reach(command);
        if let Some(s) = r.sfi {
            c.set("sfi", s)?;
        }
        if let Some(n) = r.record {
            c.set("record", n)?;
        }
        if let Some(o) = r.offset {
            c.set("offset", o)?;
        }
    }
    let target_name = match target {
        Target::Card => "card",
        Target::Reader => "reader",
    };
    let v: Value = runner.run.call((
        d.index,
        d.decode.clone(),
        target_name,
        bytes(ctx, command)?,
        bytes(ctx, reply)?,
        c,
    ))?;
    let Some(o) = v.as_object() else {
        return Ok(Vec::new());
    };
    let mut trees = Vec::new();
    let data = data_of(target, reply);
    for (key, source) in [("command", command), ("answer", data)] {
        let t: Value = o.get(key)?;
        if t.is_null() || t.is_undefined() {
            continue;
        }
        match tree::from_js(&t) {
            Ok(tree) => trees.push(Tree {
                by: d.name.clone(),
                source: source.to_vec(),
                tree,
            }),
            Err(e) => trees.push(failed(&d.name, source, e)),
        }
    }
    Ok(trees)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_select_that_succeeds_is_followed() {
        let mut t = Track::default();
        let select_aid = [0x00, 0xA4, 0x04, 0x00, 0x02, 0x31, 0x54, 0x00];
        t.follow(&select_aid, &[0x6A, 0x82]);
        assert_eq!(t.application, None);
        t.follow(&select_aid, &[0x6F, 0x00, 0x90, 0x00]);
        assert_eq!(t.application.as_deref(), Some(&[0x31, 0x54][..]));
        t.follow(&[0x00, 0xA4, 0x09, 0x00, 0x02, 0x20, 0x01], &[0x61, 0x10]);
        assert_eq!(t.file.as_deref(), Some(&[0x20, 0x01][..]));
        t.follow(&[0x00, 0xA4, 0x00, 0x00], &[0x90, 0x00]);
        assert_eq!(t.file.as_deref(), Some(&[0x3F, 0x00][..]));
        // A new application forgets the file.
        t.follow(&select_aid, &[0x90, 0x00]);
        assert_eq!(t.file, None);
    }

    #[test]
    fn records_and_binaries_say_where_they_read() {
        assert_eq!(
            reach(&[0x00, 0xB2, 0x01, 0x3C, 0x1D]),
            Reach {
                sfi: Some(7),
                record: Some(1),
                offset: None
            }
        );
        assert_eq!(reach(&[0x00, 0xB2, 0x02, 0x04, 0x00]).sfi, None);
        assert_eq!(
            reach(&[0x00, 0xB0, 0x87, 0x10, 0x00]),
            Reach {
                sfi: Some(7),
                record: None,
                offset: Some(0x10)
            }
        );
        assert_eq!(reach(&[0x00, 0xB0, 0x01, 0x02, 0x00]).offset, Some(0x102));
        assert_eq!(reach(&[0xFF, 0xB0, 0x00, 0x00, 0x10]), Reach::default());
    }

    const READER: &str = "Test Reader 0";

    fn exchange(id: u64, command: &[u8], reply: &[u8]) -> Job {
        Job::Exchange {
            id,
            reader: READER.into(),
            target: Target::Card,
            command: command.to_vec(),
            reply: reply.to_vec(),
        }
    }

    #[test]
    fn decoders_get_the_exchange_and_its_context_and_say_why_they_fail() {
        let dir = std::env::temp_dir().join(format!("apdustudio-decoders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.js");
        std::fs::write(
            &good,
            r#"
import { Bits, hex } from "apdustudio";
export function decode(exchange, context) {
  context.state.seen = (context.state.seen ?? 0) + 1;
  if (exchange.command[1] !== 0xB2 || exchange.data.length === 0) return null;
  console.log("record", context.record, "of", context.sfi);
  const b = new Bits(exchange.data);
  return {
    command: { name: "Read", children: [{ name: "Record", value: context.record, bytes: [2, 1] }] },
    answer: {
      name: `Record of ${context.application ? hex(context.application) : "nothing"}`,
      meaning: `exchange ${context.state.seen}, ATR ${hex(context.atr)}`,
      children: [b.field("Version", 6)],
    },
  };
}
"#,
        )
        .unwrap();
        let bad = dir.join("bad.js");
        std::fs::write(
            &bad,
            "export function decode(e) { if (e.command[1] === 0xB2) throw new RangeError(\"no\"); return null; }\n",
        )
        .unwrap();
        let slow = dir.join("slow.js");
        std::fs::write(
            &slow,
            "export function decode(e) { if (e.command[1] === 0xB2) for (;;) {} return null; }\n",
        )
        .unwrap();
        let none = dir.join("none.js");
        std::fs::write(&none, "export const x = 1;\n").unwrap();
        let modules = [&good, &bad, &slow, &none]
            .iter()
            .map(|p| p.display().to_string())
            .chain(["missing/decoder.js".to_string()])
            .collect();
        let d = Decoders::start(modules, vec![dir.clone()]);
        let mut others = Vec::new();
        let mut decode = |job| d.decode_now(job, &mut others);
        d.send(Job::Connected {
            reader: READER.into(),
            atr: vec![0x3B, 0x00],
        });
        let select = [0x00, 0xA4, 0x04, 0x00, 0x02, 0x31, 0x54];
        assert!(decode(exchange(1, &select, &[0x90, 0x00])).is_empty());
        let read = [0x00, 0xB2, 0x01, 0x3C, 0x01];
        let trees = decode(exchange(2, &read, &[0x04, 0x90, 0x00]));
        let mut status = Vec::new();
        let mut messages = Vec::new();
        for o in others {
            match o {
                Out::Loaded(s) => status = s,
                Out::Message { by, text, .. } => messages.push(format!("{by}: {text}")),
                Out::Decoded { .. } => {}
            }
        }
        assert_eq!(
            status,
            [
                Status {
                    name: "good.js".into(),
                    error: None
                },
                Status {
                    name: "bad.js".into(),
                    error: None
                },
                Status {
                    name: "slow.js".into(),
                    error: None
                },
                Status {
                    name: "none.js".into(),
                    error: Some(
                        "it exports no decode function: export function decode(exchange, context) { ... }"
                            .into()
                    )
                },
                Status {
                    name: "missing/decoder.js".into(),
                    error: status[4].error.clone()
                },
            ]
        );
        assert!(
            status[4]
                .error
                .as_deref()
                .is_some_and(|e| e.starts_with("can't find missing/decoder.js")),
            "{status:?}"
        );
        assert_eq!(messages, ["good.js: record 1 of 7"]);
        assert_eq!(trees.len(), 4, "{trees:#?}");
        assert_eq!(trees[0].source, read);
        assert_eq!(trees[0].tree.children[0].at, Span::bytes(2, 1));
        assert_eq!(trees[1].source, [0x04]);
        assert_eq!(trees[1].tree.name, "Record of 31 54");
        assert_eq!(trees[1].tree.meaning, "exchange 2, ATR 3B 00");
        assert_eq!(
            trees[1].tree.children[0].at,
            Span::Bits { first: 0, len: 6 }
        );
        assert_eq!(trees[2].by, "bad.js");
        assert!(
            trees[2]
                .tree
                .problem
                .as_deref()
                .is_some_and(|p| p.starts_with("the decoder failed: RangeError: no (")),
            "{:?}",
            trees[2].tree
        );
        assert_eq!(
            trees[3].tree.problem.as_deref(),
            Some("the decoder failed: it took more than 100 ms")
        );
        // A new card: the states start again.
        d.send(Job::Connected {
            reader: READER.into(),
            atr: vec![0x3B, 0x01],
        });
        let trees = d.decode_now(exchange(3, &read, &[0x04, 0x90, 0x00]), &mut Vec::new());
        assert_eq!(trees[1].tree.meaning, "exchange 1, ATR 3B 01");
        // Nothing was selected on the new card.
        assert_eq!(trees[1].tree.name, "Record of nothing");
        // An answer in parts is decoded whole, with the command that asked for it, when its
        // last part comes.
        let decode = |job| d.decode_now(job, &mut Vec::new());
        assert!(decode(exchange(4, &read, &[0x61, 0x01])).is_empty());
        let trees = decode(exchange(
            5,
            &[0x00, 0xC0, 0x00, 0x00, 0x01],
            &[0x04, 0x90, 0x00],
        ));
        assert_eq!(trees[0].source, read);
        assert_eq!(trees[1].source, [0x04]);
        // The decoder saw it once: its first part (61 01) didn't reach it alone.
        assert_eq!(trees[1].tree.meaning, "exchange 2, ATR 3B 01");
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A decoder whose top level never ends is stopped: the others load, and exchanges are
    /// decoded.
    #[test]
    fn a_decoder_that_never_loads_is_stopped() {
        let dir =
            std::env::temp_dir().join(format!("apdustudio-decoders-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let endless = dir.join("endless.js");
        std::fs::write(
            &endless,
            "for (;;) {}\nexport function decode() { return null; }\n",
        )
        .unwrap();
        let none = dir.join("none.js");
        std::fs::write(&none, "export function decode() { return null; }\n").unwrap();
        let modules = [&endless, &none]
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let started = Instant::now();
        let d = Decoders::start(modules, vec![dir.clone()]);
        let mut others = Vec::new();
        let select = [0x00, 0xA4, 0x04, 0x00, 0x02, 0x31, 0x54];
        assert!(d
            .decode_now(exchange(1, &select, &[0x90, 0x00]), &mut others)
            .is_empty());
        assert!(started.elapsed() < Duration::from_secs(10));
        let status = others
            .iter()
            .find_map(|o| match o {
                Out::Loaded(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            status[0].error.as_deref(),
            Some("it took more than 1 s to load")
        );
        assert_eq!(status[1].error, None);
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
