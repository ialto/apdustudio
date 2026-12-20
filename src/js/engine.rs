// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The engine: a QuickJS runtime on a thread of its own for each run. It loads the script and
//! its modules (ApduStudio's, the script's own files, the libraries'), reads its `meta` and
//! `params`, then calls its default function once per iteration. Everything it needs from
//! the program goes through `Request`s.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Context, Ctx, Function, JsLifetime, Module, Object, Runtime, Value};

use super::fs::{module_name, normalize, Places};
use super::host::{End, Failure, Field, Location, Meta, Request};
use super::native;

/// The version of the API scripts are written for (`meta.api`).
pub const API: u32 = 1;
/// A run's engine memory, by default.
pub const MEMORY: usize = 256 << 20;
/// The requests a script may have waiting for the window or the terminal: past them, it waits.
const QUEUE: usize = 1024;
/// The console lines a decoder may give for one decoding.
pub(super) const DECODER_QUEUE: usize = 256;
/// The longest line a script's console gives (in characters): past it, the line is cut.
const LINE: usize = 1 << 20;

/// `text`, cut at `LINE` characters, with a word on what was left out.
fn capped(text: String) -> String {
    match text.char_indices().nth(LINE) {
        None => text,
        Some((at, _)) => {
            let left = text[at..].chars().count();
            format!("{}… ({left} more characters)", &text[..at])
        }
    }
}
/// The script thread's stack, and the part QuickJS may use.
const THREAD_STACK: usize = 16 << 20;
const JS_STACK: usize = 8 << 20;

/// ApduStudio's modules: their names and sources.
const BUILT_IN: [(&str, &str); 6] = [
    ("apdustudio", include_str!("lib/apdustudio.js")),
    ("apdustudio/crypto", include_str!("lib/crypto.js")),
    ("apdustudio/decode", include_str!("lib/decode.js")),
    ("apdustudio/ui", include_str!("lib/ui.js")),
    ("apdustudio/fs", include_str!("lib/fs.js")),
    (CONSOLE, include_str!("lib/console.js")),
];
/// The bindings to Rust, for ApduStudio's modules only.
pub(super) const NATIVE: &str = "apdustudio:native";
/// Sets the `console` global.
const CONSOLE: &str = "apdustudio:console";

/// How a run is set.
#[derive(Clone, Debug)]
pub struct Options {
    /// Library folders, searched in order for imports such as "mycards/records.js".
    pub libs: Vec<PathBuf>,
    /// The output folder (`--out`); by default `out/` beside the script.
    pub out: Option<PathBuf>,
    pub allow_read: Vec<PathBuf>,
    pub allow_write: Vec<PathBuf>,
    /// The engine's memory, in bytes.
    pub memory: usize,
    /// Stops the run after this time (`--timeout`).
    pub timeout: Option<Duration>,
    /// Gets the files of the modules the script imports, as they load (`--watch`).
    pub loaded: Option<Arc<Mutex<Vec<PathBuf>>>>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            libs: Vec::new(),
            out: None,
            allow_read: Vec::new(),
            allow_write: Vec::new(),
            memory: MEMORY,
            timeout: None,
            loaded: None,
        }
    }
}

/// A script running on its own thread.
pub struct Handle {
    /// What it asks; its last request is `Request::Finished`.
    pub requests: Receiver<Request>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    /// Stops the script at once, even in a loop: its pending and later calls fail, and it
    /// ends with `End::Stopped`.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Stops it from another thread.
    pub fn stopper(&self) -> impl Fn() + Send + 'static {
        let stop = self.stop.clone();
        move || stop.store(true, Ordering::Relaxed)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
        // Its requests are no longer read: each fails, and the thread ends soon.
        if let Some(t) = self.thread.take() {
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// Starts the script `path` on a thread of its own.
pub fn start(path: &Path, opts: Options) -> Handle {
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let path = path.to_path_buf();
    let sender = tx.clone();
    let thread = std::thread::Builder::new()
        .name("script".into())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let end = run(&path, &opts, sender.clone(), flag);
            let _ = sender.send(Request::Finished(end));
        });
    let thread = match thread {
        Ok(t) => Some(t),
        Err(e) => {
            let _ = tx.send(Request::Finished(End::NotStarted(format!(
                "the script's thread can't start: {e}"
            ))));
            None
        }
    };
    Handle {
        requests: rx,
        stop,
        thread,
    }
}

/// Loads the script `path` to read its `meta` and `params`, without running its function:
/// for the window, before the run. Err says why it can't run (a mistake, an import missing).
pub fn describe(path: &Path, opts: Options) -> Result<(Meta, Vec<Field>), String> {
    let handle = start(path, opts);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match handle.requests.recv_timeout(left) {
            // Its reply dropped: the script stops there.
            Ok(Request::Params { meta, fields, .. }) => return Ok((meta, fields)),
            Ok(Request::Allow { reply, .. }) => drop(reply.send(false)),
            Ok(Request::Finished(end)) => {
                return Err(match end {
                    End::NotStarted(why) => why,
                    End::Failed { message, stack, .. } if stack.is_empty() => message,
                    End::Failed { message, stack, .. } => format!(
                        "{message}
{stack}"
                    ),
                    End::Done | End::Stopped => "the script ended while it loaded".into(),
                })
            }
            Ok(_) => {}
            Err(_) => {
                handle.stop();
                return Err("the script took more than 5 s to load".into());
            }
        }
    }
}

/// The window's interactive console: one engine for the window's session, whose variables
/// last from one entry to the next, with ApduStudio's modules as globals.
pub struct Console {
    /// What an entry asks while it runs (commands, questions); each entry ends with
    /// `Request::Evaluated`, and the engine with `Request::Finished`.
    pub handle: Handle,
    /// The entries to evaluate.
    pub input: Sender<String>,
}

impl Console {
    /// Evaluates `code`, once the entry before is evaluated; false when the engine has ended.
    /// A stop from now on ends this entry, even one that comes before the engine reaches it.
    pub fn eval(&self, code: &str) -> bool {
        // Cleared here, not on the engine's thread: there it would forget a stop that came
        // while the engine was still starting (Esc at once, on the first entry).
        self.handle.stop.store(false, Ordering::Relaxed);
        self.input.send(code.to_string()).is_ok()
    }
}

/// The console's globals: the functions of `apdustudio`, `apdustudio/crypto` and
/// `apdustudio/ui`, and the modules by name (`decode` and `fs` only so: their names would hide
/// others). `result` writes an entry's value as the console shows it.
const CONSOLE_SETUP: &str = r#"
import * as api from "apdustudio";
import * as crypto from "apdustudio/crypto";
import * as decode from "apdustudio/decode";
import * as ui from "apdustudio/ui";
import * as fs from "apdustudio/fs";
Object.assign(globalThis, api, crypto, ui, { crypto, decode, ui, fs });
export function result(v) {
  return typeof v === "string" ? JSON.stringify(v) : api.format(v);
}
"#;

/// Starts the console's engine. `dir` is the folder of its relative imports and paths.
pub fn console(dir: &Path, opts: Options) -> Console {
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let (input, entries) = mpsc::channel::<String>();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let base = dir.join("console");
    let sender = tx.clone();
    let thread = std::thread::Builder::new()
        .name("console".into())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let end = console_loop(&base, &opts, sender.clone(), flag, entries);
            let _ = sender.send(Request::Finished(end));
        });
    let thread = match thread {
        Ok(t) => Some(t),
        Err(e) => {
            let _ = tx.send(Request::Finished(End::NotStarted(format!(
                "the console's thread can't start: {e}"
            ))));
            None
        }
    };
    Console {
        handle: Handle {
            requests: rx,
            stop,
            thread,
        },
        input,
    }
}

/// Evaluates the console's entries as they come, until the console is dropped.
fn console_loop(
    base: &Path,
    opts: &Options,
    tx: SyncSender<Request>,
    stop: Arc<AtomicBool>,
    entries: Receiver<String>,
) -> End {
    // The setup is ours and short: a stop that comes meanwhile is for the first entry, which
    // `ready` waits for.
    let ready = Arc::new(AtomicBool::new(false));
    let interrupt = {
        let (stop, ready) = (stop.clone(), ready.clone());
        move || ready.load(Ordering::Relaxed) && stop.load(Ordering::Relaxed)
    };
    let (_rt, ctx, places) = match engine(base, opts, interrupt) {
        Ok(e) => e,
        Err(why) => return End::NotStarted(why),
    };
    ctx.with(|ctx| {
        let state = State {
            tx: tx.clone(),
            stop: stop.clone(),
            deadline: None,
            places: RefCell::new(places),
            // An entry may use the card and ask at once; its imports are import()s.
            running: Cell::new(true),
            linked: Cell::new(true),
            decoder: false,
            aliases: RefCell::new(Vec::new()),
            import_error: RefCell::new(None),
        };
        if ctx.store_userdata(state).is_err() {
            return End::NotStarted("the JavaScript engine can't start".into());
        }
        let setup = set_console(&ctx).and_then(|_| {
            let (module, promise) =
                Module::declare(ctx.clone(), "apdustudio:console-setup", CONSOLE_SETUP)?.eval()?;
            promise.finish::<()>()?;
            module.namespace()?.get::<_, Function>("result")
        });
        let result = match setup {
            Ok(f) => f,
            Err(e) => return failure(&ctx, e),
        };
        ready.store(true, Ordering::Relaxed);
        let name = base.to_string_lossy().into_owned();
        // A stop ends the entry it came for, not the console: `Console::eval` clears it
        // before each entry.
        while let Ok(code) = entries.recv() {
            let value = evaluate(&ctx, &code, &name, &result);
            if tx.send(Request::Evaluated(value)).is_err() {
                break;
            }
        }
        End::Done
    })
}

/// Evaluates an entry as global code, its `let` and `const` kept for the next ones; `await`
/// may be used at its top level. Returns its value as `result` writes it, None for
/// `undefined`.
fn evaluate<'js>(
    ctx: &Ctx<'js>,
    code: &str,
    name: &str,
    result: &Function<'js>,
) -> Result<Option<String>, String> {
    let mut opts = EvalOptions::default();
    opts.strict = false;
    opts.promise = true;
    opts.backtrace_barrier = true;
    opts.filename = Some(name.to_string());
    let value = (|| -> rquickjs::Result<Option<String>> {
        let v: Value = ctx.eval_with_options(code, opts)?;
        let v = match v.as_promise() {
            // With top-level await, the entry's value comes as { value }.
            Some(p) => p.finish::<Value>()?,
            None => v,
        };
        let v = match v.as_object() {
            Some(o) if o.contains_key("value")? => o.get("value")?,
            _ => v,
        };
        // A promise is shown settled: import("lib.js") gives the module.
        let v = match v.as_promise() {
            Some(p) => p.finish::<Value>()?,
            None => v,
        };
        if v.is_undefined() {
            return Ok(None);
        }
        Ok(Some(result.call((v,))?))
    })();
    value.map_err(|e| match failure(ctx, e) {
        End::Failed { message, stack, .. } => {
            let mut message = message;
            if message.contains("redeclaration of") {
                message.push_str(REDECLARED);
            }
            if stack.is_empty() {
                message
            } else {
                format!("{message}\n{}", stack.trim_end())
            }
        }
        End::NotStarted(why) => why,
        End::Done | End::Stopped => STOPPED.into(),
    })
}

/// What to do when an entry declares again a name an earlier one declared.
const REDECLARED: &str = ": the console keeps each entry's let, const and class for the \
    next ones. Assign the variable again, choose another name, or put the code in a block \
    { ... } to keep its names to itself";

/// What the bindings share, in the context's user data.
pub(super) struct State {
    tx: SyncSender<Request>,
    stop: Arc<AtomicBool>,
    deadline: Option<Instant>,
    pub places: RefCell<Places>,
    /// The default function is running: the card, questions and writes may be used.
    pub running: Cell<bool>,
    /// The script's static imports are loaded: an import from now on is an `import()` made
    /// while the code runs, and follows the read permission, as in Deno.
    pub linked: Cell<bool>,
    /// The engine of the registered decoders: they only read the exchanges.
    pub decoder: bool,
    /// The aliases of the script's readers (`meta.readers`); empty: the connected card only.
    pub aliases: RefCell<Vec<String>>,
    /// Why the last import failed, whole: QuickJS cuts its messages at 256 bytes, and two long
    /// paths fill them.
    pub import_error: RefCell<Option<String>>,
}

// SAFETY: State holds no JavaScript value, so it lives as long as anything.
unsafe impl<'js> JsLifetime<'js> for State {
    type Changed<'to> = State;
}

/// Why a call fails after Stop.
const STOPPED: &str = "the run was stopped";
/// Why a registered decoder can't send, ask or write.
pub(super) const FOR_SCRIPTS: &str =
    "a registered decoder only reads the exchanges: that is for scripts";

impl State {
    /// The registered decoders' state: `tx` gets their console's lines.
    pub(super) fn for_decoders(tx: SyncSender<Request>, places: Places) -> State {
        State {
            tx,
            stop: Arc::new(AtomicBool::new(false)),
            deadline: None,
            places: RefCell::new(places),
            running: Cell::new(false),
            linked: Cell::new(false),
            decoder: true,
            aliases: RefCell::new(Vec::new()),
            import_error: RefCell::new(None),
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    /// Sends a request and waits for its answer.
    pub fn call<T>(&self, make: impl FnOnce(Sender<T>) -> Request) -> Result<T, String> {
        if self.stopped() {
            return Err(STOPPED.into());
        }
        if self.decoder {
            return Err(FOR_SCRIPTS.into());
        }
        let (tx, rx) = mpsc::channel();
        self.post(make(tx)).map_err(|()| STOPPED.to_string())?;
        rx.recv().map_err(|_| STOPPED.to_string())
    }

    /// Sends a request that has no answer.
    pub fn tell(&self, r: Request) {
        if !self.stopped() {
            let r = match r {
                Request::Note(note, text) => Request::Note(note, capped(text)),
                r => r,
            };
            let _ = self.post(r);
        }
    }

    /// Sends `r` once there is room: a script that writes faster than the window reads waits
    /// for it, until Stop. A decoder's line that finds no room is dropped (its engine reads
    /// them itself, after the decoding).
    fn post(&self, mut r: Request) -> Result<(), ()> {
        loop {
            match self.tx.try_send(r) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(()),
                Err(TrySendError::Full(back)) => {
                    if self.decoder || self.stopped() {
                        return Err(());
                    }
                    r = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    /// Err while the script loads: `what` (the card, a question) needs the default function.
    pub fn need_run(&self, what: &str) -> Result<(), String> {
        if self.decoder {
            return Err(format!("{what}: {FOR_SCRIPTS}"));
        }
        if self.running.get() {
            Ok(())
        } else {
            Err(format!(
                "{what} can't be used while the script loads: move it into the default function"
            ))
        }
    }

    /// Waits `ms` milliseconds, or less if the run is stopped.
    pub fn sleep(&self, ms: f64) {
        // Infinity, or a time too long to count: until the run stops.
        let end = Duration::try_from_secs_f64(ms.max(0.0) / 1000.0)
            .ok()
            .and_then(|d| Instant::now().checked_add(d));
        while !self.stopped() {
            let now = Instant::now();
            let Some(end) = end else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            if now >= end {
                break;
            }
            std::thread::sleep((end - now).min(Duration::from_millis(20)));
        }
    }
}

/// Finds the scripts' modules.
pub(super) struct Modules {
    pub(super) libs: Vec<PathBuf>,
    /// Gets the files loaded (`Options::loaded`).
    pub(super) loaded: Option<Arc<Mutex<Vec<PathBuf>>>>,
}

fn is_built_in(name: &str) -> bool {
    name.starts_with("apdustudio")
}

/// A module's file: `p` itself, else with `.js`, else its folder's `index.js`.
fn find_file(p: &Path) -> Option<PathBuf> {
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    if p.extension().is_none() {
        let js = p.with_extension("js");
        if js.is_file() {
            return Some(js);
        }
    }
    let index = p.join("index.js");
    index.is_file().then_some(index)
}

/// The name of the module `name` imported from `base`; Err says why there is none.
pub(super) fn resolve(base: &str, name: &str, libs: &[PathBuf]) -> Result<String, String> {
    if BUILT_IN.iter().any(|(n, _)| *n == name) && name != CONSOLE {
        return Ok(name.to_string());
    }
    if name == NATIVE || name == CONSOLE {
        return if is_built_in(base) {
            Ok(name.to_string())
        } else {
            Err("it is ApduStudio's own: import from \"apdustudio\" and its modules".into())
        };
    }
    if is_built_in(name) {
        return Err(
            "ApduStudio's modules are apdustudio, apdustudio/crypto, apdustudio/decode, apdustudio/ui and apdustudio/fs"
                .into(),
        );
    }
    let p = Path::new(name);
    if name.starts_with("./") || name.starts_with("../") || p.is_absolute() {
        if is_built_in(base) {
            return Err("ApduStudio's modules import no file".into());
        }
        let dir = Path::new(base).parent().unwrap_or(Path::new(""));
        let wanted = normalize(&dir.join(name));
        return find_file(&wanted)
            .map(|f| module_name(&f))
            .ok_or_else(|| format!("{} doesn't exist", wanted.display()));
    }
    for lib in libs {
        if let Some(f) = find_file(&lib.join(name)) {
            return Ok(module_name(&f));
        }
    }
    if libs.is_empty() {
        Err("it isn't a file (\"./name.js\") and no library folder is set: add one with --lib DIR, or in the settings".into())
    } else {
        let list: Vec<String> = libs.iter().map(|l| l.display().to_string()).collect();
        Err(format!(
            "it isn't in the library folders ({})",
            list.join(", ")
        ))
    }
}

/// Whether the script may import `file`. The static imports are part of its code; an
/// `import()` made while it runs reads as the script does: in its folder, the library folders
/// and the places allowed (asked in the window).
fn may_import(ctx: &Ctx, file: &Path) -> Result<(), String> {
    let Some(s) = ctx.userdata::<State>() else {
        return Ok(());
    };
    if !s.linked.get() || s.places.borrow().may_read(file) {
        return Ok(());
    }
    let asked = s
        .call(|reply| Request::Allow {
            write: false,
            path: file.to_path_buf(),
            reply,
        })
        .unwrap_or(false);
    if asked {
        s.places.borrow_mut().grant(false, file);
        return Ok(());
    }
    Err(format!(
        "importing {} with import() isn't allowed: import() reads in the script's folder and the library folders, as the script does; --allow-read PATH allows more (an import at the top of a module needs nothing)",
        file.display()
    ))
}

impl Resolver for Modules {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        resolve(base, name, &self.libs)
            .and_then(|f| {
                if is_built_in(&f) {
                    Ok(f)
                } else {
                    may_import(ctx, Path::new(&f)).map(|()| f)
                }
            })
            .map_err(|m| {
                if let Some(s) = ctx.userdata::<State>() {
                    let from = s.places.borrow().display(Path::new(base));
                    *s.import_error.borrow_mut() =
                        Some(format!("can't import \"{name}\" from {from}: {m}"));
                }
                rquickjs::Error::new_resolving_message(base, name, m)
            })
    }
}

impl Loader for Modules {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        if name == NATIVE {
            return Module::declare_def::<native::Native, _>(ctx.clone(), name);
        }
        if let Some((_, src)) = BUILT_IN.iter().find(|(n, _)| *n == name) {
            return Module::declare(ctx.clone(), name, *src);
        }
        if let Some(files) = &self.loaded {
            if let Ok(mut f) = files.lock() {
                f.push(PathBuf::from(name));
            }
        }
        let too_big = std::fs::metadata(name).is_ok_and(|m| m.len() > MEMORY as u64);
        if too_big {
            return Err(rquickjs::Error::new_loading_message(
                name,
                "larger than a script's memory",
            ));
        }
        let src = std::fs::read_to_string(name)
            .map_err(|e| rquickjs::Error::new_loading_message(name, e.to_string()))?;
        Module::declare(ctx.clone(), name, src)
    }
}

/// An engine for the script `path` (its folder, its imports): the runtime, its context, and
/// the places the script may read and write. It stops once `interrupt` says so.
fn engine(
    path: &Path,
    opts: &Options,
    interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<(Runtime, Context, Places), String> {
    let cant = |e: rquickjs::Error| format!("the JavaScript engine can't start: {e}");
    let rt = Runtime::new().map_err(cant)?;
    rt.set_memory_limit(opts.memory);
    rt.set_max_stack_size(JS_STACK);
    rt.set_interrupt_handler(Some(Box::new(interrupt)));
    let mut places = Places::new(path, &opts.libs, opts.out.as_deref());
    for p in &opts.allow_read {
        places.grant(false, p);
    }
    for p in &opts.allow_write {
        places.grant(true, p);
    }
    let libs = places.libs.clone();
    let loader = Modules {
        libs: libs.clone(),
        loaded: opts.loaded.clone(),
    };
    rt.set_loader(Modules { libs, loaded: None }, loader);
    let ctx = Context::full(&rt).map_err(cant)?;
    Ok((rt, ctx, places))
}

/// Runs the script on this thread: loads it, asks its parameters, calls its function.
fn run(path: &Path, opts: &Options, tx: SyncSender<Request>, stop: Arc<AtomicBool>) -> End {
    let deadline = opts.timeout.and_then(|t| Instant::now().checked_add(t));
    let interrupt = {
        let stop = stop.clone();
        move || stop.load(Ordering::Relaxed) || deadline.is_some_and(|d| Instant::now() >= d)
    };
    let (_rt, ctx, places) = match engine(path, opts, interrupt) {
        Ok(e) => e,
        Err(why) => return End::NotStarted(why),
    };
    let timeout = opts.timeout;
    ctx.with(|ctx| {
        let state = State {
            tx,
            stop: stop.clone(),
            deadline,
            places: RefCell::new(places),
            running: Cell::new(false),
            linked: Cell::new(false),
            decoder: false,
            aliases: RefCell::new(Vec::new()),
            import_error: RefCell::new(None),
        };
        if ctx.store_userdata(state).is_err() {
            return End::NotStarted("the JavaScript engine can't start".into());
        }
        let end = match load_and_call(&ctx, path) {
            Ok(end) => end,
            Err(e) => failure(&ctx, e),
        };
        // An error after Stop, or after the time limit, is theirs; a run that ended without
        // Stop pressed, past its time limit, ended for it (a sleep, a wait).
        let stopped = stop.load(Ordering::Relaxed);
        match end {
            End::Failed { .. } | End::Done if stopped => End::Stopped,
            End::Failed { .. } | End::Stopped
                if !stopped && deadline.is_some_and(|d| Instant::now() >= d) =>
            {
                End::Failed {
                    failure: Failure::Script,
                    message: format!(
                        "the run passed its time limit ({} s, --timeout)",
                        timeout.map(|t| t.as_secs_f64()).unwrap_or_default()
                    ),
                    stack: String::new(),
                    at: None,
                }
            }
            end => end,
        }
    })
}

fn load_and_call<'js>(ctx: &Ctx<'js>, path: &Path) -> rquickjs::Result<End> {
    set_console(ctx)?;
    let source = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return Ok(End::NotStarted(format!(
                "can't read {}: {e}",
                path.display()
            )))
        }
    };
    let name = module_name(path);
    let (module, promise) = Module::declare(ctx.clone(), name, source)?.eval()?;
    // The static imports are linked: the module's code runs from here.
    with_state(ctx, |s| s.linked.set(true));
    promise.finish::<()>()?;
    let ns = module.namespace()?;
    let meta = match read_meta(&ns) {
        Ok(m) => m,
        Err(e) => return Ok(script_error(e)),
    };
    if meta.api > API {
        return Ok(script_error(format!(
            "the script is written for API {} (meta.api), and ApduStudio {} has API {API}: update ApduStudio",
            meta.api,
            env!("CARGO_PKG_VERSION")
        )));
    }
    let fields = match read_params(&ns) {
        Ok(f) => f,
        Err(e) => return Ok(script_error(e)),
    };
    let Some(main) = ns.get::<_, Value>("default")?.into_function() else {
        return Ok(script_error(
            "the script has no default function: add export default function (params) { ... }"
                .into(),
        ));
    };
    let values = with_state(ctx, |s| {
        s.call(|reply| Request::Params {
            meta: meta.clone(),
            fields: fields.clone(),
            reply,
        })
    });
    let values = match values {
        Ok(Ok(v)) => v,
        Ok(Err(why)) => return Ok(End::NotStarted(why)),
        Err(_) => return Ok(End::Stopped),
    };
    if !meta.readers.is_empty() {
        let connected = with_state(ctx, |s| {
            *s.aliases.borrow_mut() = meta.readers.clone();
            s.call(|reply| Request::Readers {
                aliases: meta.readers.clone(),
                reply,
            })
        });
        match connected {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Ok(End::NotStarted(why)),
            Err(_) => return Ok(End::Stopped),
        }
    }
    let args = Object::new(ctx.clone())?;
    for (f, v) in fields.iter().zip(values) {
        args.set(f.name.as_str(), native::value_to_js(ctx, &v)?)?;
    }
    with_state(ctx, |s| {
        s.running.set(true);
        s.tell(Request::Begin(Instant::now()));
    });
    loop {
        call_main(&main, &args)?;
        let more = with_state(ctx, |s| s.call(|reply| Request::IterationDone { reply }));
        match more {
            Ok(true) => continue,
            Ok(false) => return Ok(End::Done),
            Err(_) => return Ok(End::Stopped),
        }
    }
}

/// Sets the console global, for the top level of the modules too.
pub(super) fn set_console(ctx: &Ctx) -> rquickjs::Result<()> {
    let (_, p) = Module::declare(
        ctx.clone(),
        "apdustudio:setup",
        "import \"apdustudio:console\";",
    )?
    .eval()?;
    p.finish::<()>()
}

/// Calls the default function; an `async` one is run to its end.
fn call_main<'js>(main: &Function<'js>, args: &Object<'js>) -> rquickjs::Result<()> {
    let v: Value = main.call((args.clone(),))?;
    if let Some(p) = v.as_promise() {
        p.finish::<Value>()?;
    }
    Ok(())
}

pub(super) fn with_state<'js, R>(ctx: &Ctx<'js>, f: impl FnOnce(&State) -> R) -> R {
    let s = ctx
        .userdata::<State>()
        .expect("the run's state is set first");
    f(&s)
}

fn script_error(message: String) -> End {
    End::Failed {
        failure: Failure::Script,
        message,
        stack: String::new(),
        at: None,
    }
}

fn read_meta(ns: &Object) -> Result<Meta, String> {
    let v: Value = ns.get("meta").map_err(|e| e.to_string())?;
    if v.is_undefined() {
        return Ok(Meta::default());
    }
    let Some(o) = v.as_object() else {
        return Err("meta is an object: export const meta = { description: \"...\" }".into());
    };
    let description: Option<String> = o
        .get("description")
        .map_err(|_| "meta.description is text".to_string())?;
    let api: Option<f64> = o
        .get("api")
        .map_err(|_| "meta.api is a number".to_string())?;
    let readers: Option<Vec<String>> = o.get("readers").map_err(|_| READERS.to_string())?;
    let readers = readers.unwrap_or_default();
    check_aliases(&readers)?;
    Ok(Meta {
        description: description.unwrap_or_default(),
        api: api.unwrap_or(0.0) as u32,
        readers,
    })
}

const READERS: &str =
    "meta.readers is a list of aliases, one per reader: readers: [\"card\", \"sam\"]";
/// The most readers a script may use.
pub const MAX_READERS: usize = 8;

/// An alias of `meta.readers`: a letter, then letters, digits, `_` or `-`, 16 characters at most.
pub fn is_alias(a: &str) -> bool {
    a.len() <= 16
        && a.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `meta.readers`: up to 8 different aliases, each a letter then letters, digits, `_` or
/// `-`, 16 characters at most, so that the report and `--reader ALIAS=R` can name them.
fn check_aliases(aliases: &[String]) -> Result<(), String> {
    if aliases.len() > MAX_READERS {
        return Err(format!(
            "meta.readers names {} readers: {MAX_READERS} at most",
            aliases.len()
        ));
    }
    for (i, a) in aliases.iter().enumerate() {
        if !is_alias(a) {
            return Err(format!(
                "meta.readers: \"{a}\" isn't an alias (a letter, then letters, digits, _ or -, \
                 16 characters at most)"
            ));
        }
        if aliases[..i].iter().any(|b| b.eq_ignore_ascii_case(a)) {
            return Err(format!("meta.readers names \"{a}\" twice"));
        }
    }
    Ok(())
}

fn read_params(ns: &Object) -> Result<Vec<Field>, String> {
    let v: Value = ns.get("params").map_err(|e| e.to_string())?;
    if v.is_undefined() {
        return Ok(Vec::new());
    }
    let Some(o) = v.as_object() else {
        return Err("params is an object: export const params = { aid: { type: \"hex\" } }".into());
    };
    let mut fields = Vec::new();
    for key in o.keys::<String>() {
        let key = key.map_err(|e| e.to_string())?;
        let spec: Value = o.get(key.as_str()).map_err(|e| e.to_string())?;
        let Some(spec) = spec.as_object() else {
            return Err(format!(
                "params.{key} is an object: {{ label: \"...\", type: \"text\" }}"
            ));
        };
        fields.push(native::field_of(&key, spec).map_err(|e| format!("params.{key}: {e}"))?);
    }
    Ok(fields)
}

/// The end of a run that threw `e`.
pub(super) fn failure<'js>(ctx: &Ctx<'js>, e: rquickjs::Error) -> End {
    let (name, message, stack) = match e {
        rquickjs::Error::Exception => {
            let v = ctx.catch();
            match v.as_object() {
                Some(o) => (
                    o.get::<_, Option<String>>("name")
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                    o.get::<_, Option<String>>("message")
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                    o.get::<_, Option<String>>("stack")
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                ),
                None => (String::new(), native::text_of(ctx, &v), String::new()),
            }
        }
        e => (String::new(), e.to_string(), String::new()),
    };
    let failure = match name.as_str() {
        "ExpectationError" | "ExchangeError" => Failure::Check,
        _ => Failure::Script,
    };
    // An import that failed: its whole message.
    let message = match with_state(ctx, |s| s.import_error.take()) {
        Some(whole) if message.starts_with("Error resolving module") => whole,
        _ => message,
    };
    let message = if name.is_empty() || name == "Error" && message.is_empty() {
        message
    } else {
        format!("{name}: {message}")
    };
    let (stack, at) = with_state(ctx, |s| clean_stack(&stack, &s.places.borrow()));
    End::Failed {
        failure,
        message,
        stack,
        at,
    }
}

/// The frames of `stack` in the script's files (ApduStudio's own left out), their paths as
/// the exchanges show them; and the first one's place.
fn clean_stack(stack: &str, places: &Places) -> (String, Option<Location>) {
    let mut lines = Vec::new();
    let mut at = None;
    for line in stack.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("at ") else {
            continue;
        };
        let (func, loc) = match rest.rfind(" (") {
            Some(i) if rest.ends_with(')') => (&rest[..i], &rest[i + 2..rest.len() - 1]),
            _ => ("", rest),
        };
        let Some(place) = parse_location(loc) else {
            continue;
        };
        if is_built_in(&place.file.to_string_lossy()) {
            continue;
        }
        let shown = format!(
            "{}:{}:{}",
            places.display(&place.file),
            place.line,
            place.column
        );
        lines.push(if func.is_empty() || func == "<anonymous>" {
            format!("at {shown}")
        } else {
            format!("at {func} ({shown})")
        });
        if at.is_none() {
            at = Some(place);
        }
    }
    (lines.join("\n"), at)
}

/// "C:/cards/read.js:12:5" read as a place.
fn parse_location(s: &str) -> Option<Location> {
    let (rest, column) = s.rsplit_once(':')?;
    let (file, line) = rest.rsplit_once(':')?;
    Some(Location {
        file: PathBuf::from(file),
        line: line.parse().ok()?,
        column: column.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_are_resolved_or_refused_with_a_reason() {
        let dir = std::env::temp_dir().join(format!("apdustudio-resolve-{}", std::process::id()));
        let lib = dir.join("lib");
        std::fs::create_dir_all(lib.join("mycards")).unwrap();
        std::fs::write(dir.join("helper.js"), "").unwrap();
        std::fs::write(lib.join("mycards").join("index.js"), "").unwrap();
        std::fs::write(lib.join("mycards").join("records.js"), "").unwrap();
        let base = module_name(&dir.join("main.js"));
        let libs = vec![normalize(&lib)];
        assert_eq!(resolve(&base, "apdustudio", &libs), Ok("apdustudio".into()));
        assert!(resolve(&base, NATIVE, &libs)
            .unwrap_err()
            .contains("ApduStudio's own"));
        assert_eq!(resolve("apdustudio/ui", NATIVE, &libs), Ok(NATIVE.into()));
        assert_eq!(
            resolve(&base, "apdustudio/decode", &libs),
            Ok("apdustudio/decode".into())
        );
        assert!(resolve(&base, "apdustudio/nothing", &libs)
            .unwrap_err()
            .contains("apdustudio/decode"));
        assert_eq!(
            resolve(&base, "./helper.js", &libs),
            Ok(module_name(&dir.join("helper.js")))
        );
        assert_eq!(
            resolve(&base, "./helper", &libs),
            Ok(module_name(&dir.join("helper.js")))
        );
        assert_eq!(
            resolve(&base, "mycards", &libs),
            Ok(module_name(&lib.join("mycards").join("index.js")))
        );
        assert_eq!(
            resolve(&base, "mycards/records.js", &libs),
            Ok(module_name(&lib.join("mycards").join("records.js")))
        );
        assert!(resolve(&base, "./nothing.js", &libs)
            .unwrap_err()
            .contains("doesn't exist"));
        assert!(resolve(&base, "desfire", &libs)
            .unwrap_err()
            .contains("library folders"));
        assert!(resolve(&base, "desfire", &[])
            .unwrap_err()
            .contains("--lib"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stacks_keep_the_scripts_frames() {
        let dir = normalize(Path::new("w"));
        let places = Places::new(&dir.join("read.js"), &[], None);
        let stack = format!(
            "    at verify (apdustudio:330:9)\n    at check ({}:4:3)\n    at <anonymous> ({}:12:5)\n",
            module_name(&dir.join("lib.js")),
            module_name(&dir.join("read.js"))
        );
        let (s, at) = clean_stack(&stack, &places);
        assert_eq!(s, "at check (lib.js:4:3)\nat read.js:12:5");
        let at = at.unwrap();
        assert_eq!((at.line, at.column), (4, 3));
    }
}
