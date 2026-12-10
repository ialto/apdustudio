// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A JavaScript run's accounts, the same for the window and the terminal: its commands are
//! judged, counted and reported by `runner`, as a `.apdu` script's are, and its steps,
//! messages, checks and files are added to the report.

use std::time::Duration;

use super::host::{End, Exchange, Failure, Note};
use crate::reader::CardLink;
use crate::runner::{Done, Outcome, Run, Settings, Step, Summary, STOPPED_BY_USER};
use crate::scenario::{Command, Target};

/// Bytes in hex, a space between them.
pub fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The run of one JavaScript script.
pub struct Session {
    run: Run,
    settings: Settings,
    /// This iteration's exchanges, by number from 1.
    dones: Vec<Done>,
    /// The description of the next command (`step()`).
    step: Option<String>,
    /// The exchange whose lines end the report, if no line followed them.
    latest: Option<usize>,
    summary: Option<Summary>,
}

impl Session {
    /// Starts the run of `file`; returns it with the report's first lines.
    pub fn start(file: &str, iterations: u32, settings: Settings) -> (Session, String) {
        let (mut run, first) = Run::start(file, iterations);
        run.set_status_patterns();
        let s = Session {
            run,
            settings,
            dones: Vec::new(),
            step: None,
            latest: None,
            summary: None,
        };
        (s, first)
    }

    pub fn report(&self) -> &str {
        self.run.report()
    }

    /// Sends a command, judges, counts and reports it. Returns what the script sees, and what
    /// the window shows.
    pub fn send(
        &mut self,
        target: Target,
        apdu: &[u8],
        expected: Option<&str>,
        follow_up: Option<bool>,
        link: Option<&mut dyn CardLink>,
        log: &mut dyn FnMut(&str),
    ) -> (Exchange, Done) {
        let idx = self.dones.len();
        let cmd = Command {
            target,
            text: hex(apdu),
            description: self.step.take().unwrap_or_default(),
            expected: expected.map(str::to_string),
            incomplete: false,
        };
        let mut settings = self.settings;
        if let Some(f) = follow_up {
            settings.follow_up = f;
        }
        // A JavaScript script decides what follows a failed VERIFY: the stop isn't kept.
        let (done, _) = self.run.command(idx, &cmd, link, settings, log);
        self.latest = Some(idx);
        self.dones.push(done.clone());
        let exchange = match &done.outcome {
            Outcome::Sent {
                reply, mismatch, ..
            } => Exchange {
                number: idx as u32 + 1,
                reply: reply
                    .as_ref()
                    .map(|(r, _)| r.clone())
                    .map_err(|e| e.clone()),
                took: reply.as_ref().map(|(_, d)| *d).unwrap_or(Duration::ZERO),
                mismatch: if expected.is_some() {
                    mismatch.clone()
                } else {
                    None
                },
            },
            Outcome::Skipped(why) => Exchange {
                number: idx as u32 + 1,
                reply: Err(why.clone()),
                took: Duration::ZERO,
                mismatch: None,
            },
        };
        (exchange, done)
    }

    /// Gives exchange `number` its expected answer after the fact. Returns why the answer
    /// isn't the expected one, and the exchange as it now stands.
    pub fn amend(
        &mut self,
        number: u32,
        expected: &str,
        log: &mut dyn FnMut(&str),
    ) -> Result<(Option<String>, Done), String> {
        let idx = (number as usize)
            .checked_sub(1)
            .filter(|i| *i < self.dones.len())
            .ok_or_else(|| format!("exchange {number} isn't one of this iteration's"))?;
        let latest = self.latest == Some(idx);
        let mut done = self.dones[idx].clone();
        let why = self.run.amend(&mut done, expected, latest, log);
        self.dones[idx] = done.clone();
        Ok((why, done))
    }

    pub fn step(&mut self, text: &str) {
        self.step = Some(text.trim().to_string());
    }

    pub fn note(&mut self, note: Note, text: &str, log: &mut dyn FnMut(&str)) {
        self.latest = None;
        self.run.note(note.label(), text, log);
    }

    pub fn check(&mut self, passed: bool, text: &str, log: &mut dyn FnMut(&str)) {
        self.latest = None;
        self.run.check(passed, text, log);
    }

    /// The script's function returned. Returns whether another iteration follows, and the
    /// status to show.
    pub fn iteration_done(&mut self, log: &mut dyn FnMut(&str)) -> (bool, String) {
        self.dones.clear();
        self.step = None;
        self.latest = None;
        match self.run.end_iteration(self.settings, log) {
            Step::Iteration { status } => (true, status),
            Step::Finished {
                status, summary, ..
            } => {
                self.summary = Some(summary);
                (false, status)
            }
            Step::Command { status, .. } => (true, status),
        }
    }

    /// Ends the run as the script ended: the report's closing lines, and the totals.
    pub fn finish(&mut self, end: &End, log: &mut dyn FnMut(&str)) -> Summary {
        if let Some(s) = self.summary.take() {
            return s;
        }
        let why = match end {
            End::Done => String::new(),
            End::Stopped => STOPPED_BY_USER.to_string(),
            End::NotStarted(why) => format!("Not run: {why}"),
            End::Failed {
                failure,
                message,
                stack,
                ..
            } => {
                let head = match failure {
                    Failure::Check => "Stopped",
                    Failure::Script => "Stopped by an error of the script",
                };
                let mut s = format!("{head}: {message}");
                for line in stack.lines() {
                    s.push_str("\n    ");
                    s.push_str(line.trim());
                }
                s
            }
        };
        self.run.stop(&why, self.settings, log)
    }
}
