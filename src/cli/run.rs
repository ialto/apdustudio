// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Runs a script on the connected card: a `.apdu` script by the runner, a JavaScript one by
//! the engine, and the readers' listing.

use super::*;

/// The reader `wanted` names among `readers`: its exact name, its number, or the only one
/// whose name holds it (case ignored).
pub(super) fn pick_reader(readers: &[String], wanted: Option<&str>) -> Result<String, String> {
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
    // The readers to choose from, with their numbers.
    let numbered = |list: &[&String]| {
        list.iter()
            .map(|r| {
                let i = readers.iter().position(|x| x == *r).unwrap_or_default();
                format!("{i} {r}")
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] if readers.is_empty() => Err(format!("No reader matches \"{w}\": there is no reader.")),
        [] => Err(format!(
            "No reader matches \"{w}\". The readers: {}.",
            numbered(&readers.iter().collect::<Vec<_>>())
        )),
        many => Err(format!(
            "More than one reader matches \"{w}\": {}. Name it in full, or give its number.",
            numbered(many)
        )),
    }
}

/// What `readers` writes on the standard error when there is no reader: the list stays empty,
/// and the exit code 0, for the scripts that read them.
pub(super) const NO_READER: &str = "apdustudio-cli: no PC/SC reader is connected. Plug one in, \
then run apdustudio-cli readers again. If it still isn't listed, \"Set up PC/SC on your system\" \
says what the system may need: docs/system-setup.md in https://github.com/ialto/apdustudio.";

pub(super) fn list_readers(
    open: &SystemOpener,
    as_json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let mut failed = |e: reader::Error| {
        let text = card::error_text(e);
        if as_json {
            let line = json(&[
                ("type", J::s("error")),
                ("message", J::s(&text)),
                ("exit", J::I(NOT_RUN as i64)),
            ]);
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(err, "apdustudio-cli: {text}");
        NOT_RUN
    };
    let mut system = match open() {
        Ok(s) => s,
        Err(e) => return failed(e),
    };
    let names = match system.readers() {
        Ok(n) => n,
        // How WinSCard and pcsc-lite say there is none, which the pcsc crate gives as an empty
        // list.
        Err(reader::Error::NoReadersAvailable) => Vec::new(),
        Err(e) => return failed(e),
    };
    if names.is_empty() {
        let _ = writeln!(err, "{NO_READER}");
    }
    let states = system.reader_states(&names).unwrap_or_default();
    for (i, name) in names.iter().enumerate() {
        let st = states.iter().find(|s| &s.name == name);
        let card = match st.map(|s| (reader::card_present(s.state), s)) {
            Some((Some(true), s)) if !s.atr.is_empty() => format!("card, ATR {}", hex(&s.atr)),
            Some((Some(true), _)) => "card".to_string(),
            Some((Some(false), _)) => "no card".to_string(),
            // A phone's reader says why; Windows' while a Direct connection holds the reader.
            Some((None, _)) => system
                .state_note(name)
                .unwrap_or_else(|| "state unavailable".to_string()),
            None => "state unknown".to_string(),
        };
        if as_json {
            let present = st.and_then(|s| reader::card_present(s.state));
            let atr = st.filter(|s| !s.atr.is_empty()).map(|s| hex(&s.atr));
            let line = json(&[
                ("type", J::s("reader")),
                ("number", J::I(i as i64)),
                ("name", J::s(name)),
                ("card", present.map_or(J::Null, J::B)),
                ("atr", J::opt(atr.as_deref())),
            ]);
            let _ = writeln!(out, "{line}");
        } else {
            let _ = writeln!(out, "{i}  {name}  ({card})");
        }
    }
    PASSED
}

/// The connected card: the reader's name, the link and the ATR (None if unreadable), and the
/// service, for a script's other readers.
pub(super) struct Connected {
    pub(super) name: String,
    pub(super) link: Box<dyn CardLink>,
    pub(super) atr: Option<Vec<u8>>,
    pub(super) system: Box<dyn CardSystem>,
}

/// Connects to the card in the reader `wanted` names (None: the first reader).
pub(super) fn connect(
    a: &RunArgs,
    wanted: Option<&str>,
    open: &SystemOpener,
) -> Result<Connected, String> {
    let mut system = open().map_err(card::error_text)?;
    let readers = system.readers().map_err(card::error_text)?;
    let name = pick_reader(&readers, wanted)?;
    let link = system
        .connect(&name, a.share, a.proto)
        .map_err(|e| format!("{name}: {}", card::connect_error_text(&*system, &name, e)))?;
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
pub(super) fn first_reader(a: &RunArgs, opts: &Options) -> Result<Option<String>, String> {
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

/// The longest time limit, in seconds: 30 days. Beyond, a time can't be counted (it would
/// panic).
pub(crate) const MAX_SECONDS: f64 = 2_592_000.0;

/// The window's settings, when the run reads them: not for the window's own agent, which
/// gives its settings as they are in the window.
pub(super) fn saved(a: &RunArgs) -> Option<crate::settings::Settings> {
    let p = a.settings.as_ref().filter(|_| !a.hosted)?;
    Some(crate::settings::load(p).0)
}

/// The library folders set in the window, after those of --lib.
pub(super) fn saved_libraries(a: &RunArgs) -> Vec<PathBuf> {
    saved(a).map(|s| s.libraries).unwrap_or_default()
}

/// The reading commands of the libraries that the person trusted in the window.
pub(super) fn saved_trusted_reading(a: &RunArgs) -> Vec<String> {
    saved(a).map(|s| s.trusted_reading).unwrap_or_default()
}

/// The decoders set in the window.
pub(super) fn saved_decoders(a: &RunArgs) -> Vec<String> {
    saved(a).map(|s| s.decoders).unwrap_or_default()
}

/// Who decoded a tree that `send`'s `decode` gave.
pub(super) const SCRIPT: &str = "the script";

/// The registered decoders of a run: `--decoder`, then those of the settings.
pub(super) struct Decoding {
    pub(super) decoders: Decoders,
    pub(super) reader: String,
    /// Exchanges sent to them.
    pub(super) count: u64,
}

impl Decoding {
    pub(super) fn start(a: &RunArgs, reader: &str, atr: Option<&[u8]>) -> Option<Decoding> {
        let mut modules = a.decoders.clone();
        if !a.no_decoders {
            modules.extend(saved_decoders(a));
        }
        if modules.is_empty() {
            return None;
        }
        let libs = a.libs.iter().cloned().chain(saved_libraries(a)).collect();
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
    pub(super) fn connected(&self, reader: &str, atr: &[u8]) {
        self.decoders.send(Job::Connected {
            reader: reader.to_string(),
            atr: atr.to_vec(),
        });
    }

    /// Exchange `done`'s trees (`reader` the name of the reader it went to, None: the
    /// connected card's); the decoders' console lines and why one can't decode go to
    /// `note(label, text)`.
    pub(super) fn trees(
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

/// What a tree's positions count in: the command, or the answer's data.
pub(super) fn of_what(t: &Tree, done: &Done) -> &'static str {
    match &done.outcome {
        Outcome::Sent { apdu, .. } if *apdu == t.source => "command",
        _ => "answer",
    }
}

/// Says which card the run uses: the report's first lines, or a JSON line.
pub(super) fn announce(a: &RunArgs, c: &Connected, out: &mut dyn Write) {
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

pub(super) fn settings(a: &RunArgs) -> runner::Settings {
    runner::Settings {
        response_buffer: a.response_buffer,
        no_time: a.no_time,
        follow_up: a.follow_up,
    }
}

/// The log's first lines.
pub(super) fn log_head(name: &str) -> String {
    format!(
        "{} {} log\nReader: {name}\n\n",
        crate::app::APP_NAME,
        crate::app::APP_VERSION
    )
}

/// Why a run passed its time limit.
pub(super) const TIMED_OUT: &str = "Stopped: the run passed its time limit (--timeout).";

/// Runs a `.apdu` script; Err when it couldn't start.
pub(super) fn run(a: &RunArgs, open: &SystemOpener, out: &mut dyn Write) -> Result<u8, String> {
    let sc = if a.sent.is_empty() {
        scenario::load(&a.file).map_err(|e| format!("can't read {}: {e}", a.file.display()))?
    } else {
        scenario::parse(&sent_script(&a.sent)).map_err(|e| format!("send: {e}"))?
    };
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
    let (ran, _, link) = within_time(a, || run_apdu_on(a, &sc, c, journal, out, None));
    finish(link, a.disconnect, out);
    ran
}

/// The time a command has at most: the run's time limit or an agent's, the shorter (`Run::within`).
fn within(a: &RunArgs) -> Option<Duration> {
    a.timeout.into_iter().chain(a.limit).min()
}

/// Runs `f`; with `--timeout`, a command the reader doesn't answer is given up once the run
/// passes its time limit (`reader::stall`).
fn within_time<T>(a: &RunArgs, f: impl FnOnce() -> T) -> T {
    match a.timeout {
        Some(limit) => {
            let started = Instant::now();
            reader::stall::stop_when(move || started.elapsed() >= limit, f)
        }
        None => f(),
    }
}

/// Why an agent's run stopped early (`mcp`).
pub(super) const CANCELLED: &str =
    "Stopped: the agent's call was cancelled, or passed its time limit.";

/// Runs the `.apdu` script `sc` on the card `c`; gives back the exit code (Err: it couldn't
/// start), the service and the link. An agent's run gives its cancel, which stops it between
/// two commands, and how its guard lets each command go.
pub(super) fn run_apdu_on(
    a: &RunArgs,
    sc: &scenario::Scenario,
    c: Connected,
    mut journal: Option<Journal>,
    out: &mut dyn Write,
    agent: Option<(&Cancel, Judge)>,
) -> (Result<u8, String>, Box<dyn CardSystem>, Box<dyn CardLink>) {
    let (cancel, judge) = agent.unzip();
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
    run.sent_as(a.origin, a.numbers.clone());
    run.within(within(a));
    run.judged_by(judge);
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
            cmd.map(|c| (c.target, c.text.as_str())),
            a.hosted,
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
        let mut notes: Vec<(String, String)> = Vec::new();
        // The registered decoders' trees: in the report under the exchange (the run's last
        // command, after a failed VERIFY or a lost connection, has its summary already: JSON
        // only).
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
                    notes.push((label.to_string(), text.to_string()));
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
            let mut lines = |done: &Done, iteration: u32, out: &mut dyn Write| {
                let _ = writeln!(out, "{}", exchange(iteration, done));
                // What the decoders said (one that can't decode, their console).
                for (level, text) in notes.drain(..) {
                    let level = if level == "warn" || level == "error" {
                        level
                    } else {
                        "log".into()
                    };
                    let line = json(&[
                        ("type", J::s("message")),
                        ("level", J::S(level)),
                        ("text", J::S(text)),
                    ]);
                    let _ = writeln!(out, "{line}");
                }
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
    drop(log);
    let failure = journal.as_ref().and_then(Journal::failure);
    if a.json {
        if let Some(f) = &failure {
            let line = json(&[
                ("type", J::s("message")),
                ("level", J::s("error")),
                ("text", J::s(f)),
            ]);
            let _ = writeln!(out, "{line}");
        }
        let line = summary_json(&summary, summary.stopped.as_deref(), code);
        let _ = writeln!(out, "{line}");
    } else {
        let _ = write!(out, "{}", summary.report.get(printed..).unwrap_or_default());
        if let Some(f) = &failure {
            let _ = writeln!(out, "{f}");
        }
        let _ = writeln!(out);
    }
    (Ok(code), system, link)
}

/// Runs a JavaScript script; Err when it couldn't start.
pub(super) fn run_js<'a, 'i>(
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
        judge: None,
        cancel: None,
    };
    let (code, _, link) = within_time(a, || run_js_on(a, opts, c, lent, out, err));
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
pub(super) fn js_options(a: &RunArgs) -> Options {
    Options {
        libs: a.libs.iter().cloned().chain(saved_libraries(a)).collect(),
        out: a.out.clone(),
        allow_read: a.allow_read.clone(),
        allow_write: a.allow_write.clone(),
        timeout: a.timeout,
        ..Options::default()
    }
}

/// What a JavaScript run uses beside its arguments: the log, the terminal to ask in, and for
/// an agent's run (`mcp`) the guard on its commands, how it lets each go, and its cancel.
pub(super) struct Lent<'a, 'i> {
    pub(super) journal: Option<Journal>,
    pub(super) input: Option<&'a mut (dyn BufRead + 'i)>,
    pub(super) guard: Option<&'a Guard<'a>>,
    pub(super) judge: Option<Judge>,
    pub(super) cancel: Option<&'a Cancel>,
}

/// Runs the JavaScript script `a.file` on the card `c`; gives back the exit code, the service
/// and the link (None once the script disconnected it). The other readers of the script are
/// disconnected.
pub(super) fn run_js_on<'a, 'i>(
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
        judge,
        cancel,
    } = lent;
    announce(a, &c, out);
    let file = a.file.display().to_string();
    let decoding = Decoding::start(a, &c.name, c.atr.as_deref());
    let (mut session, first) = Session::start(&file, a.iterations, settings(a));
    session.sent_as(a.origin, a.numbers.clone());
    session.within(within(a));
    session.judged_by(judge);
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
    if let Some(f) = t.journal.as_ref().and_then(Journal::failure) {
        let _ = writeln!(t.err, "apdustudio-cli: {f}");
    }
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
    if let End::NotStarted(why) = &end {
        t.line(&[
            ("type", J::s("error")),
            ("message", J::s(why)),
            ("exit", J::I(NOT_RUN as i64)),
        ]);
    }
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
        // A .apdu run stops itself on a failed VERIFY or a lost connection: the summary says
        // why.
        End::Done => summary.stopped.clone(),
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

pub(super) fn open_log(p: &Path) -> Result<Journal, String> {
    Journal::create(p).map_err(|e| format!("can't write the log {}: {e}", p.display()))
}

/// Ends the connection; a failure is said, not fatal.
pub(super) fn finish(link: Box<dyn CardLink>, disp: Disp, out: &mut dyn Write) {
    if let Err((link, e)) = link.disconnect(disp) {
        let _ = writeln!(
            out,
            "Disconnect: {}",
            card::link_error_text(link.as_ref(), e)
        );
    }
}
