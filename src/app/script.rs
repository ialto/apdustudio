// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! JavaScript scripts in the window. Opening one reads its description and parameters (the
//! Script panel shows them); Run starts it on a thread of its own and serves its requests in the
//! frame loop, as `step_run` serves a `.apdu` run: commands go to the reader thread, questions
//! open a dialog, messages and checks land in the exchanges. The script is edited in the
//! developer's editor, and read again when it is saved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use super::dialogs::{Dialog, FormReply};
use super::editor;
use super::transcript::{Channel, Decoded, Level, Verdict, SCRIPT};
use super::ApduStudio;
use crate::card;
use crate::js::engine::{self, Handle, Options};
use crate::js::host::{
    End, Exchange, Field, Kind, Location, Meta, Note, ReaderInfo, Request, Value, View,
};
use crate::js::session::Session;
use crate::runner::{Done, Outcome, Run};
use crate::scenario::{Scenario, Target};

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
    fn js_options(&self, granted: &[(bool, PathBuf)]) -> Options {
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
        });
        self.running = true;
        self.stop_requested = false;
        self.status =
            "Running. Stop or Esc stops it at once; a command on its way ends first.".into();
    }

    /// Serves the script's requests; called each frame while it runs. `stop` (Esc, or the
    /// Stop button) stops it at once.
    pub(super) fn step_js(&mut self, stop: bool) {
        let Some(mut r) = self.js_run.take() else {
            return;
        };
        if stop || self.stop_requested {
            self.stop_requested = false;
            r.handle.stop();
            // Its questions are dropped unanswered: the script stops there.
            let before = self.dialogs.len();
            self.dialogs.retain(|d| !d.is_script_question());
            if self.dialogs.len() < before {
                r.waiting = false;
            }
        }
        while !r.waiting {
            match r.handle.requests.try_recv() {
                Ok(Request::Finished(end)) => return self.finish_js(r, end),
                Ok(req) => self.serve_js(&mut r, req),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let end = End::NotStarted("the script's thread ended without a word".into());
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
                if let Some(js) = self.js.as_mut() {
                    js.meta = meta;
                }
                if fields.is_empty() {
                    let _ = reply.send(Ok(Vec::new()));
                    return;
                }
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let texts = fields.iter().map(|f| first_text(f, &values)).collect();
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
            Request::Send {
                target,
                apdu,
                expected,
                follow_up,
                plain,
                reply,
            } => self.js_send(r, target, apdu, expected, follow_up, plain, reply),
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
            Request::Reader { reply } => {
                let answer = match (&self.card_info, self.card_open) {
                    (Some(c), true) => Ok(ReaderInfo {
                        name: self.reader_name(),
                        atr: c.atr.clone(),
                    }),
                    _ => Err(card::NO_CONNECTION.to_string()),
                };
                let _ = reply.send(answer);
            }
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
            Request::Finished(_) => {}
        }
    }

    /// Sends a command of the script on the reader thread.
    #[allow(clippy::too_many_arguments)]
    fn js_send(
        &mut self,
        r: &mut JsRun,
        target: Target,
        apdu: Vec<u8>,
        expected: Option<String>,
        follow_up: Option<bool>,
        plain: Option<Vec<u8>>,
        reply: Sender<Result<Exchange, String>>,
    ) {
        let Some(mut session) = r.session.take() else {
            let _ = reply.send(Err("the run is over".into()));
            return;
        };
        r.waiting = true;
        self.worker.call(
            move |d| {
                let mut lines: Vec<String> = Vec::new();
                let (ex, done) = session.send(
                    target,
                    &apdu,
                    expected.as_deref(),
                    follow_up,
                    plain.as_deref(),
                    d.link(),
                    &mut |l| lines.push(l.to_string()),
                );
                (session, ex, done, lines, plain)
            },
            move |app: &mut ApduStudio, answer| {
                let Some(r) = app.js_run.as_mut() else {
                    return;
                };
                r.waiting = false;
                match answer {
                    Ok((session, ex, done, lines, plain)) => {
                        app.write_log_lines(&lines);
                        let id = app.record_js(&done);
                        if let Some(p) = plain {
                            app.transcript.set_plain(id, p);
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

    /// The script ended: its report's end, and why it stopped.
    fn finish_js(&mut self, mut r: JsRun, end: End) {
        self.dialogs.retain(|d| !d.is_script_question());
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
        for (f, t) in fields.iter().zip(&texts) {
            if let Some(js) = self.js.as_mut() {
                js.values.insert(f.name.clone(), t.clone());
            }
            match f.parse(t) {
                Ok(v) => values.push(v),
                Err(e) => values.push(Value::Text(e)),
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
