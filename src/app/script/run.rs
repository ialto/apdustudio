// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A JavaScript run: starting it, stepping it in the frame loop, and its end.

use super::*;

impl ApduStudio {
    /// Run (F5) with a JavaScript script open.
    pub(in crate::app) fn start_js_run(&mut self) {
        let Some(js) = self.js.as_mut() else {
            return;
        };
        if let Some(e) = &js.error {
            let e = e.clone();
            self.alert(format!("The script can't run: {e}"));
            return;
        }
        if !self.need_card() || self.reader_busy() {
            return;
        }
        // The connection as it is now, connected again if its card changed (`before_run`):
        // reader() gives the card there.
        self.before_run(|app, _| app.begin_js_run());
    }

    /// Starts the JavaScript run, the connection checked (`start_js_run`).
    fn begin_js_run(&mut self) {
        let Some(js) = self.js.as_mut() else {
            return;
        };
        js.steps.clear();
        js.progress = None;
        js.failure = None;
        let path = js.path.clone();
        let granted = js.granted.clone();
        let iterations = self.repeat_count.trim().parse::<u32>().unwrap_or(1).max(1);
        let (mut session, first) =
            Session::start(&path.display().to_string(), iterations, self.run_settings());
        session.sent_as(crate::reader::Origin::Script, self.transcript.numbers());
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
    pub(in crate::app) fn step_js(&mut self, stop: bool) {
        let end = Instant::now() + self.run_share(JS_SHARE);
        let Some(mut r) = self.js_run.take() else {
            return;
        };
        if stop || self.stop_requested {
            self.stop_requested = false;
            r.stopped = true;
            r.handle.stop();
            // A command the reader doesn't answer is given up, not waited for.
            self.give_up_waiting(if r.console.is_some() {
                "when the console's entry was stopped"
            } else {
                "when the run was stopped"
            });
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
    pub(super) fn with_session<T>(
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

    /// Shows a command the script sent in the exchanges; returns its id there.
    pub(super) fn record_js(&mut self, done: &Done) -> u64 {
        match &done.outcome {
            Outcome::Skipped(why) => {
                self.transcript.note_as(
                    done.exchange,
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
                round_trip,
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
                    let id = self.transcript.exchange_as(
                        done.exchange,
                        channel,
                        apdu.clone(),
                        answer,
                        took,
                        verdict,
                    );
                    self.transcript.set_round_trip(id, *round_trip);
                    id
                } else {
                    let whole = reply.as_ref().ok().map(|(a, _)| a.clone());
                    let err = reply.as_ref().err().cloned();
                    let index = done.index + 1;
                    self.show_legs(done.exchange, legs, err, verdict, whole.as_deref(), index);
                    self.transcript.last_exchange_id().unwrap_or(u64::MAX)
                }
            }
        }
    }

    /// The script ended: its report's end, and why it stopped.
    pub(super) fn finish_js(&mut self, mut r: JsRun, end: End) {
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
}
