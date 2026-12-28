// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Running the script: the runner's steps go to the reader thread one per frame; each command run
//! lands in the exchanges and in its row's result.

use super::actions::sw_text;
use super::transcript::{Channel, Level, Verdict};
use super::ApduStudio;
use crate::runner::{self, AtrCheck, Done, Mark, Outcome, Run, Step, Summary};
use crate::scenario::Target;
use std::sync::Arc;
use std::time::Instant;

impl ApduStudio {
    pub(super) fn start_run(&mut self) {
        if self.scenario.commands.is_empty() {
            self.message("The script has no command to run.");
            return;
        }
        if !self.need_card() || self.reader_busy() {
            return;
        }
        let exp = self
            .scenario
            .atr_expected
            .clone()
            .filter(|_| !self.opts.expert);
        // The connection as it is now, connected again if its card changed; then the card's
        // ATR against the script's atr: line.
        self.before_run(move |app, atr| {
            let Some(exp) = exp else {
                app.begin_run();
                return;
            };
            match runner::check_atr(&exp, atr) {
                AtrCheck::Matches => app.begin_run(),
                AtrCheck::Unreadable => app.alert(
                    "The card's ATR can't be read, so it can't be checked against the script's atr: line. Connect again.",
                ),
                AtrCheck::Differs => app.alert(
                    "This card's ATR isn't the one the script expects (its atr: line). Use the script written for this card, or start ApduStudio with --expert to skip the check.",
                ),
            }
        });
    }

    pub(super) fn begin_run(&mut self) {
        let iterations = self.repeat_count.trim().parse::<u32>().unwrap_or(1).max(1);
        let file = self
            .file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let (mut run, log_line) = Run::start(&file, iterations);
        run.sent_as(crate::reader::Origin::Script, self.transcript.numbers());
        self.log(&log_line);
        self.reset_row_results();
        let n = self.scenario.commands.len();
        self.transcript.note(
            Level::Info,
            format!(
                "Run: {n} command{}, {iterations} iteration{}",
                if n == 1 { "" } else { "s" },
                if iterations == 1 { "" } else { "s" }
            ),
        );
        self.run = Some(run);
        self.run_commands = self.scenario.commands.clone().into();
        self.running = true;
        self.stop_requested = false;
        self.status = "Running. Stop or Esc stops after the command on its way.".into();
    }

    pub(super) fn run_settings(&self) -> runner::Settings {
        runner::Settings {
            response_buffer: self.opts.response_buffer,
            no_time: self.opts.no_time,
            follow_up: self.settings.follow_up,
        }
    }

    /// Records one command the run sent (or skipped): its exchange and its row's result.
    fn record(&mut self, done: Done) {
        let number = done.exchange;
        match done.outcome {
            Outcome::Skipped(why) => {
                self.transcript.note_as(
                    number,
                    Level::Warning,
                    format!("Command {} skipped: {}", done.index + 1, why),
                );
                self.set_row_result(done.index, Mark::Failed, "skipped".into());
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
                let expects = self
                    .scenario
                    .commands
                    .get(done.index)
                    .is_some_and(|c| c.expected.is_some());
                let verdict = match (&reply, mismatch) {
                    (_, Some(m)) => Verdict::Failed(m),
                    (Ok(_), None) if expects => Verdict::Passed,
                    _ => Verdict::Unchecked,
                };
                let short = match &reply {
                    Ok((r, _)) => sw_text(r),
                    Err(_) => "error".into(),
                };
                if legs.is_empty() {
                    let (reply, took) = match reply {
                        Ok((r, d)) => (Ok(r), Some(d)),
                        Err(e) => (Err(e), None),
                    };
                    let id = self
                        .transcript
                        .exchange_as(number, channel, apdu, reply, took, verdict);
                    self.transcript.set_round_trip(id, round_trip);
                } else {
                    let whole = reply.as_ref().ok().map(|(r, _)| r.clone());
                    self.show_legs(
                        number,
                        &legs,
                        reply.err(),
                        verdict,
                        whole.as_deref(),
                        done.index + 1,
                    );
                }
                self.set_row_result(done.index, done.mark, short);
            }
        }
    }

    /// Shows the end of a run: the totals, and an alert after compare errors.
    pub(super) fn finish_run(&mut self, status: String, summary: Summary) {
        self.run = None;
        self.running = false;
        self.stop_requested = false;
        // The report's end: why it stopped, if it did, the result and the time.
        self.transcript
            .note(Level::Info, summary.closing.trim().to_string());
        if summary.compare_errors {
            let log = if self.log.is_some() {
                format!(" and in the log file {}", self.log_path.display())
            } else {
                String::new()
            };
            self.alert(format!(
                "Some answers weren't the expected ones: see the failed commands in the exchanges{log}."
            ));
        }
        // The counts stay in the status line, with what to do when the connection was lost.
        self.status = if summary.lost_connection() {
            format!("{status} Reconnect, then Run again.")
        } else {
            status
        };
    }

    /// Runs the scenario's next commands, as many as fit in the frame's share
    /// (`Options::run_share`); called each frame while running. `stop` (Escape, or the Stop
    /// button) ends the run, after the command on its way if any: given up half a second
    /// later if the reader doesn't answer it (`reader::stall`).
    pub(super) fn step_run(&mut self, stop: bool) {
        let end = Instant::now() + self.run_share(self.opts.run_share);
        self.step_run_once(stop);
        while self.running && !self.stop_requested {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if self.worker.busy() {
                // Its answer, applied now rather than at the next frame.
                match self.worker.wait(left) {
                    Some((then, answer)) => then(self, answer),
                    None => break,
                }
            } else {
                self.step_run_once(false);
            }
        }
    }

    /// Sends the scenario's next command to the reader thread.
    fn step_run_once(&mut self, stop: bool) {
        if !self.running {
            return;
        }
        if stop {
            self.stop_requested = true;
        }
        if self.stop_requested {
            // A command the reader doesn't answer is given up, not waited for.
            self.give_up_waiting("when the run was stopped");
        }
        if self.worker.busy() {
            return;
        }
        let Some(mut run) = self.run.take() else {
            return;
        };
        if self.stop_requested {
            let mut lines: Vec<String> = Vec::new();
            let settings = self.run_settings();
            let summary = run.stop(runner::STOPPED_BY_USER, settings, &mut |l| {
                lines.push(l.to_string())
            });
            self.write_log_lines(&lines);
            self.finish_run(Run::finished_status(&summary), summary);
            return;
        }
        let next = run.next_index();
        if next < self.scenario.commands.len() {
            self.set_index(next);
        }
        // A look at the reader between two commands, when one is due: a card taken out during
        // the run is told where it happened, not once the run is over. The reader thread takes
        // it before the command, and the window its answer.
        self.watch_reader();
        let commands = Arc::clone(&self.run_commands);
        let settings = self.run_settings();
        self.worker.call(
            move |d| {
                let mut lines: Vec<String> = Vec::new();
                let step = run.step(&commands, d.link(), settings, &mut |l| {
                    lines.push(l.to_string())
                });
                // The window writes the lines as they come (exchanges, log): a long run
                // doesn't keep its whole report.
                run.forget_report();
                (run, step, lines)
            },
            |app: &mut ApduStudio, r| {
                let (run, step, lines) = match r {
                    Ok(x) => x,
                    Err(e) => {
                        app.run = None;
                        app.running = false;
                        app.stop_requested = false;
                        app.reader_failed(&e);
                        app.transcript
                            .note(Level::Error, "The run stopped there.".to_string());
                        app.log("The run stopped there.\n");
                        return;
                    }
                };
                app.write_log_lines(&lines);
                match step {
                    Step::Command { done, status } => {
                        app.record(done);
                        app.status = status;
                        app.run = Some(run);
                    }
                    Step::Iteration { status } => {
                        app.transcript.note(Level::Info, status.clone());
                        app.status = status;
                        app.run = Some(run);
                    }
                    Step::Finished {
                        status,
                        summary,
                        last,
                    } => {
                        if let Some(done) = last {
                            app.record(done);
                        }
                        app.finish_run(status, summary);
                    }
                }
            },
        );
    }

    pub(super) fn write_log_lines(&mut self, lines: &[String]) {
        for l in lines {
            self.log(l);
        }
    }
}
