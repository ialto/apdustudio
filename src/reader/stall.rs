// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! A reader that doesn't answer doesn't hold the call that waits for it.
//!
//! PC/SC documents no way to end an SCardTransmit the reader doesn't answer. Microsoft's
//! documentation says SCardCancel ends the requests that wait for an action of the card or the
//! person, with SCardGetStatusChange as its example; pcsc-lite's names SCardGetStatusChange
//! only; neither says it ends an SCardTransmit. From another thread, SCardDisconnect and
//! SCardReleaseContext wait for the call on pcsc-lite, whose calls on one context take the same
//! lock, and Windows doesn't say what they do to it. A card may keep its reader waiting as long
//! as it asks for more time (ISO/IEC 7816-3, ISO/IEC 14443-4), and a reader may stop
//! answering: the call then ends when the card is taken out, or the reader unplugged.
//!
//! So each connection makes its PC/SC calls on a thread of its own, and the thread that asks
//! waits for the answer. When its call is stopped (`stop_when`: an agent's cancel or time
//! limit, the person's Stop or Esc in the window, `run --timeout`), it waits a moment more
//! (`GRACE`), then stops waiting: the command is "stalled". A link that can be told to stop
//! (`CardLink::stopper`: a phone's, which sends `cancel`) is told so, and the call waits as
//! long as the link says the call may still take, then `GRACE`, before it stalls.
//! The connection's thread keeps the handle until PC/SC answers. Meanwhile the connection's
//! calls answer at once that the reader is busy (`STALLED`), a new connection to that reader
//! is refused, and the service's other calls go through a new context. Once the reader
//! answers, the connection works again, and the answer is kept to be told (`answered_late`).
//!
//! A command or an escape command of a call already stopped doesn't go (`UNSENT`): an agent's
//! command the person approved after its call ended, say.

use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{
    Attribute, CardLink, CardStatus, CardSystem, Disp, Error, Proto, ReaderStatus, Sender, Share,
    Stopper, SystemOpener,
};

/// What a stalled connection's calls give, and a connection to its reader: the reader still
/// hasn't answered a command ApduStudio stopped waiting for. ApduStudio never calls
/// SCardCancel, so the service never gives this code itself (`card::error_text`).
pub const STALLED: Error = Error::Cancelled;

/// What a command or an escape command gives when its call was stopped before it went: the
/// code a phone gives a command stopped before it reached the card. Its words are `UNSENT_TEXT`.
pub const UNSENT: Error = Error::Cancelled;

/// Why a command didn't go (`UNSENT`).
pub const UNSENT_TEXT: &str =
    "Not sent: the call was stopped, or passed its time limit, before the command went";

/// How often a wait looks whether its call was stopped.
const POLL: Duration = Duration::from_millis(20);

/// How long a wait goes on once its call is stopped: an answer on its way still comes.
pub const GRACE: Duration = Duration::from_millis(500);

/// A command ApduStudio stopped waiting for, that the reader hasn't answered yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Stall {
    /// The reader, as the service names it.
    pub reader: String,
    /// What was asked: "the command 00 B0 00 00 02", "SCardReconnect".
    pub what: String,
    /// When it was asked.
    pub since: Instant,
}

/// A stalled command that the reader answered at last.
#[derive(Clone, Debug, PartialEq)]
pub struct Late {
    pub stall: Stall,
    /// How long after it was asked.
    pub after: Duration,
    pub answer: LateAnswer,
}

/// What a stalled call's late answer keeps: a command's or an escape command's bytes (None
/// for the other calls), or the service's error.
pub type LateAnswer = Result<Option<Vec<u8>>, Error>;

// ------------------------------------------------------------------------- stopping

thread_local! {
    /// What says that the call this thread serves is stopped, innermost last.
    static STOPS: RefCell<Vec<Rc<dyn Fn() -> bool>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f`; a reader's answer it waits for is given up once `stopped` says so, after `GRACE`.
/// Scopes nest: any of them stops the wait.
pub fn stop_when<T>(stopped: impl Fn() -> bool + 'static, f: impl FnOnce() -> T) -> T {
    STOPS.with(|s| s.borrow_mut().push(Rc::new(stopped)));
    /// Ends the scope, on a panic too.
    struct Scope;
    impl Drop for Scope {
        fn drop(&mut self) {
            STOPS.with(|s| {
                s.borrow_mut().pop();
            });
        }
    }
    let _scope = Scope;
    f()
}

/// For tests: a stop raised as the command goes, as one that comes while the reader holds it.
/// It isn't raised yet when the command is about to go (`may_send`), and is from then on.
#[cfg(test)]
pub fn once_sent() -> impl Fn() -> bool + 'static {
    let looked = Cell::new(false);
    move || looked.replace(true)
}

/// Whether the call this thread serves is stopped.
fn stopped() -> bool {
    let stops: Vec<Rc<dyn Fn() -> bool>> = STOPS.with(|s| s.borrow().clone());
    stops.iter().any(|f| f())
}

// ------------------------------------------------------------------------ the book

/// The stalled commands of the services one opener opened, and of their connections.
#[derive(Default)]
struct Book {
    entries: Vec<Entry>,
    /// The last number given to a call.
    calls: u64,
    /// The last number given to a context (a service opened).
    contexts: u64,
}

struct Entry {
    /// The call's number.
    call: u64,
    /// The context it was made on.
    context: u64,
    stall: Stall,
    /// When the reader answered at last, and its answer; kept until told.
    ended: Option<(Instant, LateAnswer)>,
}

type Shared = Arc<Mutex<Book>>;

fn book(s: &Shared) -> MutexGuard<'_, Book> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Book {
    fn waiting(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.ended.is_none())
    }

    /// Takes the stalled calls of `which` the readers answered at last.
    fn take_late(&mut self, which: &dyn Fn(&Stall) -> bool) -> Vec<Late> {
        let (ended, rest) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| e.ended.is_some() && which(&e.stall));
        self.entries = rest;
        ended
            .into_iter()
            .filter_map(|e: Entry| {
                let (at, answer) = e.ended?;
                Some(Late {
                    after: at.saturating_duration_since(e.stall.since),
                    stall: e.stall,
                    answer,
                })
            })
            .collect()
    }
}

// ------------------------------------------------------------------------- service

type Open = Arc<Mutex<SystemOpener>>;

/// Wraps `open`: the services it opens make their connections' calls as this module says,
/// and share one book of stalled commands.
pub fn opener(open: SystemOpener) -> SystemOpener {
    let open: Open = Arc::new(Mutex::new(open));
    let shared = Shared::default();
    Box::new(move || {
        let (inner, context) = fresh(&open, &shared)?;
        Ok(Box::new(Service {
            open: open.clone(),
            shared: shared.clone(),
            inner,
            context,
        }) as Box<dyn CardSystem>)
    })
}

/// A new context of the service, and its number.
fn fresh(open: &Open, shared: &Shared) -> Result<(Box<dyn CardSystem>, u64), Error> {
    let inner = (open.lock().unwrap_or_else(PoisonError::into_inner))()?;
    let mut b = book(shared);
    b.contexts += 1;
    Ok((inner, b.contexts))
}

struct Service {
    open: Open,
    shared: Shared,
    inner: Box<dyn CardSystem>,
    /// The number of `inner`'s context.
    context: u64,
}

impl Service {
    /// A new context in place of one a stalled call holds: on pcsc-lite, the calls on one
    /// context wait for each other. The old one ends with the last connection made on it.
    fn unstalled(&mut self) -> Result<(), Error> {
        let held = book(&self.shared)
            .waiting()
            .any(|e| e.context == self.context);
        if held {
            let (inner, context) = fresh(&self.open, &self.shared)?;
            self.inner = inner;
            self.context = context;
        }
        Ok(())
    }
}

impl CardSystem for Service {
    fn readers(&mut self) -> Result<Vec<String>, Error> {
        self.unstalled()?;
        self.inner.readers()
    }

    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        self.unstalled()?;
        self.inner.status_batch(names)
    }

    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error> {
        if book(&self.shared)
            .waiting()
            .any(|e| e.stall.reader == reader)
        {
            return Err(STALLED);
        }
        self.unstalled()?;
        let link = self.inner.connect(reader, share, proto)?;
        Ok(Connection::start(
            link,
            reader,
            self.context,
            self.shared.clone(),
        ))
    }

    fn stalls(&self) -> Vec<Stall> {
        book(&self.shared)
            .waiting()
            .map(|e| e.stall.clone())
            .collect()
    }

    fn answered_late(&mut self) -> Vec<Late> {
        book(&self.shared).take_late(&|_| true)
    }

    fn answered_late_of(&mut self, stalls: &[Stall]) -> Vec<Late> {
        book(&self.shared).take_late(&|s| stalls.contains(s))
    }

    fn look_at_stalls(&mut self, which: &dyn Fn(&Stall) -> bool) -> (Vec<Stall>, Vec<Late>) {
        let mut b = book(&self.shared);
        let stalls = b.waiting().map(|e| e.stall.clone()).collect();
        (stalls, b.take_late(which))
    }

    fn explain_connect(&self, reader: &str, e: Error) -> Option<String> {
        self.inner.explain_connect(reader, e)
    }

    fn card_info(&self, reader: &str) -> Option<super::Info> {
        self.inner.card_info(reader)
    }

    fn contactless(&self, reader: &str) -> Option<super::Contactless> {
        self.inner.contactless(reader)
    }

    fn state_note(&self, reader: &str) -> Option<String> {
        self.inner.state_note(reader)
    }

    fn unlisted_phones(&self) -> usize {
        self.inner.unlisted_phones()
    }
}

impl Service {}

// ---------------------------------------------------------------------- connection

/// The connection's handle, on its thread: None once it disconnected.
type Held = Option<Box<dyn CardLink>>;
type Job = Box<dyn FnOnce(&mut Held) + Send>;
/// A call's answer, or its panic.
type Answer<T> = std::thread::Result<Result<T, Error>>;

/// A connection whose PC/SC calls run on a thread of its own.
struct Connection {
    /// None once dropped: the thread ends after the call it serves.
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// The call ApduStudio stopped waiting for, while the reader hasn't answered it.
    stalled: Cell<Option<u64>>,
    /// The last command didn't go: its call was stopped before (`UNSENT`).
    unsent: Cell<bool>,
    /// The link's measure of the last command (`CardLink::measured`), read with its answer.
    measured: Cell<Option<Duration>>,
    /// The connection's number (`CardLink::id`).
    id: u64,
    direct: bool,
    /// What stops a call in flight, for a link that can be told to: its calls stall only once
    /// past the time it gives them.
    stopper: Option<Arc<dyn Stopper>>,
    /// Who sends the next commands, given to the link with each (`CardLink::sent_by`).
    sender: Option<Sender>,
    reader: String,
    context: u64,
    shared: Shared,
}

/// Tells the stopper that the call it stopped ended, however it ends.
struct Over<'a>(Option<&'a dyn Stopper>);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.0 {
            s.over();
        }
    }
}

impl Connection {
    /// `link` on a thread of its own; as it is if no thread can start.
    fn start(
        link: Box<dyn CardLink>,
        reader: &str,
        context: u64,
        shared: Shared,
    ) -> Box<dyn CardLink> {
        let (jobs, rx) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name(format!("reader {reader}"))
            .spawn(move || {
                let mut held: Held = None;
                // Ends when the connection is dropped, after the call it serves; the handle
                // goes with it (a PC/SC one disconnects, the card left as it is).
                while let Ok(job) = rx.recv() {
                    job(&mut held);
                }
            });
        let Ok(thread) = spawned else {
            return link;
        };
        let direct = link.direct();
        let stopper = link.stopper();
        let _ = jobs.send(Box::new(move |h: &mut Held| *h = Some(link)));
        Box::new(Connection {
            jobs: Some(jobs),
            thread: Some(thread),
            stalled: Cell::new(None),
            unsent: Cell::new(false),
            measured: Cell::new(None),
            id: {
                /// The last number given to a connection.
                static LAST: AtomicU64 = AtomicU64::new(0);
                LAST.fetch_add(1, Ordering::Relaxed) + 1
            },
            direct,
            stopper,
            sender: None,
            reader: reader.to_string(),
            context,
            shared,
        })
    }

    /// Whether a command may go: Err while the reader is busy (`STALLED`), or when the call
    /// this thread serves was stopped (`UNSENT`). Looked at just before the command is handed
    /// to the connection's thread.
    fn may_send(&self) -> Result<(), Error> {
        self.unsent.set(false);
        self.ready()?;
        if stopped() {
            self.unsent.set(true);
            return Err(UNSENT);
        }
        Ok(())
    }

    /// Err while the reader hasn't answered the call ApduStudio stopped waiting for.
    fn ready(&self) -> Result<(), Error> {
        let Some(call) = self.stalled.get() else {
            return Ok(());
        };
        let waiting = book(&self.shared).waiting().any(|e| e.call == call);
        if waiting {
            return Err(STALLED);
        }
        self.stalled.set(None);
        Ok(())
    }

    /// Runs `op` on the connection's thread and waits for its answer, until the call this
    /// thread serves is stopped. `what` says the call, `kept` what of its answer is told when
    /// it comes late.
    fn call<T: Send + 'static>(
        &self,
        what: impl FnOnce() -> String,
        kept: fn(&Result<T, Error>) -> LateAnswer,
        op: impl FnOnce(&mut Held) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        self.ready()?;
        let Some(jobs) = &self.jobs else {
            return Err(Error::InvalidHandle);
        };
        let call = {
            let mut b = book(&self.shared);
            b.calls += 1;
            b.calls
        };
        let (tx, rx) = mpsc::channel::<Answer<T>>();
        let shared = self.shared.clone();
        let job: Job = Box::new(move |held: &mut Held| {
            let r = panic::catch_unwind(AssertUnwindSafe(|| op(held)));
            // In the book if the caller stopped waiting: under its lock, so that the caller
            // either gets the answer or finds the call answered.
            let mut b = book(&shared);
            if let Some(e) = b.entries.iter_mut().find(|e| e.call == call) {
                let answer = match &r {
                    Ok(r) => kept(r),
                    Err(_) => Err(Error::UnknownError),
                };
                e.ended = Some((Instant::now(), answer));
            }
            let _ = tx.send(r);
        });
        let asked = Instant::now();
        if jobs.send(job).is_err() {
            return Err(Error::InvalidHandle);
        }
        let mut stop_seen: Option<Instant> = None;
        let mut grace = GRACE;
        let mut over = Over(None);
        loop {
            match rx.recv_timeout(POLL) {
                Ok(r) => return answered(r),
                Err(RecvTimeoutError::Disconnected) => return Err(Error::InvalidHandle),
                Err(RecvTimeoutError::Timeout) => {}
            }
            match (stop_seen, &self.stopper) {
                (None, stopper) if stopped() => {
                    stop_seen = Some(Instant::now());
                    // The link stops the call, which ends as the link says.
                    if let Some(s) = stopper {
                        grace += s.stop();
                        over.0 = Some(s.as_ref());
                    }
                }
                (Some(t), _) if t.elapsed() >= grace => {
                    let mut b = book(&self.shared);
                    if let Ok(r) = rx.try_recv() {
                        drop(b);
                        return answered(r);
                    }
                    b.entries.push(Entry {
                        call,
                        context: self.context,
                        stall: Stall {
                            reader: self.reader.clone(),
                            what: what(),
                            since: asked,
                        },
                        ended: None,
                    });
                    self.stalled.set(Some(call));
                    return Err(STALLED);
                }
                _ => {}
            }
        }
    }
}

/// The answer of a call, its panic raised again on the thread that asked.
fn answered<T>(r: Answer<T>) -> Result<T, Error> {
    match r {
        Ok(r) => r,
        Err(p) => panic::resume_unwind(p),
    }
}

/// `f` on the connection, if it hasn't disconnected.
fn on<T>(
    f: impl FnOnce(&mut Box<dyn CardLink>) -> Result<T, Error> + Send + 'static,
) -> impl FnOnce(&mut Held) -> Result<T, Error> + Send + 'static {
    move |h: &mut Held| match h.as_mut() {
        Some(l) => f(l),
        None => Err(Error::InvalidHandle),
    }
}

fn bytes(r: &Result<Vec<u8>, Error>) -> LateAnswer {
    r.clone().map(Some)
}

/// A command's answer kept for a late look, without the link's measure of it.
fn measured_bytes(r: &Result<(Vec<u8>, Option<Duration>), Error>) -> LateAnswer {
    r.as_ref().map(|(b, _)| Some(b.clone())).map_err(|e| *e)
}

fn nothing<T>(r: &Result<T, Error>) -> LateAnswer {
    match r {
        Ok(_) => Ok(None),
        Err(e) => Err(*e),
    }
}

/// A command as a stall names it: its first bytes when it is long.
fn command_text(apdu: &[u8]) -> String {
    const SHOWN: usize = 16;
    if apdu.len() <= SHOWN {
        format!("the command {}", crate::scenario::hex_spaced(apdu))
    } else {
        format!(
            "the command {} ... ({} bytes)",
            crate::scenario::hex_spaced(&apdu[..SHOWN]),
            apdu.len()
        )
    }
}

impl CardLink for Connection {
    fn status(&self) -> Result<CardStatus, Error> {
        self.call(|| "SCardStatus".into(), nothing, on(|l| l.status()))
    }

    fn direct(&self) -> bool {
        self.direct
    }

    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        let cmd = apdu.to_vec();
        let sender = self.sender;
        self.measured.set(None);
        self.may_send()?;
        let (answer, measured) = self.call(
            || command_text(apdu),
            measured_bytes,
            on(move |l| {
                if let Some(s) = sender {
                    l.sent_by(s);
                }
                let answer = l.transmit(&cmd, max_response)?;
                Ok((answer, l.measured()))
            }),
        )?;
        self.measured.set(measured);
        Ok(answer)
    }

    fn measured(&self) -> Option<Duration> {
        self.measured.get()
    }

    fn sent_by(&mut self, sender: Sender) {
        self.sender = Some(sender);
    }

    fn control(&mut self, code: u32, data: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        let data = data.to_vec();
        self.may_send()?;
        self.call(
            || format!("the escape command (control code 0x{code:X})"),
            bytes,
            on(move |l| l.control(code, &data, max_response)),
        )
    }

    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
        self.call(
            || "SCardGetAttrib".into(),
            bytes,
            on(move |l| l.attribute(attr)),
        )
    }

    fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
        let r = self.call(
            || "SCardDisconnect".into(),
            nothing,
            move |h: &mut Held| {
                let Some(l) = h.take() else {
                    return Ok(());
                };
                l.disconnect(disp).map_err(|(l, e)| {
                    *h = Some(l);
                    e
                })
            },
        );
        match r {
            Ok(()) => Ok(()),
            Err(e) => Err((self, e)),
        }
    }

    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
        self.call(
            || "SCardReconnect".into(),
            nothing,
            on(move |l| l.reconnect(share, proto, disp)),
        )?;
        self.direct = share == Share::Direct;
        Ok(())
    }

    fn explain(&self, e: Error) -> Option<String> {
        if e == UNSENT && self.unsent.get() {
            return Some(UNSENT_TEXT.into());
        }
        self.call(
            || "the error's words".into(),
            nothing,
            on(move |l| Ok(l.explain(e))),
        )
        .ok()
        .flatten()
    }

    fn id(&self) -> Option<u64> {
        Some(self.id)
    }

    fn contactless(&self) -> Result<Option<super::Contactless>, Error> {
        self.call(
            || "what it found of the card".into(),
            nothing,
            on(|l| l.contactless()),
        )
    }

    fn refuses_escape(&self) -> Option<String> {
        self.call(
            || "whether it takes escape commands".into(),
            nothing,
            on(|l| Ok(l.refuses_escape())),
        )
        .ok()
        .flatten()
    }

    fn stall(&self) -> Option<Stall> {
        let call = self.stalled.get()?;
        book(&self.shared)
            .waiting()
            .find(|e| e.call == call)
            .map(|e| e.stall.clone())
    }
}

impl Drop for Connection {
    /// The thread ends with the handle now; a stalled one ends once the reader answers.
    fn drop(&mut self) {
        self.jobs = None;
        let stalled = self.ready().is_err();
        if let Some(t) = self.thread.take() {
            if !stalled {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};
    use std::sync::atomic::{AtomicBool, Ordering};

    const READ: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x02];
    const CHALLENGE: [u8; 5] = [0x00, 0x84, 0x00, 0x00, 0x08];

    /// A flag a test raises to stop the call, as an agent's cancel does.
    fn flag() -> (Arc<AtomicBool>, impl Fn() -> bool + 'static) {
        let f = Arc::new(AtomicBool::new(false));
        let g = f.clone();
        (f, move || g.load(Ordering::Relaxed))
    }

    #[test]
    fn a_connection_answers_as_its_reader_does_on_a_thread_of_its_own() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer(&READ, &[0x12, 0x34, 0x90, 0x00]);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        assert_eq!(l.transmit(&READ, 256), Ok(vec![0x12, 0x34, 0x90, 0x00]));
        assert_eq!(l.status().map(|s| s.atr), Ok(vec![0x3B, 0x00]));
        assert!(l.stall().is_none());
        assert!(l.disconnect(Disp::Reset).is_ok());
        assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Reset)));
        assert!(s.stalls().is_empty() && s.answered_late().is_empty());
    }

    /// A call already stopped sends nothing: a command or an escape command the person approved
    /// after an agent's call ended or passed its time limit doesn't go, and says why. The
    /// connection goes on for the next call.
    #[test]
    fn a_stopped_call_s_command_does_not_go() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer(&READ, &[0x90, 0x00]);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        let before = f.sent().len();
        let (stop, stopped) = flag();
        stop.store(true, Ordering::Relaxed);
        let (sent, escape, words) = stop_when(stopped, || {
            let sent = l.transmit(&READ, 256);
            let words = sent.as_ref().err().and_then(|e| l.explain(*e));
            (sent, l.control(0x0031_3520, &[0x01], 256), words)
        });
        assert_eq!(sent, Err(UNSENT));
        assert_eq!(escape, Err(UNSENT));
        assert_eq!(words.as_deref(), Some(UNSENT_TEXT));
        assert!(f.sent()[before..].is_empty(), "sent: {:?}", f.sent());
        assert!(l.stall().is_none() && s.stalls().is_empty());
        assert_eq!(l.transmit(&READ, 256), Ok(vec![0x90, 0x00]));
    }

    /// A stopped call stops waiting; the connection is busy until the reader answers, then
    /// works again, and the late answer is told once.
    #[test]
    fn a_stopped_call_stops_waiting_and_the_late_answer_is_kept() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.add_reader("Other", &[0x3B, 0x01]);
        f.answer(&READ, &[0x90, 0x00]);
        f.hang_on(&READ);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        let (stop, stopped) = flag();
        let raiser = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::Relaxed);
            })
        };
        let t = Instant::now();
        let r = stop_when(stopped, || l.transmit(&READ, 256));
        raiser.join().unwrap();
        assert_eq!(r, Err(STALLED));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        let stall = l.stall().expect("the stall");
        assert_eq!(stall.reader, "R");
        assert_eq!(stall.what, "the command 00 B0 00 00 02");
        assert_eq!(s.stalls(), vec![stall.clone()]);
        assert_eq!(
            s.look_at_stalls(&|_| true),
            (vec![stall.clone()], Vec::new())
        );

        // Busy, at once, without a stop: the command still waits on the connection's thread.
        let t = Instant::now();
        assert_eq!(l.transmit(&READ, 256), Err(STALLED));
        assert_eq!(l.status().err(), Some(STALLED));
        assert!(t.elapsed() < Duration::from_secs(1));
        // The reader isn't connected again, the service answers, another reader connects.
        assert_eq!(
            s.connect("R", Share::Shared, Proto::Any).err(),
            Some(STALLED)
        );
        assert_eq!(s.readers(), Ok(vec!["R".to_string(), "Other".to_string()]));
        let mut other = s
            .connect("Other", Share::Shared, Proto::Any)
            .expect("another");
        assert_eq!(other.transmit(&CHALLENGE, 256), Ok(vec![0x6D, 0x00]));
        assert!(s.answered_late().is_empty());

        // The reader answers at last: the connection works again.
        f.release();
        let end = Instant::now() + Duration::from_secs(5);
        while l.stall().is_some() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(l.stall().is_none() && s.stalls().is_empty());
        assert_eq!(l.transmit(&READ, 256), Ok(vec![0x90, 0x00]));
        // One look gives it answered and no longer waiting; one that leaves it out leaves it.
        let (waiting, none) = s.look_at_stalls(&|s| s.reader != "R");
        assert!(waiting.is_empty() && none.is_empty(), "{none:?}");
        let (waiting, late) = s.look_at_stalls(&|_| true);
        assert!(waiting.is_empty());
        assert_eq!(late.len(), 1, "{late:?}");
        assert_eq!(late[0].stall, stall);
        assert_eq!(late[0].answer, Ok(Some(vec![0x90, 0x00])));
        assert!(s.answered_late().is_empty(), "told once");
    }

    /// An answer that comes within `GRACE` of the stop is still the call's.
    #[test]
    fn an_answer_on_its_way_still_comes() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.answer(&READ, &[0x90, 0x00]);
        f.state.lock().unwrap().delay = Duration::from_millis(150);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        let r = stop_when(once_sent(), || l.transmit(&READ, 256));
        assert_eq!(r, Ok(vec![0x90, 0x00]));
        assert!(l.stall().is_none());
    }

    /// The card taken out ends the stalled command with the service's error, which is kept;
    /// a connection dropped while stalled lets its handle go then.
    #[test]
    fn a_card_taken_out_ends_the_stalled_command() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.hang_on(&READ);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        assert_eq!(
            stop_when(once_sent(), || l.transmit(&READ, 256)),
            Err(STALLED)
        );
        let Err((l, e)) = l.disconnect(Disp::Leave) else {
            panic!("a stalled connection can't disconnect");
        };
        assert_eq!(e, STALLED);
        drop(l);
        f.set_card(None);
        let end = Instant::now() + Duration::from_secs(5);
        let late = loop {
            let late = s.answered_late();
            if !late.is_empty() || Instant::now() > end {
                break late;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(late.len(), 1, "{late:?}");
        assert_eq!(late[0].answer, Err(Error::InternalError));
    }

    /// A panic on the connection's thread (a driver's bug) is raised on the thread that asked.
    #[test]
    fn a_panic_reaches_the_thread_that_asked() {
        let f = FakeSystem::with_card("R", &[0x3B, 0x00]);
        f.panic_on(&READ);
        let mut s = (f.opener())().expect("the service");
        let mut l = s.connect("R", Share::Shared, Proto::Any).expect("a card");
        let p = panic::catch_unwind(AssertUnwindSafe(|| l.transmit(&READ, 256)))
            .expect_err("the panic");
        assert!(crate::worker::panic_text(p.as_ref()).contains("00 B0 00 00 02"));
        assert_eq!(
            l.status().map(|s| s.atr),
            Ok(vec![0x3B, 0x00]),
            "it goes on"
        );
    }
}
