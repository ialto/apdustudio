// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Running a script: plays its commands, one per step, to the card (SCardTransmit) or the
//! reader (a CCID escape command), and keeps the counts and the report. The report is written
//! to the log as it grows, so a run's log reads like its report. Nothing here knows about the
//! window: it gets the card link, writes through a callback and says what happened.
//!
//! ```text
//! Run of demo.apdu, 1 iteration
//!
//! Iteration 1 of 1
//! [2] Read record 1, SFI 1
//!     card    00 B2 01 0C 00
//!     answer  6A 83  (3 ms)
//!     expect  90 00
//!     failed  byte 1 is 6A, expected 90 (SW 6A83: Record not found)
//!
//! Result: 6 commands, 4 passed, 1 warning, 1 failed
//! Time: 164 ms in all, 164 ms per iteration
//! ```

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::card;
use crate::iso;
use crate::reader::{CardLink, Clearance, Origin, Sender};
use crate::scenario::{self, Command, HexError, Target};

/// A duration as reports show it: "12 ms", or "1.234 s" from a second on.
pub fn time_taken(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{}.{:03} s", ms / 1000, ms % 1000)
    }
}

/// Why a run stopped before its end, when the person stopped it.
pub const STOPPED_BY_USER: &str = "Stopped: Stop or Esc was pressed.";
const STOPPED_BY_VERIFY: &str =
    "Stopped: a VERIFY failed. It isn't sent again, so the run uses no more of the PIN's tries.";

/// Why a run stopped on an answer that counts tries: 63Cx (x tries left) or 6983 (blocked).
fn stopped_by_counter(sw: &str) -> String {
    format!(
        "Stopped: the card answered {sw}, which counts a failed try. The command isn't sent \
         again, so the run can't block what it counts."
    )
}

/// Why a run stopped at a command whose connection ended (`ExchangeError::ended`): each
/// command after it would fail at once, as PC/SC answers until the connection is made again.
fn stopped_by_loss(e: crate::reader::Error) -> String {
    format!(
        "Stopped: the connection to the card was lost ({}), and each command that follows would \
         fail at once. Connect again, then run the script again.",
        card::error_code(e)
    )
}

/// Why a `.apdu` run stops by itself, at the command that says so (`Run::command`).
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// A VERIFY failed.
    Verify,
    /// An unexpected answer counted a try: its status word ("63 C1").
    Counter(String),
    /// An error ended the connection.
    Lost(crate::reader::Error),
}

impl Stop {
    /// The report's line for it.
    fn text(&self) -> String {
        match self {
            Stop::Verify => STOPPED_BY_VERIFY.to_string(),
            Stop::Counter(sw) => stopped_by_counter(sw),
            Stop::Lost(e) => stopped_by_loss(*e),
        }
    }
}
/// Why a command holding a placeholder isn't sent.
pub const PLACEHOLDER: &str = "it holds a placeholder (<...>): fill it in first";

/// What the run needs from the program's settings.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub response_buffer: usize,
    /// `--no-times`: no durations in the report and the log.
    pub no_time: bool,
    /// Send GET RESPONSE after 61xx and the command again after 6Cxx (`card::transmit_following`).
    pub follow_up: bool,
}

/// Whether the card in the reader is the one the script was written for.
#[derive(Debug, PartialEq, Eq)]
pub enum AtrCheck {
    Matches,
    /// The card's ATR could not be read.
    Unreadable,
    Differs,
}

/// Compares the card's ATR (from SCardStatus) with the one the script expects (`atr:`, with
/// `?` and a final `*` as in an expected answer).
pub fn check_atr(expected: &str, atr: Option<Vec<u8>>) -> AtrCheck {
    let Some(a) = atr else {
        return AtrCheck::Unreadable;
    };
    if scenario::compare(expected.trim(), &a).is_some() {
        AtrCheck::Differs
    } else {
        AtrCheck::Matches
    }
}

/// What happened to one command.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Not sent: it holds a placeholder, or isn't hex. The text says why.
    Skipped(String),
    /// Sent to the card (SCardTransmit) or the reader (CCID escape).
    Sent {
        target: Target,
        /// The alias of the reader it went to, in a script with several readers.
        reader: Option<String>,
        apdu: Vec<u8>,
        /// The answer and how long the card took, or why there is none. Through a reader that
        /// measures the card's time (a phone), its measure, without the network (`card::Timed`).
        reply: Result<(Vec<u8>, Duration), String>,
        /// Through a reader that measures the card's time, the round trip, the network
        /// included; None through a PC/SC reader.
        round_trip: Option<Duration>,
        /// Why the answer isn't the expected one; with none expected, why it isn't a success
        /// (an error status word, `iso::sw_problem`).
        mismatch: Option<String>,
        /// Every command sent, when GET RESPONSE or a new Le followed the first (else empty):
        /// `reply` is then the whole answer put together.
        legs: Vec<card::Leg>,
    },
}

/// How a command counts in a run.
///
/// With an expected answer, the comparison decides: passed or failed. Without one, a card's
/// status word does, by its ISO/IEC 7816-4 category (`iso::sw_level`): normal processing passes,
/// an execution or checking error (64xx to 6Fxx) fails, and a warning (62xx, 63xx) or a status
/// word outside ISO/IEC 7816-4 is a warning, which doesn't fail the run. A reader's answer to an
/// escape command has no status word: with nothing expected, an answer passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Passed,
    Warning,
    Failed,
}

impl Mark {
    /// As JSON writes it: "passed", "warning", "failed".
    pub fn word(self) -> &'static str {
        match self {
            Mark::Passed => "passed",
            Mark::Warning => "warning",
            Mark::Failed => "failed",
        }
    }
}

/// How an answer counts when nothing was expected (see `Mark`): None when it passes, else the
/// mark and why.
pub fn unexpected(target: Target, resp: &[u8]) -> Option<(Mark, String)> {
    if target != Target::Card {
        return None;
    }
    let problem = iso::sw_problem(resp)?;
    let mark = if iso::level_of(resp) == Some(iso::SwLevel::Error) {
        Mark::Failed
    } else {
        Mark::Warning
    };
    Some((mark, problem))
}

/// A duration in milliseconds, to the microsecond, as JSON writes it.
pub fn millis(d: Duration) -> f64 {
    (d.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

/// An exchange as JSON gives it, in `--json`'s lines and in the agents' `exchanges` tool:
/// every field, `null` when it has no value.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExchangeRecord {
    /// "card", or "reader" for a CCID escape command.
    pub target: Option<String>,
    /// The alias of its reader, in a script with several (meta.readers).
    pub reader: Option<String>,
    pub command: Option<String>,
    /// The clear command it wraps (secure messaging), as the script gave it.
    pub plain: Option<String>,
    pub response: Option<String>,
    /// A card's status word ("9000").
    pub sw: Option<String>,
    /// How long the card took: through a phone, the phone's measure, without the network.
    pub ms: Option<f64>,
    /// Through a phone, the round trip, the network included; absent through a PC/SC reader,
    /// whose `ms` is the whole time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_trip_ms: Option<f64>,
    /// Why there is no answer.
    pub error: Option<String>,
    pub expected: Option<String>,
    /// "passed", "warning", "failed" (`Mark`).
    pub verdict: Option<String>,
    /// Why it failed or warns.
    pub problem: Option<String>,
}

impl ExchangeRecord {
    /// What `done` did. `written`: the command as the script writes it, for one that wasn't
    /// sent (it holds a placeholder).
    pub fn of(
        done: &Done,
        expected: Option<&str>,
        plain: Option<&[u8]>,
        written: Option<(Target, &str)>,
    ) -> ExchangeRecord {
        let mut r = ExchangeRecord {
            plain: plain.map(scenario::hex_spaced),
            expected: expected.map(str::to_string),
            ..ExchangeRecord::default()
        };
        match &done.outcome {
            Outcome::Skipped(why) => {
                if let Some((t, text)) = written {
                    r.target = Some(t.keyword().into());
                    r.command = Some(text.trim().into());
                }
                r.verdict = Some(Mark::Failed.word().into());
                r.problem = Some(why.clone());
            }
            Outcome::Sent {
                target,
                reader,
                apdu,
                reply,
                round_trip,
                mismatch,
                ..
            } => {
                r.target = Some(target.keyword().into());
                r.reader = reader.clone();
                r.command = Some(scenario::hex_spaced(apdu));
                match reply {
                    Ok((resp, took)) => {
                        r.answer(*target, resp, Some(*took));
                        r.round_trip_ms = round_trip.map(millis);
                    }
                    Err(e) => r.error = Some(e.clone()),
                }
                r.verdict = Some(done.mark.word().into());
                r.problem = mismatch.clone();
            }
        }
        r
    }

    /// The answer's fields: the response, a card's status word, the time.
    pub fn answer(&mut self, target: Target, resp: &[u8], took: Option<Duration>) {
        self.response = Some(scenario::hex_spaced(resp));
        if target == Target::Card && resp.len() >= 2 {
            self.sw = Some(scenario::hex_compact(&resp[resp.len() - 2..]));
        }
        self.ms = took.map(millis);
    }
}

/// One command run: which one, what happened, and how it counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub index: usize,
    pub outcome: Outcome,
    pub mark: Mark,
    /// Its exchange's number (`Numbers`), taken as it went, refused or not; None for a
    /// command skipped.
    pub exchange: Option<u64>,
}

/// The numbers of a program's exchanges, which a reader that shows its commands shows with
/// them (a phone, phone link §9.5): the window numbers the entries of its exchanges with
/// them, as its `exchanges` tool lists them; without a window, a count from 1. A command
/// takes its number as it goes, whether its reader refuses it or not, so the number the
/// reader shows is the one its exchange is listed by. Shared by the threads that take them.
#[derive(Clone, Debug)]
pub struct Numbers(Arc<AtomicU64>);

impl Numbers {
    /// A count from `first`.
    pub fn from(first: u64) -> Numbers {
        Numbers(Arc::new(AtomicU64::new(first)))
    }

    /// Takes the next number.
    pub fn take(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }

    /// The next number, left for the next to take.
    pub fn next(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for Numbers {
    /// A count from 1.
    fn default() -> Numbers {
        Numbers::from(1)
    }
}

impl PartialEq for Numbers {
    /// Counts that would give the same next number.
    fn eq(&self, other: &Numbers) -> bool {
        self.next() == other.next()
    }
}

/// The end of a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub report: String,
    /// The end of the report: why it stopped (if it did), the totals and the time.
    pub closing: String,
    pub passed: u32,
    /// Commands with a warning status word and no expected answer: neither passed nor failed.
    pub warnings: u32,
    pub failed: u32,
    /// An answer differed from the expected one.
    pub compare_errors: bool,
    /// A JavaScript script's checks (`expect`): passed and failed.
    pub checks_passed: u32,
    pub checks_failed: u32,
    /// Why the run stopped before its end, when it did.
    pub stopped: Option<String>,
    /// The error that ended the connection, when the run stopped at it.
    pub lost: Option<crate::reader::Error>,
}

impl Summary {
    /// The run stopped as its connection ended: the card taken out, say.
    pub fn lost_connection(&self) -> bool {
        self.lost.is_some()
    }
}

/// What one step did.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A command was run; `status` describes the progress.
    Command { done: Done, status: String },
    /// An iteration ended and another one starts.
    Iteration { status: String },
    /// The run is over (last iteration done, or a failed VERIFY: then `last` is that command).
    Finished {
        status: String,
        summary: Summary,
        last: Option<Done>,
    },
}

pub struct Run {
    iterations: u32,
    iteration: u32,
    index: usize,
    passed: u32,
    warnings: u32,
    failed: u32,
    executed: u32,
    compare_errors: bool,
    /// A JavaScript run: a 2-byte expected answer is the status word's.
    status_patterns: bool,
    /// A JavaScript script's checks (`expect`).
    checks_passed: u32,
    checks_failed: u32,
    /// Each reader's CCID escape code, looked up at its first reader command: by alias, ""
    /// for the only reader.
    escape: HashMap<String, card::EscapeCode>,
    /// The clear command the next one wraps, as a script gave it: reported under it.
    plain: Option<String>,
    iter_start: Instant,
    all_start: Instant,
    report: String,
    /// Who sends its commands, and where their exchanges' numbers come from (`sent_as`).
    origin: Origin,
    numbers: Numbers,
    /// The time its caller gives a command at most (`Sender::within`).
    within: Option<Duration>,
    /// How the guard lets each card command go, for an agent's run (`Sender::cleared`).
    judge: Option<Judge>,
}

/// How the guard of an agent's call lets a card command go, by its bytes: what it decided
/// for the call (`Sender::cleared`).
pub type Judge = Arc<dyn Fn(&[u8]) -> Clearance + Send + Sync>;

/// "1 iteration", "3 iterations".
pub(crate) fn count(n: u32, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// A line of a command's block in the report: "    answer  90 00".
fn row(label: &str, text: &str) -> String {
    format!("    {label:<7} {text}\n")
}

impl Run {
    /// The run's time, and the first iteration's, count from `at`: a JavaScript script's
    /// first call, after the forms and questions that came before it.
    pub fn restart_clock(&mut self, at: Instant) {
        self.all_start = at;
        self.iter_start = at;
    }

    /// Starts a run of `iterations` (at least 1) over the script in `file`. Returns the run and
    /// the report's first lines, to write in the log.
    pub fn start(file: &str, iterations: u32) -> (Run, String) {
        let now = Instant::now();
        let iterations = iterations.max(1);
        let head = format!(
            "Run of {file}, {}\n\nIteration 1 of {iterations}\n",
            count(iterations, "iteration")
        );
        let run = Run {
            iterations,
            iteration: 1,
            index: 0,
            passed: 0,
            warnings: 0,
            failed: 0,
            executed: 0,
            compare_errors: false,
            status_patterns: false,
            checks_passed: 0,
            checks_failed: 0,
            escape: HashMap::new(),
            plain: None,
            iter_start: now,
            all_start: now,
            report: head.clone(),
            origin: Origin::Script,
            numbers: Numbers::default(),
            within: None,
            judge: None,
        };
        (run, head)
    }

    /// Who sends its commands (a script's run, by default), and the numbers their exchanges
    /// take (a count of its own from 1, by default): a reader that shows its commands shows
    /// them.
    pub fn sent_as(&mut self, origin: Origin, numbers: Numbers) {
        self.origin = origin;
        self.numbers = numbers;
    }

    /// The time its caller gives each command at most: the run's time limit (`--timeout`), an
    /// agent's for its call. A reader that gives the card a time of its own, a phone, gives it
    /// no more.
    pub fn within(&mut self, limit: Option<Duration>) {
        self.within = limit;
    }

    /// How the guard of an agent's call lets each of its card commands go: a reader that
    /// shows its commands says whether each reads, and whether the person approved it.
    pub fn judged_by(&mut self, judge: Option<Judge>) {
        self.judge = judge;
    }

    /// The clear command that the next command wraps (secure messaging), in hex: the report
    /// shows it under the command.
    pub fn set_plain(&mut self, hex: String) {
        self.plain = Some(hex);
    }

    /// The report so far.
    pub fn report(&self) -> &str {
        &self.report
    }

    /// Forgets the report so far, for a host that writes it as it goes (`log`) and never
    /// reads it whole: a long run doesn't keep it in memory. The summary's report is then
    /// what came after.
    pub fn forget_report(&mut self) {
        self.report = String::new();
    }

    /// The index of the command the next step will run.
    pub fn next_index(&self) -> usize {
        self.index
    }

    /// Adds `text` to the report and writes it to the log.
    fn emit(&mut self, text: &str, log: &mut dyn FnMut(&str)) {
        self.report.push_str(text);
        log(text);
    }

    /// Runs the next command (or closes the iteration when all were run).
    /// `link` is None when no card is connected: the command fails like an unanswered one.
    pub fn step(
        &mut self,
        commands: &[Command],
        link: Option<&mut dyn CardLink>,
        settings: Settings,
        log: &mut dyn FnMut(&str),
    ) -> Step {
        let idx = self.index;
        let Some(cmd) = commands.get(idx) else {
            return self.end_iteration(settings, log);
        };
        let (done, stop) = self.command(idx, cmd, link, settings, log);
        self.index += 1;
        if let Some(stop) = stop {
            let lost = match stop {
                Stop::Lost(e) => Some(e),
                _ => None,
            };
            let summary = self.summary(&stop.text(), lost, settings, log);
            return Step::Finished {
                status: Self::finished_status(&summary),
                summary,
                last: Some(done),
            };
        }
        Step::Command {
            done,
            status: format!(
                "Run: iteration {} of {}, command {} of {}",
                self.iteration,
                self.iterations,
                idx + 1,
                commands.len()
            ),
        }
    }

    /// Runs one command, number `idx + 1` in the report: sends it to the card or the reader,
    /// compares its answer, judges, counts and reports it. Returns what happened and, after a
    /// failed VERIFY, an unexpected answer that counts tries or an error that ended the
    /// connection, why the run should stop (a `.apdu` run stops; a JavaScript script decides
    /// for itself).
    pub fn command(
        &mut self,
        idx: usize,
        cmd: &Command,
        link: Option<&mut dyn CardLink>,
        settings: Settings,
        log: &mut dyn FnMut(&str),
    ) -> (Done, Option<Stop>) {
        let mut block = match cmd.description.trim() {
            "" => format!("[{}]\n", idx + 1),
            d => format!("[{}] {d}\n", idx + 1),
        };
        let label = match (&cmd.reader, cmd.target) {
            (Some(alias), Target::Card) => alias.clone(),
            (Some(alias), Target::Reader) => format!("{alias} reader"),
            (None, target) => target.keyword().to_string(),
        };
        block.push_str(&row(&label, cmd.text.trim()));
        if let Some(p) = self.plain.take() {
            block.push_str(&row("plain", &p));
        }
        let timed = |d: Duration| {
            if settings.no_time {
                String::new()
            } else {
                format!("  ({})", time_taken(d))
            }
        };
        let mut ok = true;
        let mut warning = false;
        let mut stop = None;
        let mut compare_error = false;
        // Each command listed takes its exchange's number, skipped or refused as it went: the
        // `exchanges` tool lists each, by the number a phone shows (phone link §9.5).
        let number = self.numbers.take();
        let exchange = Some(number);
        let outcome = match (cmd.incomplete(), scenario::parse_hex(&cmd.text)) {
            (true, _) => {
                block.push_str(&row("skipped", PLACEHOLDER));
                ok = false;
                Outcome::Skipped(PLACEHOLDER.into())
            }
            (false, Err(e)) => {
                let why = match e {
                    HexError::NotHex => "it isn't hexadecimal",
                    HexError::Incomplete => "it has an odd number of hex digits",
                };
                block.push_str(&row("skipped", why));
                ok = false;
                Outcome::Skipped(why.into())
            }
            (false, Ok(apdu)) => {
                let (res, legs, round_trip) = match (link, cmd.target) {
                    (None, _) => (Err(card::ExchangeError::NoCard), Vec::new(), None),
                    (Some(link), Target::Card) => {
                        link.sent_by(Sender {
                            origin: self.origin,
                            exchange: number,
                            within: self.within,
                            cleared: self.judge.as_ref().map(|j| j(&apdu)),
                        });
                        let f = card::transmit_following(
                            link,
                            &apdu,
                            settings.response_buffer,
                            settings.follow_up,
                        );
                        let round_trip = f.round_trip().filter(|_| f.answer.is_ok());
                        (f.answer, f.legs, round_trip)
                    }
                    (Some(link), Target::Reader) => {
                        let key = cmd.reader.clone().unwrap_or_default();
                        let code = match cmd.code {
                            Some(c) => c,
                            None => self
                                .escape
                                .entry(key)
                                .or_insert_with(|| card::escape_code(link))
                                .code(),
                        };
                        let t = Instant::now();
                        let r = link
                            .control(code, &apdu, settings.response_buffer)
                            .map(|r| (r, t.elapsed()))
                            .map_err(|e| card::exchange_error(link, e, t));
                        (r, Vec::new(), None)
                    }
                };
                // The commands GET RESPONSE or a new Le added, each with its answer.
                let legs = if legs.len() > 1 { legs } else { Vec::new() };
                for (k, leg) in legs.iter().enumerate() {
                    if k > 0 {
                        block.push_str(&row("then", &scenario::hex_spaced(&leg.sent)));
                    }
                    block.push_str(&row(
                        "answer",
                        &format!("{}{}", scenario::hex_spaced(&leg.reply), timed(leg.took)),
                    ));
                }
                let mut mismatch = None;
                let reply = match res {
                    Ok((resp, d)) => {
                        let label = if legs.is_empty() { "answer" } else { "whole" };
                        block.push_str(&row(
                            label,
                            &format!("{}{}", scenario::hex_spaced(&resp), timed(d)),
                        ));
                        if let Some(exp) = &cmd.expected {
                            block.push_str(&row("expect", exp.trim()));
                            if let Some(err) = self.compare(exp, &resp, cmd.target) {
                                ok = false;
                                compare_error = true;
                                block.push_str(&row("failed", &err));
                                mismatch = Some(err);
                            }
                        } else if let Some((mark, problem)) = unexpected(cmd.target, &resp) {
                            // Nothing was expected, so the command should have succeeded.
                            if mark == Mark::Failed {
                                ok = false;
                                block.push_str(&row("failed", &problem));
                                mismatch = Some(problem);
                            } else {
                                warning = true;
                                block.push_str(&row("warning", &problem));
                            }
                        }
                        // A failed VERIFY (ISO 7816-4: interindustry class, INS 20 or 21) ends
                        // the run, so a wrong PIN isn't tried again and the card isn't blocked.
                        // Failed means: not the expected answer when one is given (a test of a
                        // wrong PIN expects 63Cx), else not 9000.
                        let verify = cmd.target == Target::Card
                            && apdu.first().is_some_and(|cla| cla & 0x80 == 0)
                            && matches!(apdu.get(1), Some(0x20 | 0x21));
                        let unexpected = if cmd.expected.is_some() {
                            mismatch.is_some()
                        } else {
                            !resp.ends_with(&[0x90, 0x00])
                        };
                        // Whatever the command (a proprietary VERIFY, an authentication), an
                        // answer that counts tries ends the run too, unless it was expected:
                        // the card says so, whatever its class.
                        let counted = cmd.target == Target::Card
                            && match resp[..] {
                                [.., 0x63, sw2] => sw2 & 0xF0 == 0xC0,
                                [.., 0x69, 0x83] => true,
                                _ => false,
                            };
                        if verify && unexpected {
                            stop = Some(Stop::Verify);
                        } else if counted && unexpected {
                            stop =
                                Some(Stop::Counter(scenario::hex_spaced(&resp[resp.len() - 2..])));
                        }
                        Ok((resp, d))
                    }
                    Err(e) => {
                        ok = false;
                        // Each command after it would fail at once, until the connection is
                        // made again: 435 did, at once, after a card left a phone.
                        if let Some(code) = e.ended() {
                            stop = Some(Stop::Lost(code));
                        }
                        let e = e.to_string().replace('\n', " ");
                        block.push_str(&row("failed", &e));
                        Err(e)
                    }
                };
                Outcome::Sent {
                    target: cmd.target,
                    reader: cmd.reader.clone(),
                    apdu,
                    reply,
                    round_trip,
                    mismatch,
                    legs,
                }
            }
        };
        self.emit(&block, log);
        self.executed += 1;
        if compare_error {
            self.compare_errors = true;
        }
        let mark = if !ok {
            self.failed += 1;
            Mark::Failed
        } else if warning {
            self.warnings += 1;
            Mark::Warning
        } else {
            self.passed += 1;
            Mark::Passed
        };
        let done = Done {
            index: idx,
            outcome,
            mark,
            exchange,
        };
        (done, stop)
    }

    /// Gives `done`, an earlier command, its expected answer after the fact (a JavaScript
    /// response's `.expect()`): it is compared and judged again, as if `expected` had come with
    /// it, and counted again. `latest`: no other line was reported since its block, so the new
    /// lines go under it; else they name it. Returns why the answer isn't the expected one.
    pub fn amend(
        &mut self,
        done: &mut Done,
        expected: &str,
        latest: bool,
        log: &mut dyn FnMut(&str),
    ) -> Option<String> {
        let Outcome::Sent {
            reply,
            mismatch,
            target,
            ..
        } = &mut done.outcome
        else {
            return Some("the command wasn't sent".into());
        };
        let why = match reply {
            Ok((resp, _)) => self.compare(expected, resp, *target),
            Err(e) => Some(e.clone()),
        };
        let mut lines = if latest {
            String::new()
        } else {
            format!("[{}] amended\n", done.index + 1)
        };
        lines.push_str(&row("expect", expected.trim()));
        if let Some(w) = &why {
            lines.push_str(&row("failed", w));
            if reply.is_ok() {
                self.compare_errors = true;
            }
        }
        self.emit(&lines, log);
        *mismatch = why.clone();
        let mark = if why.is_some() {
            Mark::Failed
        } else {
            Mark::Passed
        };
        self.recount(done.mark, mark);
        done.mark = mark;
        why
    }

    /// Makes a 2-byte expected answer (`"90 00"`, `"63 C?"`) the status word's, whatever data
    /// comes before it, as JavaScript scripts write it. A `.apdu` script's expected answer is
    /// always the whole answer.
    pub fn set_status_patterns(&mut self) {
        self.status_patterns = true;
    }

    /// Why `answer` isn't the `expected` one; a card's answer that isn't a success says what
    /// its status word means, as a run does with nothing expected.
    fn compare(&self, expected: &str, answer: &[u8], target: Target) -> Option<String> {
        mismatch(expected, answer, target, self.status_patterns)
    }

    /// Moves a command from one count to another.
    fn recount(&mut self, from: Mark, to: Mark) {
        for (m, add) in [(from, false), (to, true)] {
            let n = match m {
                Mark::Passed => &mut self.passed,
                Mark::Warning => &mut self.warnings,
                Mark::Failed => &mut self.failed,
            };
            *n = if add { *n + 1 } else { n.saturating_sub(1) };
        }
    }

    /// Reports and counts a check of a JavaScript script (`expect`).
    pub fn check(&mut self, passed: bool, text: &str, log: &mut dyn FnMut(&str)) {
        if passed {
            self.checks_passed += 1;
        } else {
            self.checks_failed += 1;
        }
        let what = if passed { "ok" } else { "failed" };
        self.note("check", &format!("{what}: {text}"), log);
    }

    /// Reports a line of a JavaScript script's (a step, a message, a file read or written):
    /// `label` in the commands' column, then `text`, its further lines indented under it.
    pub fn note(&mut self, label: &str, text: &str, log: &mut dyn FnMut(&str)) {
        let mut lines = String::new();
        for (i, line) in text.lines().enumerate() {
            lines.push_str(&row(if i == 0 { label } else { "" }, line));
        }
        if lines.is_empty() {
            lines = row(label, "");
        }
        self.emit(&lines, log);
    }

    /// Ends the run now, saying why in the report (`STOPPED_BY_USER`).
    pub fn stop(&mut self, why: &str, settings: Settings, log: &mut dyn FnMut(&str)) -> Summary {
        self.summary(why, None, settings, log)
    }

    /// Ends the iteration: reports its time, then starts the next one or ends the run. `step`
    /// does it after a script's last command; a JavaScript run, when its function returns.
    pub fn end_iteration(&mut self, settings: Settings, log: &mut dyn FnMut(&str)) -> Step {
        let took = time_taken(self.iter_start.elapsed());
        if !settings.no_time {
            let line = format!("Iteration {}: {took}\n", self.iteration);
            self.emit(&line, log);
        }
        let status = format!(
            "Iteration {} of {} done in {took}",
            self.iteration, self.iterations
        );
        if self.iteration >= self.iterations {
            let summary = self.summary("", None, settings, log);
            return Step::Finished {
                status: Self::finished_status(&summary),
                summary,
                last: None,
            };
        }
        self.iteration += 1;
        self.index = 0;
        self.iter_start = Instant::now();
        let head = format!("\nIteration {} of {}\n", self.iteration, self.iterations);
        self.emit(&head, log);
        Step::Iteration { status }
    }

    /// "4 passed, 1 warning, 1 failed" (the warnings only when there are some).
    pub(crate) fn counts(passed: u32, warnings: u32, failed: u32) -> String {
        let warnings = match warnings {
            0 => String::new(),
            n => format!(", {}", count(n, "warning")),
        };
        format!("{passed} passed{warnings}, {failed} failed")
    }

    pub fn finished_status(s: &Summary) -> String {
        let checks = match (s.checks_passed, s.checks_failed) {
            (0, 0) => String::new(),
            (p, f) => format!("; checks: {p} passed, {f} failed"),
        };
        let head = if s.lost_connection() {
            "Run stopped, its connection lost"
        } else {
            "Run finished"
        };
        format!(
            "{head}: {}{checks}.",
            Self::counts(s.passed, s.warnings, s.failed)
        )
    }

    /// Ends the run: why it stopped (empty when it ran to its end), and the error that ended
    /// its connection when that stopped it.
    fn summary(
        &mut self,
        why: &str,
        lost: Option<crate::reader::Error>,
        settings: Settings,
        log: &mut dyn FnMut(&str),
    ) -> Summary {
        let total = self.all_start.elapsed();
        let done_iters = self.iteration.min(self.iterations).max(1);
        let mut closing = String::from("\n");
        if !why.is_empty() {
            closing.push_str(why);
            closing.push('\n');
        }
        closing.push_str(&format!(
            "Result: {}, {}\n",
            count(self.executed, "command"),
            Self::counts(self.passed, self.warnings, self.failed)
        ));
        let checks = self.checks_passed + self.checks_failed;
        if checks > 0 {
            closing.push_str(&format!(
                "Checks: {}, {} passed, {} failed
",
                checks, self.checks_passed, self.checks_failed
            ));
        }
        if !settings.no_time {
            closing.push_str(&format!(
                "Time: {} in all, {} per iteration\n",
                time_taken(total),
                time_taken(total / done_iters)
            ));
        }
        self.emit(&closing, log);
        Summary {
            report: self.report.clone(),
            closing,
            passed: self.passed,
            warnings: self.warnings,
            failed: self.failed,
            compare_errors: self.compare_errors,
            checks_passed: self.checks_passed,
            checks_failed: self.checks_failed,
            stopped: (!why.is_empty()).then(|| why.to_string()),
            lost,
        }
    }
}

/// Why `answer` isn't the `expected` one, as a run says it: what differs, then what the card's
/// status word means when it isn't a success ("byte 1 is 6A, expected 90 (SW 6A83: Record not
/// found)"). `status_patterns`: a 2-byte pattern is the status word's, whatever data comes
/// before (JavaScript's `expect`), not the whole answer.
pub fn mismatch(
    expected: &str,
    answer: &[u8],
    target: Target,
    status_patterns: bool,
) -> Option<String> {
    let pattern: String = expected.chars().filter(|c| !c.is_whitespace()).collect();
    let status = status_patterns
        && pattern.len() == 4
        && pattern.chars().all(|c| c.is_ascii_hexdigit() || c == '?');
    let why = if !status || answer.len() < 2 {
        scenario::compare(expected, answer)?
    } else {
        let sw = &answer[answer.len() - 2..];
        scenario::compare(expected, sw)?;
        format!(
            "SW {:02X}{:02X}, expected {}",
            sw[0],
            sw[1],
            pattern.to_ascii_uppercase()
        )
    };
    let meaning = (target == Target::Card)
        .then(|| iso::sw_of(answer))
        .flatten()
        .filter(|(a, b, _)| iso::sw_level(*a, *b) != iso::SwLevel::Normal)
        .and_then(|(a, b, m)| Some((a, b, m?)));
    Some(match meaning {
        Some((_, _, m)) if why.starts_with("SW ") => format!("{why} ({m})"),
        Some((a, b, m)) => format!("{why} (SW {a:02X}{b:02X}: {m})"),
        None => why,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};
    use crate::reader::{CardSystem, Proto, Share};

    const READER: &str = "Test Reader 0";
    const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];
    const SETTINGS: Settings = Settings {
        response_buffer: 65536,
        no_time: true,
        follow_up: false,
    };
    const CHALLENGE: [u8; 5] = [0x00, 0x84, 0x00, 0x00, 0x08];
    const RANDOM: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00];

    fn link(f: &FakeSystem) -> Box<dyn CardLink> {
        f.clone()
            .connect(READER, Share::Shared, Proto::Any)
            .expect("fake connect")
    }

    fn script(body: &str) -> scenario::Scenario {
        scenario::parse(&format!("{} 1\n{body}", scenario::HEADER)).expect("valid script")
    }

    /// Runs the whole script; returns the steps, the log and the summary.
    fn run_all(
        f: &FakeSystem,
        body: &str,
        iterations: u32,
        settings: Settings,
    ) -> (Vec<Step>, String, Summary) {
        let sc = script(body);
        let mut l = link(f);
        let (mut run, first) = Run::start("t.apdu", iterations);
        let mut log = first;
        let mut steps = Vec::new();
        for _ in 0..1000 {
            let step = run.step(&sc.commands, Some(l.as_mut()), settings, &mut |s| {
                log.push_str(s)
            });
            if let Step::Finished { summary, .. } = &step {
                let summary = summary.clone();
                steps.push(step);
                return (steps, log, summary);
            }
            steps.push(step);
        }
        panic!("the run never finished");
    }

    fn transmits(f: &FakeSystem) -> Vec<Vec<u8>> {
        f.sent()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Transmit(a) => Some(a),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn each_iteration_runs_every_command() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x7F, 0x10], &[0x90, 0x00]);
        let (steps, _, s) = run_all(
            &f,
            "step: select\ncard: 00A40000027F10\nexpect: 9000\nstep: other\ncard: 00A40000027F10\n",
            3,
            SETTINGS,
        );
        assert_eq!((s.passed, s.failed), (6, 0));
        assert_eq!(transmits(&f).len(), 6);
        let iterations = steps
            .iter()
            .filter(|s| matches!(s, Step::Iteration { .. }))
            .count();
        assert_eq!(iterations, 2);
        assert!(s.report.starts_with("Run of t.apdu, 3 iterations\n"));
        assert!(s.report.contains("\nIteration 3 of 3\n"));
        assert!(s
            .report
            .contains("Result: 6 commands, 6 passed, 0 failed\n"));
        assert!(!s.compare_errors);
    }

    #[test]
    fn the_status_counts_commands_and_iterations() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&CHALLENGE, &RANDOM);
        let (steps, _, _) = run_all(&f, "card: 0084000008\ncard: 0084000008\n", 2, SETTINGS);
        match steps.first() {
            Some(Step::Command { done, status }) => {
                assert_eq!(done.index, 0);
                assert_eq!(done.mark, Mark::Passed, "{done:?}");
                assert_eq!(status, "Run: iteration 1 of 2, command 1 of 2");
            }
            other => panic!("{other:?}"),
        }
        match steps.get(3) {
            Some(Step::Command { done, status }) if done.index == 0 => {
                assert!(
                    status.ends_with("iteration 2 of 2, command 1 of 2"),
                    "{status}"
                )
            }
            other => panic!("unexpected step: {other:?}"),
        }
    }

    #[test]
    fn a_failed_verify_ends_the_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        let verify = [0x00, 0x20, 0x00, 0x00, 0x02, 0x12, 0x34];
        f.answer(&verify, &[0x63, 0xC2]);
        let (steps, _, s) = run_all(
            &f,
            "step: pin\ncard: 00200000021234\nstep: after\ncard: 0084000008\n",
            5,
            SETTINGS,
        );
        assert_eq!(transmits(&f), vec![verify.to_vec()]);
        assert_eq!(steps.len(), 1);
        assert!(s.closing.contains(STOPPED_BY_VERIFY), "{}", s.report);
        assert!(
            !s.lost_connection(),
            "a VERIFY's stop isn't a lost connection"
        );
        assert_eq!(
            (s.passed, s.warnings, s.failed),
            (0, 1, 0),
            "no answer was expected, and 63C2 is a warning: the run stops all the same"
        );
    }

    /// With no expected answer, the status word decides, by its ISO/IEC 7816-4 category.
    #[test]
    fn without_an_expected_answer_the_status_word_decides() {
        let f = FakeSystem::with_card(READER, &ATR);
        let select = |p2: u8| [0x00, 0xA4, 0x00, p2, 0x02, 0x3F, 0x00];
        f.answer(&select(0), &[0x90, 0x00])
            .answer(&select(1), &[0x62, 0x83])
            .answer(&select(2), &[0x91, 0x00])
            .answer(&select(3), &[0x6A, 0x82]);
        // The fifth command has no scripted answer: the fake replies 6D00.
        let (steps, log, s) = run_all(
            &f,
            "card: 00A40000023F00\ncard: 00A40001023F00\ncard: 00A40002023F00\n\
             card: 00A40003023F00\ncard: 00B2000008\n",
            1,
            SETTINGS,
        );
        let marks: Vec<Mark> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Command { done, .. } => Some(done.mark),
                Step::Finished { last: Some(d), .. } => Some(d.mark),
                _ => None,
            })
            .collect();
        assert_eq!(
            marks,
            vec![
                Mark::Passed,
                Mark::Warning,
                Mark::Warning,
                Mark::Failed,
                Mark::Failed
            ]
        );
        assert_eq!((s.passed, s.warnings, s.failed), (1, 2, 2));
        assert!(!s.compare_errors, "no comparison was made");
        assert_eq!(
            Run::finished_status(&s),
            "Run finished: 1 passed, 2 warnings, 2 failed."
        );
        assert!(s
            .closing
            .contains("Result: 5 commands, 1 passed, 2 warnings, 2 failed\n"));
        let why = "SW 6D00, an error: Instruction code not supported or invalid";
        assert!(
            s.report.contains(&format!("    failed  {why}\n")),
            "{}",
            s.report
        );
        assert!(log.contains(&format!("    failed  {why}\n")), "{log}");
        assert!(
            s.report.contains("    warning SW 6283: Warning"),
            "{}",
            s.report
        );
        match steps.get(3) {
            Some(Step::Command {
                done:
                    Done {
                        outcome: Outcome::Sent { mismatch, .. },
                        ..
                    },
                ..
            }) => assert!(
                mismatch
                    .as_deref()
                    .is_some_and(|m| m.starts_with("SW 6A82, an error")),
                "{mismatch:?}"
            ),
            other => panic!("{other:?}"),
        }
    }

    /// A test of an error expects its status word: getting it passes.
    #[test]
    fn an_expected_error_status_word_passes() {
        let f = FakeSystem::with_card(READER, &ATR);
        let (_, _, s) = run_all(&f, "card: 00B2000008\nexpect: 6D00\n", 1, SETTINGS);
        assert_eq!((s.passed, s.warnings, s.failed), (1, 0, 0));
        assert_eq!(
            Run::finished_status(&s),
            "Run finished: 1 passed, 0 failed."
        );
        assert!(!s.closing.contains("warning"));
    }

    #[test]
    fn a_compare_error_is_counted_and_reported() {
        let f = FakeSystem::with_card(READER, &ATR);
        let (_, log, s) = run_all(
            &f,
            "step: read\ncard: 00B2000008\nexpect: 90 00\n",
            1,
            SETTINGS,
        );
        assert_eq!((s.passed, s.failed), (0, 1));
        assert!(s.compare_errors);
        let block = "[1] read\n    card    00B2000008\n    answer  6D 00\n    expect  90 00\n    \
                     failed  byte 1 is 6D, expected 90 (SW 6D00: Instruction code not supported \
                     or invalid)\n";
        assert!(s.report.contains(block), "{}", s.report);
        assert!(log.contains(block), "{log}");
    }

    /// Phone link §9.5: a command takes its exchange's number as it goes, skipped, refused or
    /// sent, as each is listed; one sent tells its reader who sends it, and its number.
    #[test]
    fn each_command_takes_its_exchange_s_number_and_one_sent_tells_its_reader() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&CHALLENGE, &RANDOM);
        let mut l = link(&f);
        let sc = script("card: 00A4 <P1>\ncard: 0084000008\ncard: 0084000008\ncard: 0084000008\n");
        let (mut run, _) = Run::start("t.apdu", 1);
        let numbers = Numbers::from(7);
        run.sent_as(Origin::Agent, numbers.clone());
        let mut number = |i: usize, link: Option<&mut dyn CardLink>| {
            let (done, _) = run.command(i, &sc.commands[i], link, SETTINGS, &mut |_| {});
            done.exchange
        };
        assert_eq!(
            number(0, Some(l.as_mut())),
            Some(7),
            "skipped: listed, so numbered"
        );
        assert_eq!(number(1, Some(l.as_mut())), Some(8));
        assert_eq!(
            number(2, None),
            Some(9),
            "refused as it went: listed, so numbered"
        );
        assert_eq!(number(3, Some(l.as_mut())), Some(10));
        assert_eq!(numbers.next(), 11);
        let agent = |exchange| Sender {
            origin: Origin::Agent,
            exchange,
            within: None,
            cleared: None,
        };
        assert_eq!(f.senders(), [agent(8), agent(10)]);
        // A run's own count, without a window, starts at 1.
        let (mut run, _) = Run::start("t.apdu", 1);
        let (done, _) = run.command(1, &sc.commands[1], Some(l.as_mut()), SETTINGS, &mut |_| {});
        assert_eq!(done.exchange, Some(1));
        assert_eq!(f.senders().last().map(|s| s.origin), Some(Origin::Script));
    }

    #[test]
    fn placeholders_and_bad_hex_fail_without_being_sent() {
        let f = FakeSystem::with_card(READER, &ATR);
        let mut sc = script("card: 00A4 <P1>\n");
        sc.commands.push(Command::new(Target::Card, "00ZZ"));
        let mut l = link(&f);
        let (mut run, _) = Run::start("t.apdu", 1);
        for _ in 0..2 {
            run.step(&sc.commands, Some(l.as_mut()), SETTINGS, &mut |_| {});
        }
        assert!(transmits(&f).is_empty());
        assert!(run
            .report()
            .contains(&format!("    skipped {PLACEHOLDER}\n")));
        assert!(run.report().contains("    skipped it isn't hexadecimal\n"));
        let s = run.stop("", SETTINGS, &mut |_| {});
        assert_eq!((s.passed, s.failed), (0, 2));
    }

    #[test]
    fn no_card_fails_every_command() {
        let sc = script("card: 0084000008\n");
        let (mut run, _) = Run::start("t.apdu", 1);
        let step = run.step(&sc.commands, None, SETTINGS, &mut |_| {});
        match step {
            Step::Command { done, .. } => {
                assert_eq!(done.index, 0);
                assert_eq!(done.mark, Mark::Failed);
                assert!(matches!(
                    done.outcome,
                    Outcome::Sent { reply: Err(ref e), .. } if e == card::NO_CONNECTION
                ));
            }
            other => panic!("{other:?}"),
        }
        assert!(run
            .report()
            .contains(&format!("    failed  {}\n", card::NO_CONNECTION)));
    }

    #[test]
    fn durations_follow_the_no_time_setting() {
        let f = FakeSystem::with_card(READER, &ATR);
        let (_, quiet, s) = run_all(&f, "card: 0084000008\n", 1, SETTINGS);
        assert!(
            !quiet.contains(" ms") && !s.closing.contains("Time:"),
            "{quiet}"
        );
        let timed = Settings {
            no_time: false,
            ..SETTINGS
        };
        let (_, log, s) = run_all(&f, "card: 0084000008\n", 1, timed);
        assert!(log.contains("    answer  6D 00  ("), "{log}");
        assert!(log.contains("Iteration 1: "), "{log}");
        assert!(s.closing.contains("Time: "), "{}", s.closing);
    }

    #[test]
    fn the_log_reads_like_the_report() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&CHALLENGE, &RANDOM);
        let (_, log, s) = run_all(&f, "step: challenge\ncard: 00 84 00 00 08\n", 1, SETTINGS);
        assert_eq!(log, s.report);
        assert_eq!(
            s.report,
            "Run of t.apdu, 1 iteration\n\nIteration 1 of 1\n[1] challenge\n    \
             card    00 84 00 00 08\n    answer  01 02 03 04 05 06 07 08 90 00\n\n\
             Result: 1 command, 1 passed, 0 failed\n"
        );
    }

    /// With a phone, the card taken away at the 83rd of 300 iterations, each of the run's 435
    /// commands left failed at once with SCARD_W_REMOVED_CARD. As PC/SC answers once a
    /// connection's card went out, even once it is back: 1.4.0 did the same with a PC/SC
    /// reader. The run stops at the first.
    #[test]
    fn a_connection_that_ends_stops_the_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&CHALLENGE, &RANDOM);
        let sc = script("card: 0084000008\ncard: 0084000008\n");
        let mut l = link(&f);
        let (mut run, _) = Run::start("t.apdu", 300);
        for _ in 0..3 {
            run.step(&sc.commands, Some(l.as_mut()), SETTINGS, &mut |_| {});
        }
        f.set_card(None);
        f.set_card(Some(crate::reader::fake::FakeCard {
            atr: ATR.to_vec(),
            protocol: crate::reader::Protocol::T1,
        }));
        let step = run.step(&sc.commands, Some(l.as_mut()), SETTINGS, &mut |_| {});
        let Step::Finished {
            status,
            summary: s,
            last: Some(done),
        } = step
        else {
            panic!("the run went on: {step:?}");
        };
        assert_eq!(done.mark, Mark::Failed);
        assert_eq!(transmits(&f).len(), 2, "nothing reached the card after");
        assert_eq!((s.passed, s.failed), (2, 1));
        assert!(s.lost_connection());
        assert_eq!(s.lost, Some(crate::reader::Error::RemovedCard));
        assert_eq!(
            s.stopped.as_deref(),
            Some(
                "Stopped: the connection to the card was lost (SCARD_W_REMOVED_CARD), and each \
                 command that follows would fail at once. Connect again, then run the script \
                 again."
            )
        );
        assert!(s
            .report
            .contains("    failed  The card was taken out (SCARD_W_REMOVED_CARD"));
        assert_eq!(
            status,
            "Run stopped, its connection lost: 2 passed, 1 failed."
        );
        // What ends a connection, and what doesn't: a card that lost data, or took too long,
        // may answer the next command.
        use crate::reader::Error;
        use card::ExchangeError::{Reader, Said};
        for e in [
            Error::RemovedCard,
            Error::ResetCard,
            Error::NoSmartcard,
            Error::ReaderUnavailable,
            Error::ServiceStopped,
            Error::Shutdown,
            Error::SystemCancelled,
        ] {
            assert_eq!(Reader(e).ended(), Some(e));
            assert_eq!(Said(e, "A phone's words.".into()).ended(), Some(e));
        }
        for e in [
            Error::CommDataLost,
            Error::Timeout,
            Error::SharingViolation,
            Error::UnresponsiveCard,
            Error::CommError,
        ] {
            assert_eq!(Reader(e).ended(), None, "{e:?}");
        }
        assert_eq!(card::ExchangeError::NoCard.ended(), None);
    }

    #[test]
    fn stopping_reports_what_was_done() {
        let f = FakeSystem::with_card(READER, &ATR);
        let sc = script("card: 0084000008\ncard: 0084000008\n");
        let mut l = link(&f);
        let (mut run, _) = Run::start("t.apdu", 1);
        run.step(&sc.commands, Some(l.as_mut()), SETTINGS, &mut |_| {});
        let s = run.stop(STOPPED_BY_USER, SETTINGS, &mut |_| {});
        assert!(s.closing.contains(STOPPED_BY_USER));
        assert!(s.report.contains("Result: 1 command, 0 passed, 1 failed"));
        assert_eq!(transmits(&f).len(), 1);
    }

    #[test]
    fn the_atr_is_compared_as_the_card_gives_it() {
        let atr = || Some(ATR.to_vec());
        assert_eq!(check_atr("3B021450", atr()), AtrCheck::Matches);
        assert_eq!(check_atr("3B 02 14 ??", atr()), AtrCheck::Matches);
        assert_eq!(check_atr("3B 02 *", atr()), AtrCheck::Matches);
        assert_eq!(check_atr("3B0214509001", atr()), AtrCheck::Differs);
        assert_eq!(check_atr("3B021451", atr()), AtrCheck::Differs);
        assert_eq!(check_atr("3B021450", None), AtrCheck::Unreadable);
    }

    /// `reader:` sends a CCID escape command (SCardControl), with the code the reader lists or
    /// the system's; its answer has no status word to judge.
    #[test]
    fn reader_commands_go_to_the_reader_as_escape_commands() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer_control(card::IOCTL_CCID_ESCAPE, &[0x1A, 0x00], &[0x01, 0x02]);
        let (steps, _, s) = run_all(
            &f,
            "step: version\nreader: 1A 00\nreader: 1A 00\nexpect: 01 03\n",
            1,
            SETTINGS,
        );
        assert!(transmits(&f).is_empty());
        let escapes = f
            .sent()
            .into_iter()
            .filter(|x| matches!(x, Sent::Control(c, d) if *c == card::IOCTL_CCID_ESCAPE && d == &[0x1A, 0x00]))
            .count();
        assert_eq!(escapes, 2);
        assert_eq!((s.passed, s.failed), (1, 1), "{}", s.report);
        assert!(s.report.contains("    reader  1A 00\n    answer  01 02\n"));
        assert!(s.report.contains("    failed  byte 2 is 02, expected 03\n"));
        assert!(matches!(
            steps.first(),
            Some(Step::Command {
                done: Done {
                    outcome: Outcome::Sent {
                        target: Target::Reader,
                        ..
                    },
                    ..
                },
                ..
            })
        ));
    }

    #[test]
    fn a_wrong_pin_test_that_gets_its_expected_answer_goes_on() {
        let f = FakeSystem::with_card(READER, &ATR);
        let verify = [0x00, 0x20, 0x00, 0x00, 0x02, 0x12, 0x34];
        f.answer(&verify, &[0x63, 0xC2]);
        let (_, _, s) = run_all(
            &f,
            "step: wrong pin\ncard: 00200000021234\nexpect: 63C2\nstep: after\ncard: 0084000008\n",
            1,
            SETTINGS,
        );
        assert_eq!(transmits(&f).len(), 2, "{}", s.report);
        assert!(!s.report.contains(STOPPED_BY_VERIFY));
        // Expecting 9000 and getting 63C2 stops the run.
        let (_, _, s) = run_all(
            &f,
            "step: pin\ncard: 00200000021234\nexpect: 9000\nstep: after\ncard: 0084000008\n",
            1,
            SETTINGS,
        );
        assert!(s.report.contains(STOPPED_BY_VERIFY), "{}", s.report);
        // A proprietary class (80) with INS 20 is not VERIFY.
        f.answer(&[0x80, 0x20, 0x00, 0x00, 0x00], &[0x6D, 0x00]);
        let (steps, _, _) = run_all(&f, "card: 8020000000\ncard: 0084000008\n", 1, SETTINGS);
        assert_eq!(steps.len(), 3, "two commands and the end of the iteration");
    }

    #[test]
    fn an_unexpected_answer_that_counts_tries_ends_the_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        // VERIFY with a BER-TLV data field (INS 21).
        f.answer(&[0x00, 0x21, 0x00, 0x80, 0x00], &[0x6A, 0x80]);
        let (_, _, s) = run_all(&f, "card: 0021008000\ncard: 0084000008\n", 3, SETTINGS);
        assert_eq!(
            s.stopped.as_deref(),
            Some(STOPPED_BY_VERIFY),
            "{}",
            s.report
        );
        // A proprietary VERIFY, an authentication: the card's answer says a try was counted.
        for (cmd, sw) in [("A020000000", [0x63, 0xC1]), ("0088000000", [0x69, 0x83])] {
            let f = FakeSystem::with_card(READER, &ATR);
            f.answer(&scenario::parse_hex(cmd).ok().unwrap(), &sw);
            let (_, _, s) = run_all(&f, &format!("card: {cmd}\ncard: 0084000008\n"), 5, SETTINGS);
            assert_eq!(transmits(&f).len(), 1, "{}", s.report);
            let why = s.stopped.expect("stopped");
            assert!(why.contains(&scenario::hex_spaced(&sw)), "{why}");
            assert!(s.closing.contains(&why));
            // Expected (a test of a wrong PIN), it goes on.
            let (_, _, s) = run_all(
                &f,
                &format!(
                    "card: {cmd}\nexpect: {}\ncard: 0084000008\n",
                    scenario::hex_spaced(&sw)
                ),
                1,
                SETTINGS,
            );
            assert_eq!(s.stopped, None, "{}", s.report);
        }
    }

    #[test]
    fn with_follow_up_the_whole_answer_is_compared() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xA4, 0x04, 0x00, 0x02, 0xA0, 0x01], &[0x61, 0x02]);
        f.answer(&[0x00, 0xC0, 0x00, 0x00, 0x02], &[0x6F, 0x00, 0x90, 0x00]);
        let text = "card: 00A4040002A001\nexpect: 6F009000\n";
        let follow = Settings {
            follow_up: true,
            ..SETTINGS
        };
        let (steps, log, s) = run_all(&f, text, 1, follow);
        assert_eq!((s.passed, s.failed), (1, 0), "{}", s.report);
        let block = "    answer  61 02\n    then    00 C0 00 00 02\n    answer  6F 00 90 00\n    \
                     whole   6F 00 90 00\n";
        assert!(s.report.contains(block), "{}", s.report);
        assert!(log.contains(block), "{log}");
        let Some(Step::Command { done, .. }) = steps.first() else {
            panic!("{steps:?}");
        };
        let Outcome::Sent { legs, reply, .. } = &done.outcome else {
            panic!("{done:?}");
        };
        assert_eq!(legs.len(), 2);
        assert_eq!(
            reply.as_ref().map(|r| r.0.clone()),
            Ok(vec![0x6F, 0x00, 0x90, 0x00])
        );
        // Off: the same script fails on 6102, and nothing else is sent.
        let f2 = FakeSystem::with_card(READER, &ATR);
        f2.answer(&[0x00, 0xA4, 0x04, 0x00, 0x02, 0xA0, 0x01], &[0x61, 0x02]);
        let (_, _, s) = run_all(&f2, text, 1, SETTINGS);
        assert_eq!((s.passed, s.failed), (0, 1));
        assert_eq!(transmits(&f2).len(), 1);
    }

    #[test]
    fn durations_read_in_ms_then_seconds() {
        assert_eq!(time_taken(Duration::from_millis(12)), "12 ms");
        assert_eq!(time_taken(Duration::from_millis(1234)), "1.234 s");
        assert_eq!(time_taken(Duration::from_millis(60_005)), "60.005 s");
    }
}
