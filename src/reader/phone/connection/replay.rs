// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The PC's replay of the phone link's transcripts (`tests/phone-link`, as its README says):
//! each file's exchanges go through the PC's link logic, the connections' course, the pairings
//! and the phone's reader as ApduStudio's library calls it (`phone::opener`, `stall`), with
//! the transcript's lines in place of TLS and its clock in place of the system's. The harness
//! acts the transcript's events as the person in the window and ApduStudio's calls would.
//!
//! Line by line: the PC's own message is read and compared, the phone's is given to its
//! connection, an event of the PC or of both ends is acted or checked, the phone's own are
//! left out. When the file ends, the PC has sent nothing more.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use serde_json::Value as J;

use super::*;
use crate::reader::phone::pairing::{self, Offer, Paired};
use crate::reader::phone::{opener, reader_name};
use crate::reader::{stall, CardLink, Disp, Error, Origin, Proto, Sender, Share};

/// How long the harness waits, in real time, for what a thread of the PC does: a message a
/// call sends, a call's return.
const REAL_WAIT: Duration = Duration::from_secs(5);

/// The longest answer a call takes: a PC/SC buffer's.
const ANSWER_MAX: usize = 65_538;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/phone-link")
}

fn hex(text: &str) -> Vec<u8> {
    crate::scenario::parse_hex(text).unwrap_or_else(|_| panic!("hex {text:?}"))
}

fn cert(name: &str) -> Fingerprint {
    Fingerprint::of(&crate::reader::phone::tls::tests::link_cert(name)).expect("a certificate")
}

// ----------------------------------------------------------------------------- the clock

/// The transcript's clock: at 0 when it starts, moved by `wait` alone.
struct Clock {
    base: Instant,
    nanos: AtomicU64,
}

impl Clock {
    fn now(&self) -> Instant {
        self.base + Duration::from_nanos(self.nanos.load(Ordering::SeqCst))
    }

    fn set(&self, t: Instant) {
        let n = u64::try_from(t.saturating_duration_since(self.base).as_nanos()).unwrap();
        self.nanos.fetch_max(n, Ordering::SeqCst);
    }
}

// ----------------------------------------------------------------------------- the lines

/// What the PC sent on a connection, unread, and how the connection ended.
#[derive(Clone, Default)]
struct Outbox {
    sent: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// The PC closed it, or gave it up.
    closed: Arc<AtomicBool>,
    /// The network dropped it: what the PC writes on it is lost, and not checked.
    dropped: Arc<AtomicBool>,
}

impl Outbox {
    fn pop(&self) -> Option<Vec<u8>> {
        self.sent.lock().unwrap().pop_front()
    }

    fn unread(&self) -> Vec<String> {
        let sent = self.sent.lock().unwrap();
        sent.iter()
            .map(|m| String::from_utf8_lossy(m).trim_end().to_string())
            .collect()
    }
}

/// A connection carried by the transcript: its lines, and its clock.
struct Played {
    out: Outbox,
    clock: Arc<Clock>,
}

impl Carrier for Played {
    fn send(&mut self, m: &Pc) -> io::Result<()> {
        if !self.out.dropped.load(Ordering::SeqCst) {
            self.out.sent.lock().unwrap().push_back(m.encode());
        }
        Ok(())
    }

    fn close(&mut self) {
        self.out.closed.store(true, Ordering::SeqCst);
    }

    fn abort(&mut self) {
        self.out.closed.store(true, Ordering::SeqCst);
    }

    fn now(&self) -> Instant {
        self.clock.now()
    }
}

/// One connection to the PC: its course, as `over_tls` drives it.
struct Conn<'a> {
    wire: Arc<Wire<Played>>,
    course: Course<'a>,
    cx: Live<'a>,
    /// Not closed yet.
    open: bool,
}

impl Conn<'_> {
    /// Does what is due on the connection now.
    fn turn(&mut self) {
        if self.open {
            let mut io = self.wire.io();
            self.open = self.course.turn(&self.wire, &mut io, &self.cx);
        }
    }

    /// Gives the connection what `f` makes of it, then does it.
    fn give(&mut self, f: impl FnOnce(&mut Connection, &Live) -> Vec<Do>) {
        if !self.open {
            return;
        }
        let mut io = self.wire.io();
        let todo = f(&mut io.c, &self.cx);
        io.todo.extend(todo);
        drop(io);
        self.turn();
    }
}

impl Drop for Conn<'_> {
    fn drop(&mut self) {
        self.wire.end();
    }
}

// ----------------------------------------------------------------------------- the calls

/// A call of ApduStudio's library on the phone's reader.
enum Call {
    Connect(Share, Proto),
    Transmit(Vec<u8>, Sender),
    Reconnect(Disp),
    Disconnect(Disp),
    Control(u32, Vec<u8>),
}

/// What a call returned: an answer for a transmit.
type Returned = Result<Option<Vec<u8>>, Error>;

/// The calls, made one after another on a thread of their own, as the window's are: each
/// waits for the phone, while the harness gives the phone's lines. The person's Stop stops
/// the call in flight, as the window's does (`stall::stop_when`).
struct Calls {
    tx: Option<mpsc::Sender<Call>>,
    back: Receiver<Returned>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    in_flight: usize,
}

impl Calls {
    fn start(phones: Phones, reader: String, follow: bool) -> Calls {
        let (tx, calls) = mpsc::channel::<Call>();
        let (answer, back) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let pcsc = crate::reader::fake::FakeSystem::default();
            let mut system = (opener(pcsc.raw_opener(), phones))().expect("the readers");
            let mut card: Option<Box<dyn CardLink>> = None;
            for call in calls {
                let flag = stopped.clone();
                let r = stall::stop_when(
                    move || flag.load(Ordering::SeqCst),
                    || Self::call(&mut *system, &reader, &mut card, call, follow),
                );
                stopped.store(false, Ordering::SeqCst);
                if answer.send(r).is_err() {
                    break;
                }
            }
        });
        Calls {
            tx: Some(tx),
            back,
            stop,
            thread: Some(thread),
            in_flight: 0,
        }
    }

    fn call(
        system: &mut dyn crate::reader::CardSystem,
        reader: &str,
        card: &mut Option<Box<dyn CardLink>>,
        call: Call,
        follow: bool,
    ) -> Returned {
        if let Call::Connect(share, proto) = call {
            *card = Some(system.connect(reader, share, proto)?);
            return Ok(None);
        }
        if let Call::Disconnect(disp) = call {
            let l = card.take().expect("a connection to disconnect");
            return match l.disconnect(disp) {
                Ok(()) => Ok(None),
                Err((l, e)) => {
                    *card = Some(l);
                    Err(e)
                }
            };
        }
        let l = card.as_mut().expect("a connection");
        match call {
            Call::Transmit(apdu, sender) => {
                l.sent_by(sender);
                match crate::card::transmit_following(l.as_mut(), &apdu, ANSWER_MAX, follow).answer
                {
                    Ok((answer, _)) => Ok(Some(answer)),
                    Err(crate::card::ExchangeError::Reader(e))
                    | Err(crate::card::ExchangeError::Said(e, _)) => Err(e),
                    Err(e) => panic!("a call that didn't reach the reader: {e}"),
                }
            }
            Call::Reconnect(disp) => l.reconnect(Share::Shared, Proto::Any, disp).map(|()| None),
            Call::Control(code, data) => l.control(code, &data, 258).map(|_| None),
            Call::Connect(..) | Call::Disconnect(_) => unreachable!(),
        }
    }

    fn send(&mut self, call: Call) {
        self.tx
            .as_ref()
            .unwrap()
            .send(call)
            .expect("the calls' thread");
        self.in_flight += 1;
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ----------------------------------------------------------------------------- the replay

/// A transcript's replay: the PC's side as its setup says, the window's part included.
struct Replay<'a> {
    name: String,
    host: &'a Host,
    reach: &'a Reach,
    pc_name: String,
    /// The PC's fingerprint.
    pc: Fingerprint,
    /// The phone of `setup`, connection 1's.
    phone: Fingerprint,
    clock: Arc<Clock>,
    /// Raised when the person turns the listener off.
    stop: Arc<AtomicBool>,
    conns: BTreeMap<u64, Conn<'a>>,
    outboxes: BTreeMap<u64, Outbox>,
    /// Each connection's phone, by its last handshake.
    phones_of: BTreeMap<u64, Fingerprint>,
    asks: Receiver<Ask>,
    notes: Receiver<Notice>,
    /// The last question the window shows.
    question: Option<Ask>,
    told: Vec<Notice>,
    /// The paired phones, as the window's settings keep them.
    paired: Vec<Paired>,
    /// The window's last yes, for a phone that stops as it comes (`Notice::undo`).
    yes: Option<pairing::Before>,
    calls: Calls,
    /// The last call's number (§9.5).
    exchange: u64,
    pairing_used: bool,
}

impl<'a> Replay<'a> {
    fn at(&self, line: usize) -> String {
        format!("{}:{line}", self.name)
    }

    /// What every connection has to do now, twice: what one does may give another something
    /// to do (a new link replaces the phone's older one).
    fn turns(&mut self) {
        for _ in 0..2 {
            for conn in self.conns.values_mut() {
                conn.turn();
            }
            self.window();
        }
    }

    /// The window's part: what the connections tell the person, and ask.
    fn window(&mut self) {
        while let Ok(ask) = self.asks.try_recv() {
            self.question = Some(ask);
        }
        while let Ok(n) = self.notes.try_recv() {
            if let Some(phone) = n.forgotten {
                // As the window does: forgotten here as well (§4.4).
                self.paired.retain(|p| p.fingerprint != phone);
                self.host.phones.set_paired(&self.paired);
                self.host.pairings().forget(&phone);
            }
            if let Some(phone) = n.undo {
                let before = match self.yes.take() {
                    Some(b) if b.phone == phone => b,
                    _ => pairing::Before::new_phone(phone),
                };
                before.undo(&mut self.paired);
                self.host.phones.set_paired(&self.paired);
            }
            self.told.push(n);
        }
    }

    /// Waits, in real time, for what threads of the PC do, doing what is due meanwhile.
    fn until<T>(&mut self, what: &str, mut ready: impl FnMut(&mut Self) -> Option<T>) -> T {
        let end = Instant::now() + REAL_WAIT;
        loop {
            self.turns();
            if let Some(t) = ready(self) {
                return t;
            }
            assert!(Instant::now() < end, "{}: {what}", self.name);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn outbox(&mut self, conn: u64) -> Outbox {
        self.outboxes.entry(conn).or_default().clone()
    }

    fn phone_of(&self, conn: u64) -> Fingerprint {
        self.phones_of.get(&conn).copied().unwrap_or(self.phone)
    }

    // --------------------------------------------------------------------- lines

    /// The PC's message on `conn`: read, and compared.
    fn sent(&mut self, conn: u64, expected: &J, at: &str) {
        let out = self.outbox(conn);
        let bytes = self.until(
            &format!("{at}: the PC sent nothing on connection {conn}"),
            |_| out.pop(),
        );
        let got: J = serde_json::from_slice(&bytes).expect("the PC's message is JSON");
        if let Err(why) = same(expected, &got, "") {
            panic!("{at}: {why}\n  expected {expected}\n  sent     {got}");
        }
    }

    /// The phone's message on `conn`, given to its connection.
    fn phone_says(&mut self, conn: u64, message: &J, at: &str) {
        self.turns();
        let unread = self.outbox(conn).unread();
        assert!(
            unread.is_empty(),
            "{at}: the PC sent, before this line: {unread:?}"
        );
        let raw = serde_json::to_vec(message).unwrap();
        let now = self.clock.now();
        let c = self
            .conns
            .get_mut(&conn)
            .unwrap_or_else(|| panic!("{at}: no connection {conn}"));
        c.give(|c, cx| c.line(&raw, now, cx));
        self.turns();
    }

    // --------------------------------------------------------------------- events

    fn event(&mut self, line: &J, conn: u64, at: &str) {
        let name = line["event"].as_str().unwrap();
        if name.starts_with("phone.") {
            return;
        }
        match name {
            "tls" => self.tls(line, conn, at),
            "tcp" => {
                let ip: IpAddr = line["phone_address"].as_str().unwrap().parse().unwrap();
                let local = super::super::listener::is_local(ip);
                match line["result"].as_str().unwrap() {
                    "pc_refuses" => assert!(!local, "{at}: the PC takes {ip}"),
                    _ => assert!(local, "{at}: the PC refuses {ip}"),
                }
            }
            "oversized" => {
                assert_eq!(line["by"], "phone", "{at}: the PC never sends one");
                let c = self.conns.get_mut(&conn).expect("a connection");
                c.give(|c, cx| c.too_long(cx));
                self.turns();
            }
            "closed" => self.closed(line["by"].as_str().unwrap(), conn, at),
            "wait" => self.wait(line["ms"].as_u64().unwrap()),
            "pc.person.pair" => self.pair(line, at),
            "pc.person.close_pairing" => {
                self.host.pairings().close();
                self.turns();
            }
            "pc.person.approve" | "pc.person.refuse" => {
                self.turns();
                let ask = self
                    .question
                    .take()
                    .unwrap_or_else(|| panic!("{at}: no question in the window"));
                let now = self.clock.now();
                if name == "pc.person.refuse" {
                    ask.question.answer_at(None, now);
                } else {
                    // As the window does (`pair_answered`).
                    let mut paired = self.paired.clone();
                    let (kept, before) = pairing::keep(&mut paired, &ask.device, ask.fingerprint);
                    if ask.question.answer_at(Some(kept), now) {
                        self.yes = Some(before);
                        self.paired = paired;
                        self.host.phones.set_paired(&self.paired);
                    }
                }
                self.turns();
            }
            "pc.person.stop" => self.calls.stop.store(true, Ordering::SeqCst),
            "pc.person.forget" => {
                // As the window does (`drop_phones`).
                let phone = self.phone_of(conn);
                self.paired.retain(|p| p.fingerprint != phone);
                self.host.phones.set_paired(&self.paired);
                self.host.pairings().forget(&phone);
                self.turns();
            }
            "pc.person.listener_off" => {
                self.stop.store(true, Ordering::SeqCst);
                self.turns();
            }
            "pc.call.connect" => {
                let share = match line["share"].as_str().unwrap() {
                    "exclusive" => Share::Exclusive,
                    _ => Share::Shared,
                };
                let proto = match line["protocol"].as_str().unwrap() {
                    "t0" => Proto::T0,
                    "t1" => Proto::T1,
                    _ => Proto::Any,
                };
                self.calls.send(Call::Connect(share, proto));
            }
            "pc.call.transmit" => self.transmit(line),
            "pc.call.reconnect" => self.calls.send(Call::Reconnect(disposition(line))),
            "pc.call.disconnect" => self.calls.send(Call::Disconnect(disposition(line))),
            "pc.call.control" => {
                let code = u32::try_from(line["code"].as_u64().unwrap()).unwrap();
                let data = hex(line["data"].as_str().unwrap_or(""));
                self.calls.send(Call::Control(code, data));
            }
            "pc.call.returns" => self.returns(&line["result"], at),
            "pc.expect" => self.expect(line, conn, at),
            other => panic!("{at}: an event the harness doesn't know: {other}"),
        }
    }

    fn tls(&mut self, line: &J, conn: u64, at: &str) {
        let phone = cert(line["phone_cert"].as_str().unwrap());
        self.phones_of.insert(conn, phone);
        let now = self.clock.now();
        match line["result"].as_str().unwrap() {
            "ok" => {
                assert!(
                    self.host.accepts_at(&phone, now),
                    "{at}: the PC refuses the phone's certificate"
                );
                if let Some(old) = self.outboxes.get(&conn) {
                    let unread = old.unread();
                    assert!(
                        unread.is_empty(),
                        "{at}: unread on the last connection {conn}: {unread:?}"
                    );
                }
                self.conns.remove(&conn);
                let out = Outbox::default();
                self.outboxes.insert(conn, out.clone());
                let first_by = now + super::super::listener::Limits::SPEC.first_message;
                let wire = Arc::new(Wire::new(Io {
                    c: Connection::new(phone, first_by),
                    out: Played {
                        out,
                        clock: self.clock.clone(),
                    },
                    todo: Vec::new(),
                }));
                let course = Course::new(self.host, phone, self.stop.clone(), Unsettled::none());
                let cx = Live {
                    host: self.host,
                    reach: self.reach,
                    // The transcripts give no adapter: the PC's first address stands for it.
                    place: self
                        .reach
                        .addresses
                        .first()
                        .map_or_else(String::new, |a| self.reach.place(*a)),
                    pc: self.pc_name.clone(),
                    conn: CONNECTIONS.fetch_add(1, Ordering::Relaxed),
                };
                self.conns.insert(
                    conn,
                    Conn {
                        wire,
                        course,
                        cx,
                        open: true,
                    },
                );
                self.turns();
            }
            "pc_refuses" => assert!(
                !self.host.accepts_at(&phone, now),
                "{at}: the PC lets the phone finish its handshake"
            ),
            // The phone gives up during the handshake: the PC has no connection.
            _ => {}
        }
    }

    fn closed(&mut self, by: &str, conn: u64, at: &str) {
        let out = self.outbox(conn);
        match by {
            "pc" => {
                self.until(
                    &format!("{at}: the PC didn't close connection {conn}"),
                    |r| {
                        let open = r.conns.get(&conn).is_some_and(|c| c.open);
                        (!open && out.closed.load(Ordering::SeqCst)).then_some(())
                    },
                );
            }
            _ => {
                if by == "network" {
                    // What the PC wrote and the phone didn't read is lost.
                    out.dropped.store(true, Ordering::SeqCst);
                    out.sent.lock().unwrap().clear();
                }
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.give(|c, _| c.closed());
                }
                self.turns();
            }
        }
        let unread = out.unread();
        assert!(
            unread.is_empty(),
            "{at}: the PC sent more on connection {conn}: {unread:?}"
        );
        self.conns.remove(&conn);
    }

    /// The clock moves by `ms`; the timers that fall due meanwhile fire in their order.
    fn wait(&mut self, ms: u64) {
        let until = self.clock.now() + Duration::from_millis(ms);
        for _ in 0..10_000 {
            let next = self
                .conns
                .values()
                .filter(|c| c.open)
                .filter_map(|c| c.wire.io().c.deadline())
                .min();
            match next {
                Some(by) if by <= until => {
                    self.clock.set(by);
                    self.turns();
                }
                _ => {
                    self.clock.set(until);
                    self.turns();
                    return;
                }
            }
        }
        panic!("{}: a deadline that doesn't move", self.name);
    }

    fn pair(&mut self, line: &J, at: &str) {
        let token: [u8; 16] = hex(line["token"].as_str().unwrap()).try_into().unwrap();
        let offer = Offer {
            addresses: self.reach.addresses.clone(),
            port: self.reach.port,
            pc: self.pc,
            token,
            opened: self.clock.now(),
        };
        assert_eq!(
            offer.code_text(),
            line["shown"].as_str().unwrap(),
            "{at}: the QR code"
        );
        let now = self.clock.now();
        let mut pairings = self.host.pairings();
        pairings.offer(offer);
        if self.pairing_used {
            // Another phone paired with this token: the pairing is over.
            let other = Fingerprint([0xA5; 32]);
            let Turn::Ask { question, .. } = pairings.pair(other, &token, 0, now) else {
                panic!("{at}: the other phone isn't asked about");
            };
            assert!(pairings.answer(question, Some("Other phone".into()), now));
        }
        drop(pairings);
        self.turns();
    }

    fn transmit(&mut self, line: &J) {
        self.exchange = line["exchange"].as_u64().unwrap_or(self.exchange + 1);
        let origin = match line["from"].as_str().unwrap() {
            "agent" => Origin::Agent,
            "script" => Origin::Script,
            _ => Origin::Person,
        };
        let approved = line["approved"].as_bool().unwrap();
        let sender = Sender {
            origin,
            exchange: self.exchange,
            within: None,
            cleared: approved.then_some(crate::reader::Clearance::Approved),
        };
        // The settings' time for a command.
        let ms = line["timeout"].as_u64().unwrap();
        self.host
            .phones
            .set_timeout(Some(Duration::from_millis(ms)));
        let apdu = hex(line["apdu"].as_str().unwrap());
        self.calls.send(Call::Transmit(apdu, sender));
    }

    fn returns(&mut self, expected: &J, at: &str) {
        assert!(self.calls.in_flight > 0, "{at}: no call in flight");
        let got = self.until(&format!("{at}: the call didn't return"), |r| {
            r.calls.back.try_recv().ok()
        });
        self.calls.in_flight -= 1;
        match (expected.get("ok"), expected.get("error"), &got) {
            (Some(J::Bool(true)), _, Ok(None)) => {}
            (Some(J::String(answer)), _, Ok(Some(bytes))) => {
                assert_eq!(*bytes, hex(answer), "{at}: the answer");
            }
            (_, Some(J::String(code)), Err(e)) => {
                assert_eq!(crate::card::error_code(*e), code, "{at}: the error");
            }
            _ => panic!("{at}: expected {expected}, returned {got:?}"),
        }
    }

    fn expect(&mut self, line: &J, conn: u64, at: &str) {
        // What the README names, and nothing else: a check the harness doesn't know fails, as
        // an event it doesn't know does, rather than pass unchecked.
        for key in line.as_object().unwrap().keys() {
            assert!(
                ["event", "conn", "paired", "update", "asks"].contains(&key.as_str()),
                "{at}: a check the harness doesn't know: {key}"
            );
        }
        if let Some(asks) = line.get("asks") {
            for key in asks.as_object().unwrap().keys() {
                assert!(
                    ["device", "comparison"].contains(&key.as_str()),
                    "{at}: a check the harness doesn't know: asks.{key}"
                );
            }
        }
        self.turns();
        if let Some(paired) = line.get("paired") {
            let phone = self.phone_of(conn);
            assert_eq!(
                self.host.phones.is_paired(&phone),
                paired.as_bool().unwrap(),
                "{at}: paired"
            );
        }
        if let Some(update) = line.get("update") {
            assert_eq!(update, "apdustudio", "{at}");
            assert!(
                self.told
                    .iter()
                    .any(|n| n.update == Some(Update::ApduStudio)),
                "{at}: the person wasn't told to update ApduStudio: {:?}",
                self.told
            );
        }
        if let Some(asks) = line.get("asks") {
            let ask = self
                .question
                .as_ref()
                .unwrap_or_else(|| panic!("{at}: the window asks nothing"));
            assert_eq!(ask.device, asks["device"].as_str().unwrap(), "{at}: device");
            assert_eq!(
                ask.comparison,
                asks["comparison"].as_str().unwrap(),
                "{at}: comparison"
            );
        }
    }

    /// The file ended: the PC has sent nothing more, and no call is in flight.
    fn end(&mut self) {
        self.turns();
        assert_eq!(self.calls.in_flight, 0, "{}: a call in flight", self.name);
        for (conn, out) in &self.outboxes {
            let unread = out.unread();
            assert!(
                unread.is_empty(),
                "{}: the PC sent more on connection {conn}: {unread:?}",
                self.name
            );
        }
    }
}

fn disposition(line: &J) -> Disp {
    match line["disposition"].as_str().unwrap() {
        "reset" => Disp::Reset,
        "unpower" => Disp::PowerDown,
        "eject" => Disp::Eject,
        _ => Disp::Leave,
    }
}

/// Whether the PC's message matches the transcript's line (the README's "Comparing"): the
/// same fields, no more and no fewer, with equal values, but the loose ones, which each end
/// words or measures its own way.
fn same(expected: &J, got: &J, path: &str) -> Result<(), String> {
    match (expected, got) {
        (J::Object(e), J::Object(g)) => {
            let kind = e.get("type").and_then(J::as_str).unwrap_or("");
            for k in e.keys().chain(g.keys()) {
                let (Some(ev), Some(gv)) = (e.get(k), g.get(k)) else {
                    return Err(format!("{path}{k}: in one message only"));
                };
                let loose = match k.as_str() {
                    "text" => matches!(kind, "error" | "meaning"),
                    "app" => true,
                    "name" => path == "show.",
                    _ => false,
                };
                if loose {
                    if !gv.is_string() {
                        return Err(format!("{path}{k}: not a text"));
                    }
                    continue;
                }
                if k == "us" && ev.as_u64() != Some(0) {
                    if !gv.is_u64() {
                        return Err(format!("{path}{k}: not an integer"));
                    }
                    continue;
                }
                same(ev, gv, &format!("{path}{k}."))?;
            }
            Ok(())
        }
        (e, g) if e == g => Ok(()),
        (e, g) => Err(format!("{path}: {e} expected, {g} sent")),
    }
}

/// Replays one transcript, if the PC replays it.
fn replay(path: &Path) -> bool {
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(path).expect("a transcript");
    let lines: Vec<(usize, J)> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            let v = serde_json::from_str(l).unwrap_or_else(|e| panic!("{name}:{}: {e}", i + 1));
            (i + 1, v)
        })
        .collect();
    let header = &lines[0].1;
    let replayed = header["replay"]
        .as_array()
        .unwrap()
        .iter()
        .any(|end| end == "pc");
    if !replayed {
        return false;
    }
    let setup = &header["setup"]["pc"];
    let mut paired = Vec::new();
    for p in setup["paired_phones"].as_array().unwrap() {
        let fp: [u8; 32] = hex(p["fingerprint"].as_str().unwrap()).try_into().unwrap();
        pairing::add(&mut paired, p["device"].as_str().unwrap(), Fingerprint(fp));
    }
    let phones = Phones::default();
    phones.set_paired(&paired);
    phones.set_listening(true);
    let (asks_tx, asks) = mpsc::channel();
    let (notes_tx, notes) = mpsc::channel();
    let host = Host {
        phones: phones.clone(),
        pairings: Arc::default(),
        asks: asks_tx,
        notes: notes_tx,
        links: Links::default(),
    };
    let reach = Reach {
        port: u16::try_from(setup["port"].as_u64().unwrap()).unwrap(),
        addresses: setup["addresses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_str().unwrap().parse().unwrap())
            .collect(),
        places: Vec::new(),
    };
    let phone = cert(header["setup"]["phone"]["cert"].as_str().unwrap());
    let device = paired
        .iter()
        .find(|p| p.fingerprint == phone)
        .map_or("Pixel 6".to_string(), |p| p.device.clone());
    let follow = setup["follow_up"].as_bool().unwrap_or(false);
    let mut r = Replay {
        name: name.clone(),
        host: &host,
        reach: &reach,
        pc_name: setup["name"].as_str().unwrap().to_string(),
        pc: cert(setup["cert"].as_str().unwrap()),
        phone,
        clock: Arc::new(Clock {
            base: Instant::now(),
            nanos: AtomicU64::new(0),
        }),
        stop: Arc::new(AtomicBool::new(false)),
        conns: BTreeMap::new(),
        outboxes: BTreeMap::new(),
        phones_of: BTreeMap::new(),
        asks,
        notes,
        question: None,
        told: Vec::new(),
        paired,
        yes: None,
        calls: Calls::start(phones, reader_name(&device), follow),
        exchange: 0,
        pairing_used: setup["pairing_used"].as_bool().unwrap_or(false),
    };
    for (n, line) in &lines[1..] {
        let at = r.at(*n);
        let conn = line["conn"].as_u64().unwrap_or(1);
        if let Some(m) = line.get("pc") {
            r.sent(conn, m, &at);
        } else if let Some(m) = line.get("phone") {
            r.phone_says(conn, m, &at);
        } else if line.get("event").is_some() {
            r.event(line, conn, &at);
        }
    }
    r.end();
    true
}

/// Every transcript the PC replays, each in its own thread so that one that fails names
/// itself and the others still run.
#[test]
fn the_pc_replays_the_phone_link_s_transcripts() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder())
        .expect("tests/phone-link")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .filter(|p| p.file_stem().is_some_and(|s| s != "vectors"))
        .collect();
    files.sort();
    let mut failed = Vec::new();
    let mut replayed = 0;
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        match std::thread::spawn(move || replay(&path)).join() {
            Ok(true) => replayed += 1,
            Ok(false) => {}
            Err(_) => failed.push(name),
        }
    }
    assert!(
        failed.is_empty(),
        "transcripts that fail on the PC: {failed:?}"
    );
    // Version 1's: 57 of the 68. A file added is replayed as well.
    assert!(replayed >= 57, "{replayed} transcripts replayed");
}

/// The harness itself: a transcript the PC doesn't follow fails, whichever way a line differs
/// from what the PC does.
#[test]
fn a_transcript_the_pc_doesn_t_follow_fails() {
    let read = |name: &str| std::fs::read_to_string(folder().join(name)).unwrap();
    let keepalive = read("keepalive.jsonl");
    let link = read("link.jsonl");
    let pair = read("pair.jsonl");
    let wrong = [
        // A message's value.
        keepalive.replacen(
            r#"{"pc": {"type": "ping"}}"#,
            r#"{"pc": {"type": "bye", "reason": "silent"}}"#,
            1,
        ),
        // A field more than the PC sends.
        keepalive.replacen(
            r#"{"pc": {"type": "hello", "version": 2,"#,
            r#"{"pc": {"type": "hello", "extra": 1, "version": 2,"#,
            1,
        ),
        // A message the PC sends, left out.
        keepalive.replacen("{\"pc\": {\"type\": \"ping\"}}\n", "", 1),
        // What a call returns.
        link.replacen(
            r#"{"ok": "DF 20 01 2A 90 00"}"#,
            r#"{"ok": "DF 20 01 2B 90 00"}"#,
            1,
        ),
        link.replacen(r#"{"ok": "90 00"}"#, r#"{"error": "SCARD_E_TIMEOUT"}"#, 1),
        // The words of a command for the phone's screen.
        link.replacen(
            r#""reads": false, "from": "agent", "approved": true"#,
            r#""reads": false, "from": "agent", "approved": false"#,
            1,
        ),
        // A check of the PC the harness doesn't know, and one more in what the window asks.
        pair.replacen(
            r#"{"event": "pc.expect", "paired": true}"#,
            r#"{"event": "pc.expect", "paired": true, "linked": true}"#,
            1,
        ),
        pair.replacen(
            r#""asks": {"device": "#,
            r#""asks": {"code": "123456", "device": "#,
            1,
        ),
    ];
    let dir = std::env::temp_dir().join(format!("apdustudio-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (i, text) in wrong.into_iter().enumerate() {
        assert!(
            text != keepalive && text != link && text != pair,
            "case {i} changes nothing"
        );
        let path = dir.join(format!("wrong-{i}.jsonl"));
        std::fs::write(&path, text).unwrap();
        let replayed = std::thread::spawn(move || replay(&path)).join();
        assert!(replayed.is_err(), "case {i} passes");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
