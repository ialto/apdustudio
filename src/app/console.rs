// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The JavaScript console: the command line in its JS mode. Each entry is evaluated in an
//! engine that lasts for the window's session, its variables kept, and runs as a short run:
//! its commands go to the connected card and show in the exchanges, its questions open
//! dialogs, Esc stops it. The entry, its value and its `console` lines show in the exchanges
//! too, between the commands they explain.

use std::path::PathBuf;

use super::script::JsRun;
use super::transcript::Level;
use super::ApduStudio;
use crate::js::engine::{self, Console};
use crate::js::host::End;
use crate::js::readers::{Conn, Readers};
use crate::js::session::Session;

/// Entries remembered by the console.
const MAX_HISTORY: usize = 200;

/// The console's state.
#[derive(Default)]
pub(super) struct JsConsole {
    /// The command line evaluates JavaScript rather than sending an APDU.
    pub(super) on: bool,
    pub(super) text: String,
    history: Vec<String>,
    /// Where ↑/↓ are in the history (None: the entry being typed).
    pos: Option<usize>,
    /// The engine, between entries; away in the run while one is evaluated.
    engine: Option<Console>,
    /// The library folders the engine started with: other ones start a new engine.
    libs: Vec<PathBuf>,
    /// The line evaluated an entry: it takes the focus back when the entry ends (Esc, which
    /// stops it, takes the focus from text fields).
    pub(super) refocus: bool,
}

impl ApduStudio {
    /// The folder the console's relative paths and imports start from: the open file's, else
    /// the one ApduStudio was started from, or the home folder when that is `/`
    /// (`settings::start_folder`).
    fn console_folder(&self) -> PathBuf {
        self.file
            .as_ref()
            .and_then(|f| f.parent())
            .filter(|d| !d.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(crate::settings::start_folder)
    }

    /// Evaluates the console's entry (Enter).
    pub(super) fn eval_console(&mut self) {
        let code = self.console.text.trim().to_string();
        if code.is_empty() || self.running {
            return;
        }
        if self.console.history.last() != Some(&code) {
            self.console.history.push(code.clone());
            if self.console.history.len() > MAX_HISTORY {
                self.console.history.remove(0);
            }
        }
        self.console.pos = None;
        self.console.text.clear();
        let libs = self.settings.libraries.clone();
        if self.console.libs != libs {
            self.console.engine = None;
        }
        let mut engine = match self.console.engine.take() {
            Some(c) => c,
            None => {
                self.console.libs = libs;
                engine::console(&self.console_folder(), self.js_options(&[]))
            }
        };
        // An engine that ended on its own (out of memory) gives way to a new one.
        if !engine.eval(&code) {
            engine = engine::console(&self.console_folder(), self.js_options(&[]));
            engine.eval(&code);
        }
        self.transcript.note(Level::Console, code.clone());
        self.log(&format!("js> {}\n", code.replace('\n', "\n    ")));
        // A run of its own, so that its commands are judged, numbered and logged as a
        // script's; the connected card is its reader.
        let (mut session, _) = Session::start("console", 1, self.run_settings());
        // Typed by the person: a phone says so.
        session.sent_as(crate::reader::Origin::Person, self.transcript.numbers());
        let first = Conn {
            name: self.reader_name(),
            share: self.card_info.as_ref().map_or(self.share, |c| c.share),
            proto: self.card_info.as_ref().map_or(self.proto, |c| c.proto),
        };
        self.worker.call_quiet(
            move |d| d.readers = Some(Readers::new(first)),
            |_: &mut ApduStudio, _| {},
        );
        self.js_run = Some(JsRun::console(engine, session));
        self.running = true;
        self.stop_requested = false;
        self.status = "JavaScript running. Esc stops it.".into();
    }

    /// The entry ended: its value or its error in the exchanges, and the engine kept for the
    /// next one. `Err`: the engine itself ended.
    pub(super) fn finish_console(
        &mut self,
        r: JsRun,
        value: Result<Result<Option<String>, String>, End>,
    ) {
        self.dialogs.retain(|d| !d.is_script_question());
        self.close_run_readers();
        let (engine, stopped) = r.into_console();
        // An engine that ended isn't kept: the next entry starts a new one.
        let engine = engine.filter(|_| value.is_ok());
        match value {
            Ok(Ok(Some(text))) => {
                self.transcript.note(Level::Info, format!("← {text}"));
                self.log(&format!("← {text}\n"));
            }
            Ok(Ok(None)) => {}
            Ok(Err(_)) if stopped => self.transcript.note(Level::Warning, "Stopped"),
            Ok(Err(e)) => {
                self.transcript.note(Level::Error, e.clone());
                self.log(&format!("{e}\n"));
            }
            Err(end) => {
                let why = match end {
                    End::NotStarted(w) => w,
                    End::Failed { message, .. } => message,
                    End::Done | End::Stopped => "it ended".into(),
                };
                self.transcript.note(
                    Level::Error,
                    format!(
                        "The console's engine stopped: {why}. The next entry starts a new one."
                    ),
                );
            }
        }
        if let Some(e) = engine {
            self.console.engine = Some(e);
        }
        self.running = false;
        self.stop_requested = false;
        self.status = if stopped {
            crate::runner::STOPPED_BY_USER.to_string()
        } else {
            String::new()
        };
    }

    /// A new engine for the next entry: the variables are forgotten.
    pub(super) fn reset_console(&mut self) {
        if self.running {
            return;
        }
        self.console.engine = None;
        self.transcript.note(
            Level::Info,
            "A new JavaScript console: the variables of the earlier entries are forgotten.",
        );
    }

    pub(super) fn console_history_back(&mut self) {
        let c = &mut self.console;
        if c.history.is_empty() {
            return;
        }
        let i = match c.pos {
            None => c.history.len() - 1,
            Some(i) => i.saturating_sub(1),
        };
        c.text = c.history[i].clone();
        c.pos = Some(i);
    }

    pub(super) fn console_history_forward(&mut self) {
        let c = &mut self.console;
        match c.pos {
            Some(i) if i + 1 < c.history.len() => {
                c.text = c.history[i + 1].clone();
                c.pos = Some(i + 1);
            }
            Some(_) => {
                c.text.clear();
                c.pos = None;
            }
            None => {}
        }
    }
}
