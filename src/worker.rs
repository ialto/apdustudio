// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Runs every reader call on a thread of its own, so a slow card or a reader that stops
//! answering never freezes the window.
//!
//! The thread owns the smart card service and the open card connection (`Devices`). The window
//! hands it a job (a closure over `Devices`) together with what to do with the answer; answers
//! come back in the order the jobs were sent, and the window applies them on its own thread.
//!
//! A reader that doesn't answer holds the job that waits for it until the window gives the
//! wait up (`stop_waiting`, `reader::stall`): the job then goes on, and the thread is free.

use std::any::Any;
use std::collections::VecDeque;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::reader::{stall, CardLink, CardSystem, Error, SystemOpener};

/// What the worker thread owns.
pub struct Devices {
    open_system: SystemOpener,
    pub system: Option<Box<dyn CardSystem>>,
    pub card: Option<Box<dyn CardLink>>,
    /// The CCID escape code of the open connection, once looked up (`card::escape_code`).
    pub escape: Option<crate::card::EscapeCode>,
    /// A JavaScript run's readers: the connected card (`card`) and the others it uses.
    pub readers: Option<crate::js::readers::Readers>,
}

impl Devices {
    /// Opens the smart card service (again).
    pub fn open(&mut self) -> Result<(), Error> {
        self.system = Some((self.open_system)()?);
        Ok(())
    }

    /// The open connection, in the form the exchange helpers take.
    pub fn link(&mut self) -> Option<&mut dyn CardLink> {
        self.card.as_deref_mut().map(|c| c as &mut dyn CardLink)
    }
}

type Answer = Box<dyn Any + Send>;
type Job = Box<dyn FnOnce(&mut Devices) -> Answer + Send>;

/// Why a job sent to the reader thread got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerError {
    /// The thread could not be started.
    NotRunning,
    /// The thread ended before answering.
    Stopped,
    /// The job panicked; the next jobs still run.
    Panicked(String),
    /// The answer was not of the type expected (a bug).
    UnexpectedAnswer,
}

impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkerError::NotRunning => f.write_str("The reader thread isn't running."),
            WorkerError::Stopped => f.write_str("The reader thread stopped."),
            WorkerError::Panicked(why) => write!(f, "The reader thread failed: {why}"),
            WorkerError::UnexpectedAnswer => {
                f.write_str("The reader thread gave an unexpected answer.")
            }
        }
    }
}

/// What a panic said, from its payload.
pub fn panic_text(p: &(dyn Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".into())
}

/// A job that panicked on the worker thread: its answer, in place of the expected one.
struct JobPanicked(String);

/// What the window does with an answer: the answer, or the reason the job failed.
pub type Then<A> = Box<dyn FnOnce(&mut A, Result<Answer, WorkerError>)>;

/// A job sent whose answer is still expected.
struct Pending<A> {
    then: Then<A>,
    /// A background job (a poll): it doesn't make the window busy.
    quiet: bool,
    /// When it was sent.
    since: Instant,
}

pub struct Worker<A> {
    jobs: Option<Sender<Job>>,
    answers: Receiver<Answer>,
    /// What to do with the answers still expected, in the order the jobs were sent.
    pending: VecDeque<Pending<A>>,
    /// Jobs that could not be sent (no thread): they are answered with an error.
    failed: VecDeque<Then<A>>,
    /// The number of the last job sent.
    sent: u64,
    /// The number of the last job whose wait for a reader is given up (`stop_waiting`).
    given_up: Arc<AtomicU64>,
    /// When the reader thread ended the last job given up: the jobs given up run, one at a
    /// time, between their sending and then, however late the thread gets to them.
    given_up_ended: Arc<Mutex<Option<Instant>>>,
    /// Each job's course and each give-up, for a test's failure to tell (`timeline`).
    #[cfg(test)]
    trace: Arc<Mutex<Trace>>,
}

/// The jobs' course and the give-ups, from the worker's start (tests).
#[cfg(test)]
struct Trace {
    start: Instant,
    jobs: Vec<Course>,
    /// The last job given up, and when.
    give_ups: Vec<(u64, Instant)>,
}

/// A job's course on the reader thread (tests).
#[cfg(test)]
struct Course {
    number: u64,
    quiet: bool,
    sent: Instant,
    started: Option<Instant>,
    ended: Option<Instant>,
    /// Given up when it ended.
    given_up: bool,
}

#[cfg(test)]
fn traced(trace: &Mutex<Trace>, number: u64, f: impl FnOnce(&mut Course)) {
    let mut t = trace.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(job) = t.jobs.iter_mut().find(|j| j.number == number) {
        f(job);
    }
}

impl<A> Worker<A> {
    /// Starts the thread. It opens nothing until a job asks it to.
    pub fn spawn(open_system: SystemOpener) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (answer_tx, answer_rx) = mpsc::channel::<Answer>();
        let spawned = thread::Builder::new().name("reader".into()).spawn(move || {
            let mut devices = Devices {
                open_system,
                system: None,
                card: None,
                escape: None,
                readers: None,
            };
            // Ends when the window drops its sender (the app closes).
            while let Ok(job) = job_rx.recv() {
                let answer = panic::catch_unwind(AssertUnwindSafe(|| job(&mut devices)))
                    .unwrap_or_else(|p| Box::new(JobPanicked(panic_text(p.as_ref()))));
                if answer_tx.send(answer).is_err() {
                    break;
                }
            }
        });
        Worker {
            // Without a thread no job can run; `call` then answers every job with an error.
            jobs: spawned.ok().map(|_| job_tx),
            answers: answer_rx,
            pending: VecDeque::new(),
            failed: VecDeque::new(),
            sent: 0,
            given_up: Arc::new(AtomicU64::new(0)),
            given_up_ended: Arc::default(),
            #[cfg(test)]
            trace: Arc::new(Mutex::new(Trace {
                start: Instant::now(),
                jobs: Vec::new(),
                give_ups: Vec::new(),
            })),
        }
    }

    /// `t` in ms from the worker's start, as `timeline` gives it (tests).
    #[cfg(test)]
    pub fn at(&self, t: Instant) -> String {
        let start = self
            .trace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .start;
        format!(
            "+{:.1} ms",
            t.saturating_duration_since(start).as_secs_f64() * 1000.0
        )
    }

    /// Each job's course and each give-up, in ms from the worker's start (tests).
    #[cfg(test)]
    pub fn timeline(&self) -> String {
        let t = self.trace.lock().unwrap_or_else(PoisonError::into_inner);
        let at = |i: Instant| {
            format!(
                "+{:.1}",
                i.saturating_duration_since(t.start).as_secs_f64() * 1000.0
            )
        };
        let opt = |i: Option<Instant>| i.map_or_else(|| "-".to_string(), at);
        let mut out = String::from("the reader thread's jobs (ms from the worker's start):\n");
        for j in &t.jobs {
            out.push_str(&format!(
                "  #{}{} sent {} started {} ended {}{}\n",
                j.number,
                if j.quiet { " (quiet)" } else { "" },
                at(j.sent),
                opt(j.started),
                opt(j.ended),
                if j.given_up { ", given up" } else { "" }
            ));
        }
        for &(last, when) in &t.give_ups {
            out.push_str(&format!(
                "  give-up of the jobs up to #{last} at {}\n",
                at(when)
            ));
        }
        out
    }

    /// Gives up the waits for a reader of the jobs sent so far: a command the reader doesn't
    /// answer ends `stall::GRACE` after this, with `stall::STALLED`, and the job goes on. The
    /// jobs sent after it wait as usual.
    /// Returns the number of the last job given up.
    pub fn stop_waiting(&self) -> u64 {
        self.given_up.store(self.sent, Ordering::Relaxed);
        #[cfg(test)]
        {
            let mut t = self.trace.lock().unwrap_or_else(PoisonError::into_inner);
            // Told once for the same jobs: a `.apdu` run gives up each frame until it ends.
            if t.give_ups.last().is_none_or(|g| g.0 != self.sent) {
                t.give_ups.push((self.sent, Instant::now()));
            }
        }
        self.sent
    }

    /// When the reader thread ended the last job whose wait was given up, if it did.
    pub fn given_up_ended(&self) -> Option<Instant> {
        *self
            .given_up_ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The number the next job sent gets.
    pub fn next_number(&self) -> u64 {
        self.sent + 1
    }

    /// When the oldest job the person started, still unanswered, was sent.
    pub fn busy_since(&self) -> Option<Instant> {
        self.pending.iter().find(|p| !p.quiet).map(|p| p.since)
    }

    /// When the oldest job still unanswered was sent, a quiet one too.
    pub fn pending_since(&self) -> Option<Instant> {
        self.pending.front().map(|p| p.since)
    }

    /// Sends `job` to the reader thread; `then` gets its answer on the window's thread. The
    /// window is busy until then (`busy`), so no second action starts meanwhile.
    pub fn call<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(&mut Devices) -> T + Send + 'static,
        then: impl FnOnce(&mut A, Result<T, WorkerError>) + 'static,
    ) {
        self.send(job, then, false);
    }

    /// Like `call`, for a background job (polling for a card) that doesn't make the window
    /// busy: the controls stay as they are while it runs, and an action the person starts
    /// meanwhile simply runs after it.
    pub fn call_quiet<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(&mut Devices) -> T + Send + 'static,
        then: impl FnOnce(&mut A, Result<T, WorkerError>) + 'static,
    ) {
        self.send(job, then, true);
    }

    fn send<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(&mut Devices) -> T + Send + 'static,
        then: impl FnOnce(&mut A, Result<T, WorkerError>) + 'static,
        quiet: bool,
    ) {
        self.sent += 1;
        let (number, given_up) = (self.sent, self.given_up.clone());
        let ended = self.given_up_ended.clone();
        #[cfg(test)]
        let trace = self.trace.clone();
        let wrapped: Job = Box::new(move |d: &mut Devices| {
            #[cfg(test)]
            traced(&trace, number, |j| j.started = Some(Instant::now()));
            let stopped = given_up.clone();
            let answer = stall::stop_when(
                move || stopped.load(Ordering::Relaxed) >= number,
                || Box::new(job(d)) as Answer,
            );
            if given_up.load(Ordering::Relaxed) >= number {
                *ended.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            }
            #[cfg(test)]
            traced(&trace, number, |j| {
                j.ended = Some(Instant::now());
                j.given_up = given_up.load(Ordering::Relaxed) >= number;
            });
            answer
        });
        let then: Then<A> = Box::new(move |a: &mut A, answer: Result<Answer, WorkerError>| {
            let result = answer.and_then(|any| match any.downcast::<T>() {
                Ok(t) => Ok(*t),
                Err(other) => Err(match other.downcast::<JobPanicked>() {
                    Ok(p) => WorkerError::Panicked(p.0),
                    Err(_) => WorkerError::UnexpectedAnswer,
                }),
            });
            then(a, result);
        });
        // Dated before it goes: the reader thread may start it, and date the call it makes,
        // before this thread runs again (Linux often runs the thread it wakes first).
        let since = Instant::now();
        #[cfg(test)]
        self.trace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .jobs
            .push(Course {
                number: self.sent,
                quiet,
                sent: since,
                started: None,
                ended: None,
                given_up: false,
            });
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|tx| tx.send(wrapped).is_ok());
        if sent {
            self.pending.push_back(Pending { then, quiet, since });
        } else {
            self.jobs = None;
            self.failed.push_back(then);
        }
    }

    /// Jobs the person started whose answer hasn't been applied yet (quiet jobs don't count).
    pub fn busy(&self) -> bool {
        self.pending.iter().any(|p| !p.quiet) || !self.failed.is_empty()
    }

    /// Any job whose answer hasn't been applied yet, quiet ones included.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.failed.is_empty()
    }

    /// The answers that have arrived, with what to do with each; never waits.
    pub fn ready(&mut self) -> Vec<(Then<A>, Result<Answer, WorkerError>)> {
        let mut out = self.take_failed();
        while !self.pending.is_empty() {
            match self.answers.try_recv() {
                Ok(answer) => {
                    if let Some(p) = self.pending.pop_front() {
                        out.push((p.then, Ok(answer)));
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    out.extend(self.drain_lost());
                    break;
                }
            }
        }
        out
    }

    /// Waits up to `timeout` for the next answer: a running script's command, or what an
    /// action did in the tests.
    pub fn wait(&mut self, timeout: Duration) -> Option<(Then<A>, Result<Answer, WorkerError>)> {
        if let Some(t) = self.failed.pop_front() {
            return Some((t, Err(WorkerError::NotRunning)));
        }
        self.pending.front()?;
        match self.answers.recv_timeout(timeout) {
            Ok(answer) => self.pending.pop_front().map(|p| (p.then, Ok(answer))),
            Err(RecvTimeoutError::Timeout) => None,
            // The thread ended: this answer is lost, and the next ones (which `failed` keeps,
            // for the next calls to give).
            Err(RecvTimeoutError::Disconnected) => {
                self.jobs = None;
                let p = self.pending.pop_front()?;
                for rest in self.pending.drain(..) {
                    self.failed.push_back(rest.then);
                }
                Some((p.then, Err(WorkerError::Stopped)))
            }
        }
    }

    fn take_failed(&mut self) -> Vec<(Then<A>, Result<Answer, WorkerError>)> {
        self.failed
            .drain(..)
            .map(|t| (t, Err(WorkerError::NotRunning)))
            .collect()
    }

    fn drain_lost(&mut self) -> Vec<(Then<A>, Result<Answer, WorkerError>)> {
        self.jobs = None;
        self.pending
            .drain(..)
            .map(|p| (p.then, Err(WorkerError::Stopped)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::FakeSystem;
    use crate::reader::{Proto, Share};
    use std::sync::{Arc, Barrier};
    use std::time::Instant;

    type Log = Vec<String>;

    fn worker() -> Worker<Log> {
        Worker::spawn(FakeSystem::with_card("R", &[0x3B]).opener())
    }

    /// Applies answers until nothing is pending (or 5 s pass).
    fn settle(w: &mut Worker<Log>, log: &mut Log) {
        let end = Instant::now() + Duration::from_secs(5);
        while w.busy() && Instant::now() < end {
            if let Some((then, answer)) = w.wait(Duration::from_millis(100)) {
                then(log, answer);
            }
        }
        assert!(!w.busy(), "answers still pending");
    }

    /// A job's sending is dated before the reader thread can start it: a stall's start is never
    /// before the sending of the job that made it (`ApduStudio::tell_stalls`).
    #[test]
    fn a_job_is_dated_before_it_can_start() {
        let mut w = worker();
        let mut log = Log::new();
        let mut early = 0;
        for _ in 0..3000 {
            w.call(|_| Instant::now(), |_: &mut Log, _| {});
            let since = w.pending_since().unwrap();
            let (then, answer) = w.wait(Duration::from_secs(5)).expect("the answer");
            let started = *answer.as_ref().unwrap().downcast_ref::<Instant>().unwrap();
            if started < since {
                early += 1;
            }
            then(&mut log, answer);
        }
        assert_eq!(early, 0, "jobs started before their sending was dated");
    }

    #[test]
    fn answers_come_back_in_order() {
        let mut w = worker();
        let mut log = Log::new();
        for i in 0..20u32 {
            w.call(
                move |_| {
                    if i % 3 == 0 {
                        thread::sleep(Duration::from_millis(5));
                    }
                    i
                },
                |log: &mut Log, r| log.push(format!("{:?}", r)),
            );
        }
        settle(&mut w, &mut log);
        let want: Vec<String> = (0..20u32).map(|i| format!("Ok({i})")).collect();
        assert_eq!(log, want);
    }

    #[test]
    fn a_slow_job_does_not_block_the_window() {
        let mut w = worker();
        let gate = Arc::new(Barrier::new(2));
        let g = gate.clone();
        w.call(move |_| g.wait(), |_: &mut Log, _| {});
        // The job is stuck until the barrier opens: the window can still ask and is told "not yet".
        let t = Instant::now();
        assert!(w.ready().is_empty());
        assert!(w.busy());
        assert!(t.elapsed() < Duration::from_millis(500));
        gate.wait();
        let mut log = Log::new();
        settle(&mut w, &mut log);
    }

    #[test]
    fn a_panicking_job_is_reported_and_the_next_one_still_runs() {
        let mut w = worker();
        let mut log = Log::new();
        w.call(
            |_| -> u8 { panic!("boom") },
            |log: &mut Log, r| log.push(format!("{:?}", r)),
        );
        w.call(|_| 7u8, |log: &mut Log, r| log.push(format!("{:?}", r)));
        settle(&mut w, &mut log);
        assert_eq!(
            log,
            vec!["Err(Panicked(\"boom\"))".to_string(), "Ok(7)".to_string()]
        );
        assert_eq!(
            WorkerError::Panicked("boom".into()).to_string(),
            "The reader thread failed: boom"
        );
    }

    #[test]
    fn the_thread_owns_the_connection() {
        let mut w = worker();
        let mut log = Log::new();
        w.call(
            |d| {
                d.open().map_err(|e| format!("{e:?}"))?;
                let s = d.system.as_mut().ok_or("no system")?;
                d.card = Some(
                    s.connect("R", Share::Shared, Proto::Any)
                        .map_err(|e| format!("{e:?}"))?,
                );
                Ok::<_, String>(())
            },
            |log: &mut Log, r| log.push(format!("{:?}", r)),
        );
        w.call(
            |d| d.link().map(|l| l.status().map(|s| s.atr)),
            |log: &mut Log, r| log.push(format!("{:?}", r)),
        );
        settle(&mut w, &mut log);
        assert_eq!(log, vec!["Ok(Ok(()))", "Ok(Some(Ok([59])))"]);
    }
}
