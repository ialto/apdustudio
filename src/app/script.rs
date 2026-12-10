// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! JavaScript scripts in the window. Opening one reads its description and parameters (the
//! Script panel shows them); Run starts it on a thread of its own and serves its requests in the
//! frame loop, as `step_run` serves a `.apdu` run: commands go to the reader thread, questions
//! open a dialog, messages and checks land in the exchanges. The script is edited in the
//! developer's editor, and read again when it is saved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use super::dialogs::{Dialog, FormReply};
use super::editor;
use super::transcript::{Channel, Decoded, Level, Verdict, Via, SCRIPT};
use super::ApduStudio;
use crate::card;
use crate::js::engine::{self, Console, Handle, Options};
use crate::js::host::{
    End, Exchange, Field, Kind, Location, Meta, Note, Outgoing, ReaderInfo, Reconnect, Request,
    Value, View,
};
use crate::js::readers::{self, Conn, Readers};
use crate::js::session::Session;
use crate::reader::Disp;
use crate::runner::{Done, Outcome, Run};
use crate::scenario::{Scenario, Target};
use crate::worker::Devices;

/// The run form's fields that choose a reader: "reader:sam".
const READER_FIELD: &str = "reader:";

/// How long a frame serves a running script at most. Within it the script's requests and its
/// commands' answers are taken as they come, so a script goes at the card's pace rather than
/// a frame or two per command, and the window still draws.
const JS_SHARE: Duration = Duration::from_millis(8);

/// Why a reader request finds no run's readers on the reader thread.
const NO_RUN: &str = "the run is over";

/// The name and ATR of each reader after the first.
fn extra_atrs(rd: &Readers) -> Vec<(String, Vec<u8>)> {
    rd.extras
        .iter()
        .map(|e| {
            let atr = e.link.as_ref().and_then(|l| l.status().ok()).map(|s| s.atr);
            (e.conn.name.clone(), atr.unwrap_or_default())
        })
        .collect()
}

/// Whether `p` is a JavaScript script.
pub(super) fn is_js(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("js") || e.eq_ignore_ascii_case("mjs"))
}

/// How often the open script's file is looked at, to read it again once saved.
const RELOAD_POLL: Duration = Duration::from_millis(500);

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The open JavaScript script.
pub(super) struct JsScript {
    pub(super) path: PathBuf,
    pub(super) meta: Meta,
    pub(super) fields: Vec<Field>,
    /// Why it can't run: a mistake in it or its imports.
    pub(super) error: Option<String>,
    modified: Option<SystemTime>,
    last_look: Instant,
    /// The values given last, by name: the form shows them again.
    values: HashMap<String, String>,
    /// Files the person allowed it to read or write, for as long as it is open.
    granted: Vec<(bool, PathBuf)>,
    /// The steps of the run going on, or of the last one.
    pub(super) steps: Vec<String>,
    /// `progress()`: done, total and text.
    pub(super) progress: Option<(f64, f64, String)>,
    /// Where the last run stopped on an error.
    pub(super) failure: Option<Location>,
    /// The editor **Open in ...** uses.
    pub(super) editor: editor::Found,
}

/// A JavaScript run going on.
pub(super) struct JsRun {
    handle: Handle,
    /// Away on the reader thread while a command is sent.
    session: Option<Session>,
    /// A request is being served (a dialog, the reader thread): the next ones wait.
    waiting: bool,
    /// The exchanges' ids in the transcript, by number in this iteration.
    ids: Vec<u64>,
    /// `meta.readers`, once connected; empty: the connected card only.
    aliases: Vec<String>,
    /// The readers chosen in the run's form for the aliases after the first.
    chosen: Vec<String>,
    /// An entry of the console: where its engine takes the next entries.
    console: Option<Sender<String>>,
    /// Stop was asked.
    stopped: bool,
}

impl JsRun {
    /// An entry of the console, evaluated by `engine`.
    pub(super) fn console(engine: Console, session: Session) -> JsRun {
        let Console { handle, input } = engine;
        JsRun {
            handle,
            session: Some(session),
            waiting: false,
            ids: Vec::new(),
            aliases: Vec::new(),
            chosen: Vec::new(),
            console: Some(input),
            stopped: false,
        }
    }

    /// The console's engine back, after its entry; and whether Stop was asked.
    pub(super) fn into_console(self) -> (Option<Console>, bool) {
        let JsRun {
            handle,
            console,
            stopped,
            ..
        } = self;
        (console.map(|input| Console { handle, input }), stopped)
    }

    /// The alias names the connected card: none, or the first of `meta.readers`.
    fn is_first(&self, alias: Option<&str>) -> bool {
        alias.is_none() || alias == self.aliases.first().map(String::as_str)
    }
}

/// The text a form shows for `f` first: the value given last, else its default.
fn first_text(f: &Field, values: &HashMap<String, String>) -> String {
    if let Some(v) = values.get(&f.name) {
        return v.clone();
    }
    match (&f.default, &f.kind) {
        (Some(d), _) => d.clone(),
        (None, Kind::Boolean) => "no".into(),
        (None, Kind::Choice(c)) => c.first().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}

impl ApduStudio {
    /// What a run of the script at `path` may use: the library folders of the settings, and
    /// the files the person allowed.
    pub(super) fn js_options(&self, granted: &[(bool, PathBuf)]) -> Options {
        Options {
            libs: self.settings.libraries.clone(),
            allow_read: granted
                .iter()
                .filter(|(w, _)| !w)
                .map(|(_, p)| p.clone())
                .collect(),
            allow_write: granted
                .iter()
                .filter(|(w, _)| *w)
                .map(|(_, p)| p.clone())
                .collect(),
            ..Options::default()
        }
    }

    /// Opens a JavaScript script: its description and parameters, or why it can't run.
    pub(super) fn open_js(&mut self, path: PathBuf) {
        let same = self.js.as_ref().filter(|j| j.path == path);
        let values = same.map(|j| j.values.clone()).unwrap_or_default();
        let granted = same.map(|j| j.granted.clone()).unwrap_or_default();
        let reload = same.is_some();
        let (meta, fields, error) = match engine::describe(&path, self.js_options(&granted)) {
            Ok((m, f)) => (m, f, None),
            Err(e) => (Meta::default(), Vec::new(), Some(e)),
        };
        self.scenario = Scenario::default();
        self.file = Some(path.clone());
        self.index = 0;
        self.reset_row_results();
        self.scenario_modified = false;
        let name = path.display().to_string();
        let verb = if reload { "Read again" } else { "Opened" };
        self.log(&format!("{verb} {name}\n"));
        let what = if meta.description.is_empty() {
            String::new()
        } else {
            format!(": {}", meta.description)
        };
        self.transcript
            .note(Level::Info, format!("{verb} {name} (JavaScript){what}"));
        self.status = format!("{verb} {name}");
        if let Some(e) = &error {
            self.transcript
                .note(Level::Error, format!("The script can't run: {e}"));
            self.status = format!("{name} can't run: see the exchanges.");
        }
        self.js = Some(JsScript {
            modified: modified(&path),
            last_look: Instant::now(),
            path,
            meta,
            fields,
            error,
            values,
            granted,
            steps: Vec::new(),
            progress: None,
            failure: None,
            editor: editor::find(self.settings.editor.as_deref()),
        });
    }

    /// Reads the open script again when its file was saved since (not during a run).
    pub(super) fn reload_js_if_saved(&mut self) {
        if self.running {
            return;
        }
        let Some(js) = self.js.as_mut() else {
            return;
        };
        if js.last_look.elapsed() < RELOAD_POLL {
            return;
        }
        js.last_look = Instant::now();
        let now = modified(&js.path);
        if now.is_some() && now != js.modified {
            let path = js.path.clone();
            self.open_js(path);
        }
    }

    /// Run (F5) with a JavaScript script open.
    pub(super) fn start_js_run(&mut self) {
        let Some(js) = self.js.as_mut() else {
            return;
        };
        if let Some(e) = &js.error {
            let e = e.clone();
            self.alert(format!("The script can't run: {e}"));
            return;
        }
        if !self.need_card() {
            return;
        }
        let Some(js) = self.js.as_mut() else {
            return;
        };
        js.steps.clear();
        js.progress = None;
        js.failure = None;
        let path = js.path.clone();
        let granted = js.granted.clone();
        let iterations = self.repeat_count.trim().parse::<u32>().unwrap_or(1).max(1);
        let (session, first) =
            Session::start(&path.display().to_string(), iterations, self.run_settings());
        self.log(&first);
        let handle = engine::start(&path, self.js_options(&granted));
        // The connected card is the run's first reader; the others connect when it asks.
        let first = Conn {
            name: self.reader_name(),
            share: self.card_info.as_ref().map_or(self.share, |c| c.share),
            proto: self.card_info.as_ref().map_or(self.proto, |c| c.proto),
        };
        self.worker.call_quiet(
            move |d| d.readers = Some(Readers::new(first)),
            |_: &mut ApduStudio, _| {},
        );
        self.transcript.note(
            Level::Info,
            format!(
                "Run: {}, {iterations} iteration{}",
                path.display(),
                if iterations == 1 { "" } else { "s" }
            ),
        );
        self.js_run = Some(JsRun {
            handle,
            session: Some(session),
            waiting: false,
            ids: Vec::new(),
            aliases: Vec::new(),
            chosen: Vec::new(),
            console: None,
            stopped: false,
        });
        self.running = true;
        self.stop_requested = false;
        self.status =
            "Running. Stop or Esc stops it at once; a command on its way ends first.".into();
    }

    /// Serves the script's requests for up to `JS_SHARE`; called each frame while it runs.
    /// `stop` (Esc, or the Stop button) stops it at once.
    pub(super) fn step_js(&mut self, stop: bool) {
        let end = Instant::now() + JS_SHARE;
        let Some(mut r) = self.js_run.take() else {
            return;
        };
        if stop || self.stop_requested {
            self.stop_requested = false;
            r.stopped = true;
            r.handle.stop();
            // Its questions are dropped unanswered: the script stops there.
            let before = self.dialogs.len();
            self.dialogs.retain(|d| !d.is_script_question());
            if self.dialogs.len() < before {
                r.waiting = false;
            }
        }
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if r.waiting {
                // Its command is with the reader thread: its answer is applied with the run in
                // its place, where the answer looks for it. A question waits for the person.
                if left.is_zero() || !self.worker.has_pending() {
                    break;
                }
                self.js_run = Some(r);
                if let Some((then, answer)) = self.worker.wait(left) {
                    then(self, answer);
                }
                let Some(back) = self.js_run.take() else {
                    return;
                };
                r = back;
                continue;
            }
            let next = if left.is_zero() {
                r.handle.requests.try_recv()
            } else {
                r.handle.requests.recv_timeout(left).map_err(|e| match e {
                    RecvTimeoutError::Timeout => TryRecvError::Empty,
                    RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
                })
            };
            match next {
                Ok(Request::Evaluated(value)) => return self.finish_console(r, Ok(value)),
                Ok(Request::Finished(end)) if r.console.is_some() => {
                    return self.finish_console(r, Err(end))
                }
                Ok(Request::Finished(end)) => return self.finish_js(r, end),
                Ok(req) => self.serve_js(&mut r, req),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let end = End::NotStarted("the script's thread ended without a word".into());
                    if r.console.is_some() {
                        return self.finish_console(r, Err(end));
                    }
                    return self.finish_js(r, end);
                }
            }
        }
        self.js_run = Some(r);
    }

    /// Runs `f` on the run's accounts, its report lines written to the log.
    fn with_session<T>(
        &mut self,
        r: &mut JsRun,
        f: impl FnOnce(&mut Session, &mut dyn FnMut(&str)) -> T,
    ) -> Option<T> {
        let session = r.session.as_mut()?;
        let mut lines: Vec<String> = Vec::new();
        let out = f(session, &mut |l| lines.push(l.to_string()));
        self.write_log_lines(&lines);
        Some(out)
    }

    fn serve_js(&mut self, r: &mut JsRun, req: Request) {
        match req {
            Request::Params {
                meta,
                fields,
                reply,
            } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let (mut all, mut texts) = match self.reader_fields(&meta.readers, &values) {
                    Ok(f) => f,
                    Err(why) => {
                        let _ = reply.send(Err(why));
                        return;
                    }
                };
                if let Some(js) = self.js.as_mut() {
                    js.meta = meta;
                }
                texts.extend(fields.iter().map(|f| first_text(f, &values)));
                all.extend(fields);
                let fields = all;
                if fields.is_empty() {
                    let _ = reply.send(Ok(Vec::new()));
                    return;
                }
                let name = self
                    .js
                    .as_ref()
                    .and_then(|j| j.path.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.dialogs.push_back(Dialog::form(
                    format!("Run {name}"),
                    fields,
                    texts,
                    FormReply::Params(reply),
                ));
                r.waiting = true;
            }
            Request::Readers { aliases, reply } => self.js_readers(r, aliases, reply),
            Request::Begin(at) => {
                self.with_session(r, |s, _| s.begin(at));
            }
            Request::Send { cmd, reply } => self.js_send(r, cmd, reply),
            Request::Decoded {
                number,
                source,
                tree,
            } => {
                self.with_session(r, |s, log| s.decoded(None, &source, &tree, log));
                let at = (number as usize).checked_sub(1);
                if let Some(id) = at.and_then(|i| r.ids.get(i)) {
                    self.transcript.add_decoded(
                        *id,
                        Decoded {
                            by: SCRIPT.into(),
                            source,
                            tree,
                        },
                    );
                }
            }
            Request::Amend {
                number,
                expected,
                reply,
            } => {
                let amended = self
                    .with_session(r, |s, log| s.amend(number, &expected, log))
                    .unwrap_or_else(|| Err("the run is over".into()));
                let answer = amended.map(|(why, _)| {
                    let at = (number as usize).checked_sub(1);
                    if let Some(id) = at.and_then(|i| r.ids.get(i)) {
                        let v = match &why {
                            Some(w) => Verdict::Failed(w.clone()),
                            None => Verdict::Passed,
                        };
                        self.transcript.set_verdict(*id, v);
                    }
                    why
                });
                let _ = reply.send(answer);
            }
            Request::Reader { alias, reply } if r.is_first(alias.as_deref()) => {
                let answer = match (&self.card_info, self.card_open) {
                    (Some(c), true) => Ok(ReaderInfo {
                        name: self.reader_name(),
                        atr: c.atr.clone(),
                    }),
                    _ => Err(card::NO_CONNECTION.to_string()),
                };
                let _ = reply.send(answer);
            }
            Request::Reader { alias, reply } => {
                r.waiting = true;
                self.worker.call(
                    move |d| {
                        let Devices { card, readers, .. } = d;
                        let rd = readers.as_mut().ok_or(NO_RUN)?;
                        rd.info(card, alias.as_deref())
                    },
                    move |app: &mut ApduStudio, answer| {
                        if let Some(r) = app.js_run.as_mut() {
                            r.waiting = false;
                        }
                        let _ = reply.send(answer.map_err(|e| e.to_string()).and_then(|a| a));
                    },
                );
            }
            Request::Reconnect { alias, how, reply } => self.js_reconnect(r, alias, how, reply),
            Request::Disconnect {
                alias,
                disposition,
                reply,
            } => self.js_disconnect(r, alias, disposition, reply),
            Request::Step(text) => {
                self.with_session(r, |s, _| s.step(&text));
                self.transcript.note(Level::Info, format!("Step: {text}"));
                self.status = format!("Running: {text}");
                if let Some(js) = self.js.as_mut() {
                    js.steps.push(text);
                }
            }
            Request::Note(note, text) => {
                self.with_session(r, |s, log| s.note(note, &text, log));
                let level = match note {
                    Note::Warn => Level::Warning,
                    Note::Error => Level::Error,
                    _ => Level::Info,
                };
                self.transcript.note(level, text);
            }
            Request::Check { passed, text } => {
                self.with_session(r, |s, log| s.check(passed, &text, log));
                if passed {
                    self.transcript
                        .note(Level::Info, format!("Check passed: {text}"));
                } else {
                    self.transcript
                        .note(Level::Error, format!("Check failed: {text}"));
                }
            }
            Request::Ask { field, reply } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let text = first_text(&field, &values);
                self.dialogs.push_back(Dialog::form(
                    "The script asks".into(),
                    vec![field],
                    vec![text],
                    FormReply::Ask(reply),
                ));
                r.waiting = true;
            }
            Request::Form {
                title,
                fields,
                reply,
            } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let texts = fields.iter().map(|f| first_text(f, &values)).collect();
                let title = if title.is_empty() {
                    "The script asks".to_string()
                } else {
                    title
                };
                self.dialogs
                    .push_back(Dialog::form(title, fields, texts, FormReply::Form(reply)));
                r.waiting = true;
            }
            Request::Show { title, view } => {
                self.with_session(r, |s, log| s.show(&title, &view, log));
                let title = if title.is_empty() {
                    view.kind().to_string()
                } else {
                    title
                };
                // The detail follows the run when it shows nothing or its last entry.
                let follow = self.transcript.selected.is_none()
                    || self.transcript.selected == self.transcript.last_id();
                let id = match view {
                    // Text reads in the list: nothing more for the detail.
                    View::Text(t) => {
                        self.transcript
                            .note(Level::Info, format!("{title}\n{}", t.trim_end()));
                        None
                    }
                    v => Some(self.transcript.note_view(title, v)),
                };
                if follow && id.is_some() {
                    self.transcript.selected = id;
                }
            }
            Request::Allow { write, path, reply } => {
                let known = self
                    .js
                    .as_ref()
                    .is_some_and(|j| j.granted.iter().any(|(w, p)| *w == write && *p == path));
                if known {
                    let _ = reply.send(true);
                } else {
                    self.dialogs.push_back(Dialog::Allow { write, path, reply });
                    r.waiting = true;
                }
            }
            Request::Progress { done, total, text } => {
                self.status = if text.is_empty() {
                    format!("Running: {done} of {total}")
                } else {
                    format!("Running: {text} ({done} of {total})")
                };
                if let Some(js) = self.js.as_mut() {
                    js.progress = Some((done, total, text));
                }
            }
            Request::IterationDone { reply } => {
                r.ids.clear();
                let (more, status) = self
                    .with_session(r, |s, log| s.iteration_done(log))
                    .unwrap_or((false, String::new()));
                if more {
                    self.transcript.note(Level::Info, status.clone());
                    self.status = status;
                    if let Some(js) = self.js.as_mut() {
                        js.steps.clear();
                    }
                }
                let _ = reply.send(more);
            }
            Request::Evaluated(_) | Request::Finished(_) => {}
        }
    }

    /// The run form's fields for `aliases` (`meta.readers`), when the script uses several
    /// readers: the first is the connected card's, each other one chooses among the other
    /// readers, the one chosen last for this script first. Err: too few readers.
    fn reader_fields(
        &self,
        aliases: &[String],
        values: &HashMap<String, String>,
    ) -> Result<(Vec<Field>, Vec<String>), String> {
        if aliases.len() < 2 {
            return Ok((Vec::new(), Vec::new()));
        }
        let connected = self.reader_name();
        let others: Vec<String> = self
            .readers
            .iter()
            .filter(|r| **r != connected)
            .cloned()
            .collect();
        if others.len() < aliases.len() - 1 {
            return Err(format!(
                "the script uses {} readers ({}), and {} has {} other than {connected}: plug \
                 one in, then Refresh",
                aliases.len(),
                aliases.join(", "),
                if cfg!(test) {
                    "the system"
                } else {
                    "this computer"
                },
                others.len()
            ));
        }
        let field = |alias: &str, choices: Vec<String>| Field {
            name: format!("{READER_FIELD}{alias}"),
            label: format!("Reader of {alias}"),
            kind: Kind::Choice(choices),
            default: None,
        };
        let mut fields = vec![field(&aliases[0], vec![connected.clone()])];
        let mut texts = vec![connected];
        let mut taken: Vec<String> = Vec::new();
        for alias in &aliases[1..] {
            let name = format!("{READER_FIELD}{alias}");
            let remembered = values
                .get(&name)
                .or_else(|| self.remembered_reader(alias))
                .filter(|v| others.contains(v) && !taken.contains(v));
            let text = remembered
                .or_else(|| others.iter().find(|o| !taken.contains(o)))
                .cloned()
                .unwrap_or_default();
            taken.push(text.clone());
            fields.push(field(alias, others.clone()));
            texts.push(text);
        }
        Ok((fields, texts))
    }

    /// The reader chosen last for `alias` of the open script, in this session or an earlier one.
    pub(super) fn chosen_reader(&self, alias: &str) -> Option<&String> {
        self.js
            .as_ref()?
            .values
            .get(&format!("{READER_FIELD}{alias}"))
            .or_else(|| self.remembered_reader(alias))
    }

    /// The reader chosen for `alias` of the open script in an earlier session.
    fn remembered_reader(&self, alias: &str) -> Option<&String> {
        let path = &self.js.as_ref()?.path;
        self.settings
            .script_readers
            .iter()
            .find(|(p, a, _)| p == path && a == alias)
            .map(|(_, _, r)| r)
    }

    /// Remembers the readers chosen for the open script's aliases, in the settings.
    fn remember_readers(&mut self, chosen: &[(String, String)]) {
        let Some(path) = self.js.as_ref().map(|j| j.path.clone()) else {
            return;
        };
        let before = self.settings.script_readers.clone();
        self.settings.remember_readers(&path, chosen);
        if self.settings.script_readers != before {
            self.keep_settings("The choice of readers");
        }
    }

    /// Connects the readers of the script's aliases after the first, as chosen in the form.
    fn js_readers(
        &mut self,
        r: &mut JsRun,
        aliases: Vec<String>,
        reply: Sender<Result<(), String>>,
    ) {
        let names = r.chosen.clone();
        if names.len() + 1 != aliases.len() {
            let _ = reply.send(Err("the script's readers weren't chosen".into()));
            return;
        }
        r.aliases = aliases.clone();
        r.waiting = true;
        self.worker.call(
            move |d| {
                let Devices {
                    system,
                    card,
                    readers,
                    ..
                } = d;
                let system = system.as_mut().ok_or(card::NO_CONNECTION)?;
                let rd = readers.as_mut().ok_or(NO_RUN)?;
                rd.connect(system.as_mut(), &aliases, &names)?;
                let text = rd.connected_text(card);
                let atrs = extra_atrs(rd);
                Ok((text, atrs))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok((text, atrs)) => {
                        app.js_note(&text);
                        app.transcript.note_other_readers(text, atrs);
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => drop(reply.send(Err(e))),
                }
                if let Some(r) = app.js_run.as_mut() {
                    r.waiting = false;
                }
            },
        );
    }

    /// A line of the run's report, written to the log too.
    fn js_note(&mut self, text: &str) {
        if let Some(mut r) = self.js_run.take() {
            self.with_session(&mut r, |s, log| s.note(Note::Info, text, log));
            self.js_run = Some(r);
        }
    }

    /// Connects a reader of the script again (`reconnect()`).
    fn js_reconnect(
        &mut self,
        r: &mut JsRun,
        alias: Option<String>,
        how: Reconnect,
        reply: Sender<Result<ReaderInfo, String>>,
    ) {
        let first = r.is_first(alias.as_deref());
        r.waiting = true;
        self.worker.call(
            move |d| {
                let Devices {
                    system,
                    card,
                    readers,
                    ..
                } = d;
                let system = system.as_mut().ok_or(card::NO_CONNECTION)?;
                let rd = readers.as_mut().ok_or(NO_RUN)?;
                let info = rd.reconnect(system.as_mut(), card, alias.as_deref(), how)?;
                let protocol = card
                    .as_ref()
                    .and_then(|c| c.status().ok())
                    .and_then(|s| s.protocol)
                    .map(|p| format!("{p:?}"))
                    .unwrap_or_else(|| "undefined".into());
                Ok((info, rd.label(alias.as_deref()), rd.first.clone(), protocol))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok((info, label, conn, protocol)) => {
                        let text = readers::reconnected_text(&label, how.disposition, &info);
                        app.js_note(&text);
                        let reset = how.disposition != Disp::Leave;
                        if first {
                            app.card_open = true;
                            app.card_removed = false;
                            app.card_info = Some(super::CardInfo {
                                share: conn.share,
                                proto: conn.proto,
                                protocol,
                                atr: info.atr.clone(),
                            });
                            if reset {
                                app.transcript
                                    .note_connected(text, &info.name, info.atr.clone());
                            } else {
                                app.transcript.note(Level::Info, text);
                            }
                        } else if reset {
                            app.transcript.note_other_readers(
                                text,
                                vec![(info.name.clone(), info.atr.clone())],
                            );
                        } else {
                            app.transcript.note(Level::Info, text);
                        }
                        let _ = reply.send(Ok(info));
                    }
                    Err(e) => drop(reply.send(Err(e))),
                }
                if let Some(r) = app.js_run.as_mut() {
                    r.waiting = false;
                }
            },
        );
    }

    /// Disconnects a reader of the script (`disconnect()`).
    fn js_disconnect(
        &mut self,
        r: &mut JsRun,
        alias: Option<String>,
        disposition: Disp,
        reply: Sender<Result<(), String>>,
    ) {
        let first = r.is_first(alias.as_deref());
        r.waiting = true;
        self.worker.call(
            move |d| {
                let Devices { card, readers, .. } = d;
                let rd = readers.as_mut().ok_or(NO_RUN)?;
                rd.disconnect(card, alias.as_deref(), disposition)?;
                Ok(rd.label(alias.as_deref()))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok(label) => {
                        let text = readers::disconnected_text(&label, disposition);
                        app.js_note(&text);
                        app.transcript.note(Level::Info, text);
                        if first {
                            app.card_open = false;
                            app.card_info = None;
                        }
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => drop(reply.send(Err(e))),
                }
                if let Some(r) = app.js_run.as_mut() {
                    r.waiting = false;
                }
            },
        );
    }

    /// Sends a command of the script on the reader thread, to the reader of its alias.
    fn js_send(&mut self, r: &mut JsRun, cmd: Outgoing, reply: Sender<Result<Exchange, String>>) {
        let Some(mut session) = r.session.take() else {
            let _ = reply.send(Err("the run is over".into()));
            return;
        };
        r.waiting = true;
        self.worker.call(
            move |d| {
                let mut lines: Vec<String> = Vec::new();
                let alias = cmd.reader.as_deref();
                let Devices { card, readers, .. } = d;
                let sent = match readers.as_mut() {
                    Some(rd) => rd
                        .name(alias)
                        .and_then(|name| Ok((rd.link(card, alias)?, name))),
                    None => Ok((card.as_deref_mut().map(|c| c as _), String::new())),
                };
                let sent = sent.map(|(link, name)| {
                    let (ex, done) = session.send(&cmd, link, &mut |l| lines.push(l.to_string()));
                    (ex, done, name)
                });
                (session, sent, lines, cmd)
            },
            move |app: &mut ApduStudio, answer| {
                let Some(r) = app.js_run.as_mut() else {
                    return;
                };
                r.waiting = false;
                match answer {
                    Ok((session, Err(e), _, _)) => {
                        r.session = Some(session);
                        let _ = reply.send(Err(e));
                    }
                    Ok((session, Ok((ex, done, name)), lines, cmd)) => {
                        app.write_log_lines(&lines);
                        let id = app.record_js(&done);
                        if let Some(p) = cmd.plain {
                            app.transcript.set_plain(id, p);
                        }
                        if let Some(alias) = cmd.reader {
                            app.transcript.set_via(
                                id,
                                Via {
                                    alias,
                                    reader: name,
                                },
                            );
                        }
                        if let Some(r) = app.js_run.as_mut() {
                            r.session = Some(session);
                            r.ids.push(id);
                        }
                        let _ = reply.send(Ok(ex));
                    }
                    Err(e) => {
                        // The run's accounts were lost with the reader thread's job.
                        r.handle.stop();
                        let _ = reply.send(Err(e.to_string()));
                    }
                }
            },
        );
    }

    /// Shows a command the script sent in the exchanges; returns its id there.
    fn record_js(&mut self, done: &Done) -> u64 {
        match &done.outcome {
            Outcome::Skipped(why) => {
                self.transcript.note(
                    Level::Warning,
                    format!("Command {} skipped: {why}", done.index + 1),
                );
                // No exchange to judge again.
                u64::MAX
            }
            Outcome::Sent {
                target,
                apdu,
                reply,
                mismatch,
                legs,
                ..
            } => {
                let channel = match target {
                    Target::Card => Channel::Card,
                    Target::Reader => Channel::Escape,
                };
                let verdict = match mismatch {
                    Some(m) => Verdict::Failed(m.clone()),
                    None => Verdict::Unchecked,
                };
                if legs.is_empty() {
                    let (answer, took) = match reply {
                        Ok((a, d)) => (Ok(a.clone()), Some(*d)),
                        Err(e) => (Err(e.clone()), None),
                    };
                    self.transcript
                        .exchange(channel, apdu.clone(), answer, took, verdict)
                } else {
                    let whole = reply.as_ref().ok().map(|(a, _)| a.clone());
                    let err = reply.as_ref().err().cloned();
                    self.show_legs(legs, err, verdict, whole.as_deref(), done.index + 1);
                    self.transcript.last_exchange_id().unwrap_or(u64::MAX)
                }
            }
        }
    }

    /// The run's readers other than the connected card's are disconnected, the cards left as
    /// they are.
    pub(super) fn close_run_readers(&mut self) {
        self.worker.call_quiet(
            |d| {
                d.readers
                    .take()
                    .map(|mut rd| rd.close(Disp::Leave))
                    .unwrap_or_default()
            },
            |app: &mut ApduStudio, failed| {
                for f in failed.unwrap_or_default() {
                    app.transcript
                        .note(Level::Warning, format!("Disconnect failed: {f}"));
                }
            },
        );
    }

    /// The script ended: its report's end, and why it stopped.
    fn finish_js(&mut self, mut r: JsRun, end: End) {
        self.dialogs.retain(|d| !d.is_script_question());
        self.close_run_readers();
        let summary = self.with_session(&mut r, |s, log| s.finish(&end, log));
        if let Some(js) = self.js.as_mut() {
            js.progress = None;
            if let End::Failed { at, .. } = &end {
                js.failure = at.clone();
            }
        }
        let status = match &end {
            End::Failed { message, stack, .. } => {
                let text = if stack.is_empty() {
                    message.clone()
                } else {
                    format!("{message}\n{stack}")
                };
                self.transcript.note(Level::Error, text);
                format!("Run stopped: {message}")
            }
            End::NotStarted(why) => format!("Not run: {why}"),
            End::Stopped => crate::runner::STOPPED_BY_USER.to_string(),
            End::Done => String::new(),
        };
        match summary {
            Some(summary) => {
                let status = if status.is_empty() {
                    Run::finished_status(&summary)
                } else {
                    status
                };
                self.finish_run(status, summary);
            }
            None => {
                self.running = false;
                self.stop_requested = false;
                self.alert("The run was lost with the reader thread's job: run it again.");
            }
        }
    }

    /// A form's answer: the script's parameters, or the answer to its question.
    pub(super) fn form_answered(
        &mut self,
        fields: Vec<Field>,
        texts: Vec<String>,
        reply: FormReply,
        ok: bool,
    ) {
        if let Some(r) = self.js_run.as_mut() {
            r.waiting = false;
        }
        if !ok {
            match reply {
                FormReply::Params(tx) => drop(tx.send(Err("the parameters were cancelled".into()))),
                // A question cancelled stops the run.
                FormReply::Ask(_) | FormReply::Form(_) => self.stop_requested = true,
            }
            return;
        }
        let mut values = Vec::new();
        let mut chosen = Vec::new();
        for (f, t) in fields.iter().zip(&texts) {
            if let Some(js) = self.js.as_mut() {
                js.values.insert(f.name.clone(), t.clone());
            }
            if let Some(alias) = f.name.strip_prefix(READER_FIELD) {
                chosen.push((alias.to_string(), t.clone()));
                continue;
            }
            match f.parse(t) {
                Ok(v) => values.push(v),
                Err(e) => values.push(Value::Text(e)),
            }
        }
        if !chosen.is_empty() {
            // The first is the connected card: nothing to remember.
            self.remember_readers(&chosen[1..]);
            if let Some(r) = self.js_run.as_mut() {
                r.chosen = chosen.into_iter().skip(1).map(|(_, t)| t).collect();
            }
        }
        match reply {
            FormReply::Params(tx) | FormReply::Form(tx) => drop(tx.send(Ok(values))),
            FormReply::Ask(tx) => {
                drop(tx.send(values.pop().ok_or_else(|| "no answer".to_string())))
            }
        }
    }

    /// The person's answer to a script reading or writing outside its folders.
    pub(super) fn allow_answered(
        &mut self,
        write: bool,
        path: PathBuf,
        reply: Sender<bool>,
        ok: bool,
    ) {
        if let Some(r) = self.js_run.as_mut() {
            r.waiting = false;
        }
        if ok {
            if let Some(js) = self.js.as_mut() {
                js.granted.push((write, path));
            }
        }
        let _ = reply.send(ok);
    }

    /// Opens the script in the developer's editor, at the place its last run stopped.
    pub(super) fn open_in_editor(&mut self) {
        let Some(js) = self.js.as_ref() else {
            return;
        };
        let (file, place) = match &js.failure {
            Some(l) => (l.file.clone(), Some((l.line, l.column))),
            None => (js.path.clone(), None),
        };
        let editor = &js.editor.editor;
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match editor.open(&file, place) {
            Ok(()) => self.status = format!("Opened {name} in {}.", editor.name),
            Err(e) => {
                let e = format!("Can't open {} in {}: {e}", file.display(), editor.name);
                self.message(e);
            }
        }
    }

    /// Chooses the program scripts open in, kept in the settings.
    pub(super) fn choose_editor(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("The program scripts open in");
        if cfg!(windows) {
            dlg = dlg
                .add_filter("Programs (*.exe, *.cmd, *.bat)", &["exe", "cmd", "bat"])
                .add_filter("All files", &["*"]);
        }
        let start = match self.settings.editor.as_ref().and_then(|p| p.parent()) {
            Some(dir) if dir.is_dir() => Some(dir.to_path_buf()),
            _ if cfg!(windows) => std::env::var_os("ProgramFiles").map(PathBuf::from),
            _ if cfg!(target_os = "macos") => Some(PathBuf::from("/Applications")),
            _ => None,
        };
        if let Some(dir) = start {
            dlg = dlg.set_directory(dir);
        }
        let Some(path) = dlg.pick_file() else { return };
        self.settings.editor = Some(path);
        self.keep_settings("The editor");
        self.find_editor();
    }

    /// Goes back to the default editor.
    pub(super) fn default_editor(&mut self) {
        self.settings.editor = None;
        self.keep_settings("The editor");
        self.find_editor();
    }

    fn find_editor(&mut self) {
        let found = editor::find(self.settings.editor.as_deref());
        self.status = format!("Scripts open in {}.", found.editor.name);
        if let Some(js) = self.js.as_mut() {
            js.editor = found;
        }
    }

    /// Adds a library folder, kept in the settings.
    pub(super) fn add_library(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("A folder of JavaScript libraries");
        if let Some(dir) = self.js.as_ref().and_then(|j| j.path.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(dir) = dlg.pick_folder() else { return };
        if !self.settings.libraries.contains(&dir) {
            self.settings.libraries.push(dir);
            self.keep_settings("The library folders");
        }
        if let Some(path) = self.js.as_ref().map(|j| j.path.clone()) {
            self.open_js(path);
        }
    }

    /// Forgets the library folders.
    pub(super) fn clear_libraries(&mut self) {
        self.settings.libraries.clear();
        self.keep_settings("The library folders");
        if let Some(path) = self.js.as_ref().map(|j| j.path.clone()) {
            self.open_js(path);
        }
    }
}
