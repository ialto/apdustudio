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

use crate::app::dialogs::{Dialog, FormReply};
use crate::app::editor;
use crate::app::transcript::{Channel, Decoded, Level, Verdict, Via, SCRIPT};
use crate::app::ApduStudio;

mod run;
mod run_readers;
mod serve;
mod settings;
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

pub(super) use crate::scenario::is_js;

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
    /// The run is an entry of the console's, not a script's.
    pub(in crate::app) fn is_console(&self) -> bool {
        self.console.is_some()
    }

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
        self.remember_file(&path);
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
}
