// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Listening for phones: ApduStudio's only network access, off until the person turns it on
//! (the Phones dialog in the window, `--phones` in a terminal), and stopped when ApduStudio
//! closes.
//!
//! It listens on the private addresses of the PC's Wi-Fi and Ethernet adapters only, those the
//! pairing's code gives (`interfaces::local`), not on every interface: a VPN's, an overlay
//! network's or a virtual machine's adapter never listens. And it takes connections from local
//! addresses only (private IPv4 ranges, link-local, unique local IPv6, the loopback), a second
//! barrier to a relay through the internet, not proof against a tunnel. Each connection gets a
//! thread of its own, the TLS 1.3 handshake
//! (`tls`: only a paired phone's certificate gets through, or any while a pairing is open),
//! then the link's codec (`Serve`: `connection::serve`), which speaks the protocol
//! (`docs/phone-link.md`).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustls::{ServerConnection, StreamOwned};

use super::connection::{Links, Notice};
use super::interfaces::{self, Local};
use super::pairing::{Offer, Pairings};
use super::tls::{self, Fingerprint, Identity};
use super::Phones;

/// The port ApduStudio listens on unless the settings say another (`phone_port`): the one a
/// paired phone links to again. A port in use is said, and no other is tried.
pub const DEFAULT_PORT: u16 = 7816;

/// What ApduStudio says wherever it shows where it listens: the choice of adapters
/// (`interfaces`) can't tell a TAP-based VPN's adapter from an Ethernet one.
pub const VPN_CAVEAT: &str = "Only Wi-Fi and Ethernet adapters listen, but a TAP-based VPN's \
    adapter passes as Ethernet: if one named here is a VPN's, phones beyond this network may \
    reach ApduStudio through it.";

/// What the protocol allows a connection before it counts: its TLS handshake ends within
/// `handshake` of its start, its first message comes within `first_message` of the
/// handshake's end, and at most `unsettled` connections at a time haven't sent theirs (the
/// others are closed at once). Linked phones, which have, don't count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub handshake: Duration,
    pub first_message: Duration,
    pub unsettled: usize,
}

impl Limits {
    /// The phone link's (`docs/phone-link.md`): 5 s, 5 s, 4.
    pub const SPEC: Limits = Limits {
        handshake: Duration::from_secs(5),
        first_message: Duration::from_secs(5),
        unsettled: 4,
    };
}

/// How often the listening threads look whether to stop.
const POLL: Duration = Duration::from_millis(50);

/// Whether an address is local, as the phone link says (IPv4 only): in a private network
/// (RFC 1918) or link-local (169.254.0.0/16, RFC 3927); an IPv4-mapped IPv6 address by its
/// IPv4 address. No other: no other IPv6 address (a unique local one may be a VPN's), not
/// 100.64.0.0/10, which some VPNs use, nor the loopback, as a program on the PC is no phone.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| is_local(IpAddr::V4(v4))),
    }
}

/// The loopback, IPv4 or mapped: the tests' phones.
fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
    }
}

/// Where to listen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    /// The private addresses of the PC's Wi-Fi and Ethernet adapters (`interfaces::local`):
    /// phones on the network.
    Network,
    /// The loopback only (the tests: no firewall's prompt).
    Loopback,
}

/// A phone asks to pair: the person answers, in the window or the terminal (§4.2), with
/// `question.answer`. Whoever answers yes then keeps the phone in the settings, under the name
/// it answered (`pairing::add`, `Phones::set_paired`).
pub struct Ask {
    /// The name the phone gives, as it gave it: clean it before showing it.
    pub device: String,
    pub fingerprint: Fingerprint,
    /// The pairing's comparison value, which the phone shows too (§3.4).
    pub comparison: String,
    pub question: Question,
}

/// A question to the person about a phone asking to pair, while it waits for the answer: two
/// devices, wrong tokens, the 120 s, or another pairing end it unanswered.
#[derive(Clone)]
pub struct Question {
    pairings: Arc<Mutex<Pairings>>,
    number: u64,
}

impl Question {
    pub fn new(pairings: Arc<Mutex<Pairings>>, number: u64) -> Question {
        Question { pairings, number }
    }

    /// Whether it still waits for the person's answer.
    pub fn waits(&self) -> bool {
        self.pairings().asks(self.number, Instant::now())
    }

    /// The person's answer: the phone is to be kept as `kept`, or None for no. False when the
    /// question no longer waits: the phone is then not to be kept.
    pub fn answer(&self, kept: Option<String>) -> bool {
        self.answer_at(kept, Instant::now())
    }

    /// The person's answer at `now`: a transcript's replay brings its own time.
    pub fn answer_at(&self, kept: Option<String>, now: Instant) -> bool {
        self.pairings().answer(self.number, kept, now)
    }

    fn pairings(&self) -> std::sync::MutexGuard<'_, Pairings> {
        self.pairings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a connection reaches: the phones, the open pairing, the person.
#[derive(Clone)]
pub struct Host {
    pub phones: Phones,
    /// The pairings: the one open, the person's question, the last that succeeded.
    pub pairings: Arc<Mutex<Pairings>>,
    /// Where a phone's request to pair goes.
    pub asks: Sender<Ask>,
    /// Where what the connections tell the person, and the log, goes.
    pub notes: Sender<Notice>,
    /// The phones' links now, one per phone (§11.3).
    pub links: Links,
}

impl Host {
    /// Whether a phone with this certificate may finish its handshake: a paired one, or any
    /// while a pairing is open (its token then decides).
    fn accepts(&self, fp: &Fingerprint) -> bool {
        self.accepts_at(fp, Instant::now())
    }

    /// Whether it may at `now`: a transcript's replay brings its own time.
    pub(super) fn accepts_at(&self, fp: &Fingerprint, now: Instant) -> bool {
        self.phones.is_paired(fp) || self.pairings().is_open(now)
    }

    /// Whether a pairing is open now.
    pub fn pairing_open(&self) -> bool {
        self.pairings().is_open(Instant::now())
    }

    pub fn pairings(&self) -> std::sync::MutexGuard<'_, Pairings> {
        self.pairings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where a phone reaches this PC, as its `hello` says (§6.2): the port, and the addresses it
/// listens on, the likeliest first, each with its adapter's name for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    pub port: u16,
    pub addresses: Vec<IpAddr>,
    pub places: Vec<Local>,
}

impl Reach {
    /// Where a connection to `local`, this PC's end of it, came in, for the person: "Wi-Fi
    /// 192.168.1.20", or the address alone.
    pub fn place(&self, local: IpAddr) -> String {
        self.places
            .iter()
            .find(|l| l.ip == local)
            .map_or_else(|| local.to_string(), Local::to_string)
    }
}

/// A phone's connection once its handshake is done. The codec closes it unless its first
/// message has come whole by `first_message_by`, however it comes, and then calls
/// `unsettled.settle()`.
pub struct Accepted {
    pub tls: StreamOwned<ServerConnection, TcpStream>,
    pub peer: SocketAddr,
    /// The phone's certificate's fingerprint: a paired phone's, or one asking to pair.
    pub fingerprint: Fingerprint,
    /// Raised when ApduStudio stops listening: the codec ends the link.
    pub stop: Arc<AtomicBool>,
    /// When the first message must have come; the connection is closed otherwise.
    pub first_message_by: Instant,
    /// This connection's place among those that haven't sent their first message.
    pub unsettled: Unsettled,
    /// Where the phone reaches this PC.
    pub reach: Reach,
}

/// A connection's place among those that haven't sent their first message (`Limits`), given
/// back once it has (`settle`) or when it ends.
pub struct Unsettled(Option<Arc<AtomicUsize>>);

impl Unsettled {
    /// Takes a place, if fewer than `max` are taken.
    fn take(count: &Arc<AtomicUsize>, max: usize) -> Option<Unsettled> {
        count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < max).then_some(n + 1)
            })
            .ok()
            .map(|_| Unsettled(Some(count.clone())))
    }

    /// No place counted: a transcript's replay has no limit to keep.
    #[cfg(test)]
    pub fn none() -> Unsettled {
        Unsettled(None)
    }

    /// The first message came: the place is given back, and the link doesn't count any more.
    pub fn settle(&mut self) {
        if let Some(count) = self.0.take() {
            count.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

impl Drop for Unsettled {
    fn drop(&mut self) {
        self.settle();
    }
}

/// The link's codec: speaks the protocol on a connection until it ends.
pub type Serve = Arc<dyn Fn(Accepted, &Host) + Send + Sync>;

/// Listening for phones, until dropped.
pub struct Listener {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    port: u16,
    /// Where it listens: each address with its adapter's name.
    places: Vec<Local>,
    /// The connections that haven't sent their first message.
    unsettled: Arc<AtomicUsize>,
    host: Host,
}

impl Listener {
    /// Listens on `port` (0: one the system chooses), with ApduStudio's `identity`; each
    /// connection's link goes to `serve`. The phones are listed as readers meanwhile.
    pub fn start(
        bind: Bind,
        port: u16,
        identity: &Identity,
        host: Host,
        serve: Serve,
    ) -> Result<Listener, String> {
        Listener::start_with(bind, port, identity, host, serve, Limits::SPEC)
    }

    /// `start`, with other limits than the phone link's (the tests').
    pub fn start_with(
        bind: Bind,
        port: u16,
        identity: &Identity,
        host: Host,
        serve: Serve,
        limits: Limits,
    ) -> Result<Listener, String> {
        let said = |e: io::Error| match e.kind() {
            io::ErrorKind::AddrInUse => format!(
                "Port {port} is in use: another ApduStudio, or another program, listens on it. \
                 Close it, or choose another port in the settings (phone_port)."
            ),
            _ => format!("ApduStudio can't listen on port {port}: {e}"),
        };
        let (sockets, names) = match bind {
            Bind::Network => {
                let locals = interfaces::local()?;
                let ips: Vec<IpAddr> = locals.iter().map(|l| l.ip).collect();
                let names = locals.into_iter().map(|l| l.interface).collect();
                (listen_on(&ips, port).map_err(said)?, names)
            }
            Bind::Loopback => (loopback(port).map_err(said)?, Vec::new()),
        };
        let mut places = Vec::new();
        for (i, s) in sockets.iter().enumerate() {
            s.set_nonblocking(true).map_err(said)?;
            let at = s.local_addr().map_err(said)?;
            let interface: Option<&String> = names.get(i);
            places.push(Local {
                interface: interface.cloned().unwrap_or_else(|| "Loopback".into()),
                ip: at.ip(),
            });
        }
        let port = match sockets.first() {
            Some(s) => s.local_addr().map_err(said)?.port(),
            None => port,
        };
        let reach = Reach {
            port,
            addresses: places.iter().map(|l| l.ip).collect(),
            places: places.clone(),
        };
        let accept_host = host.clone();
        let config = tls::server_config(
            identity,
            Arc::new(move |fp: &Fingerprint| accept_host.accepts(fp)),
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let unsettled = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        for socket in sockets {
            let accept = Accept {
                config: config.clone(),
                host: host.clone(),
                serve: serve.clone(),
                stop: stop.clone(),
                unsettled: unsettled.clone(),
                limits,
                loopback: bind == Bind::Loopback,
                reach: reach.clone(),
            };
            let t = std::thread::Builder::new()
                .name("phones".into())
                .spawn(move || accept_loop(socket, accept))
                .map_err(|e| format!("ApduStudio can't listen for phones: {e}"))?;
            threads.push(t);
        }
        host.phones.set_listening(true);
        Ok(Listener {
            stop,
            threads,
            port,
            places,
            unsettled,
            host,
        })
    }

    /// How many connections haven't sent their first message yet.
    pub fn unsettled(&self) -> usize {
        self.unsettled.load(Ordering::Acquire)
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Where it listens: each address with its adapter's name, the default route's first.
    pub fn places(&self) -> &[Local] {
        &self.places
    }

    /// The addresses it listens on, with the port.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.places
            .iter()
            .map(|l| SocketAddr::new(l.ip, self.port))
            .collect()
    }
}

impl Drop for Listener {
    /// Stops listening; the links end, each with `bye` `closing` (§3.1), and the paired phones
    /// are no longer listed. It waits for the links to end, `LINKS_END` at most: when
    /// ApduStudio ends, its links' threads would end with it before their `bye`.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        let end = Instant::now() + LINKS_END;
        while self.host.links.count() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.host.phones.set_listening(false);
    }
}

/// How long stopping waits for the links to end: each sees the stop within 50 ms, sends `bye`
/// `closing`, and waits 1 s at most for the phone to close its end.
const LINKS_END: Duration = Duration::from_millis(1500);

/// A socket on each of `addresses`, on `port` (0: the one the system gives the first).
fn listen_on(addresses: &[IpAddr], port: u16) -> io::Result<Vec<TcpListener>> {
    if addresses.is_empty() {
        return Err(io::ErrorKind::AddrNotAvailable.into());
    }
    let mut out: Vec<TcpListener> = Vec::new();
    let mut port = port;
    for ip in addresses {
        let s = TcpListener::bind((*ip, port))?;
        port = s.local_addr()?.port();
        out.push(s);
    }
    Ok(out)
}

fn loopback(port: u16) -> io::Result<Vec<TcpListener>> {
    Ok(vec![TcpListener::bind((Ipv4Addr::LOCALHOST, port))?])
}

/// What each accepting thread holds.
struct Accept {
    config: Arc<rustls::ServerConfig>,
    host: Host,
    serve: Serve,
    stop: Arc<AtomicBool>,
    unsettled: Arc<AtomicUsize>,
    limits: Limits,
    /// Listening on the loopback (the tests): its peers are taken too.
    loopback: bool,
    reach: Reach,
}

fn accept_loop(socket: TcpListener, a: Accept) {
    let local = |ip: IpAddr| is_local(ip) || (a.loopback && is_loopback(ip));
    while !a.stop.load(Ordering::Relaxed) {
        let (stream, peer) = match socket.accept() {
            Ok(x) => x,
            Err(_) => {
                std::thread::sleep(POLL);
                continue;
            }
        };
        // Both ends local, or closed at once, before TLS: a second barrier, should the
        // choice of where to listen fail.
        let reached = stream.local_addr().map(|at| at.ip());
        if !local(peer.ip()) || !reached.is_ok_and(local) {
            drop(stream);
            continue;
        }
        // Too many that haven't sent their first message: this one is closed at once.
        let Some(place) = Unsettled::take(&a.unsettled, a.limits.unsettled) else {
            drop(stream);
            continue;
        };
        let (config, host, serve, stop, limits, reach) = (
            a.config.clone(),
            a.host.clone(),
            a.serve.clone(),
            a.stop.clone(),
            a.limits,
            a.reach.clone(),
        );
        let _ = std::thread::Builder::new()
            .name(format!("phone {peer}"))
            .spawn(move || {
                let shaken = handshake(stream, peer, config, stop, limits, place, reach);
                if let Some(accepted) = shaken {
                    serve(accepted, &host);
                }
            });
    }
}

/// The TLS handshake, within `limits.handshake` of its start whatever the peer sends, slowly
/// or not; None when it fails (a certificate refused, a peer that isn't a phone of ours, too
/// slow).
fn handshake(
    stream: TcpStream,
    peer: SocketAddr,
    config: Arc<rustls::ServerConfig>,
    stop: Arc<AtomicBool>,
    limits: Limits,
    unsettled: Unsettled,
    reach: Reach,
) -> Option<Accepted> {
    stream.set_nonblocking(false).ok()?;
    let _ = stream.set_nodelay(true);
    let mut conn = ServerConnection::new(config).ok()?;
    let mut sock = stream;
    let mut io = Deadline {
        sock: &mut sock,
        by: Instant::now() + limits.handshake,
    };
    while conn.is_handshaking() {
        if conn.complete_io(&mut io).is_err() {
            linger(&mut conn, &mut io);
            return None;
        }
    }
    let fingerprint = tls::peer_fingerprint(&conn)?;
    let first_message_by = Instant::now() + limits.first_message;
    sock.set_read_timeout(Some(limits.first_message)).ok()?;
    sock.set_write_timeout(Some(limits.first_message)).ok()?;
    Some(Accepted {
        tls: StreamOwned::new(conn, sock),
        peer,
        fingerprint,
        stop,
        first_message_by,
        unsettled,
        reach,
    })
}

/// The close of a failed handshake: the alert saying why (`access_denied` for a phone this PC
/// doesn't know) is sent, the sending side closed, and what the peer still sends read and
/// dropped until it closes too, for a second at most and never past the handshake's deadline.
/// Closed at once with bytes unread, the socket would be reset, and the phone would read the
/// reset, not the alert.
fn linger(conn: &mut ServerConnection, io: &mut Deadline<'_>) {
    while conn.wants_write() {
        if conn.write_tls(io).is_err() {
            return;
        }
    }
    let _ = io.sock.shutdown(Shutdown::Write);
    io.by = io.by.min(Instant::now() + Duration::from_secs(1));
    let mut sink = [0u8; 4096];
    while let Ok(1..) = io::Read::read(io, &mut sink) {}
}

/// A socket whose reads and writes end by `by`: each gets the time left as its time out, and
/// none starts once it is over. A peer that sends a byte now and then can't stretch it.
struct Deadline<'a> {
    sock: &'a mut TcpStream,
    by: Instant,
}

impl Deadline<'_> {
    fn left(&self) -> io::Result<Duration> {
        self.by
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl io::Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.sock.set_read_timeout(Some(left))?;
        self.sock.read(buf)
    }
}

impl io::Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.sock.set_write_timeout(Some(left))?;
        self.sock.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sock.flush()
    }
}

// ---------------------------------------------------------------------- listening

/// Listening as the window and `apdustudio-cli` do: ApduStudio's identity, kept beside the
/// settings, the paired phones, the listener and the pairing, until dropped.
pub struct Listening {
    listener: Listener,
    host: Host,
    identity: Identity,
    /// The phones' requests to pair, for the person to answer.
    pub asks: Receiver<Ask>,
    /// What the connections tell the person (the window's log pane, the terminal) and the
    /// log file.
    pub notes: Receiver<Notice>,
    /// The identity was made now: the first listening.
    pub new_identity: bool,
}

impl Listening {
    /// Listens on `port` for the phones `phones` lists as paired, with the identity kept in
    /// `identity_file` (made the first time; None: one for this run only), through `serve`.
    pub fn start(
        bind: Bind,
        port: u16,
        identity_file: Option<&Path>,
        phones: &Phones,
        serve: Serve,
    ) -> Result<Listening, String> {
        let (identity, new_identity) = match identity_file {
            Some(f) => Identity::load_or_create(f)?,
            None => (Identity::generate(crate::app::APP_NAME)?, true),
        };
        let (tx, asks) = mpsc::channel();
        let (told, notes) = mpsc::channel();
        let host = Host {
            phones: phones.clone(),
            pairings: Arc::default(),
            asks: tx,
            notes: told,
            links: Links::default(),
        };
        let listener = Listener::start(bind, port, &identity, host.clone(), serve)?;
        Ok(Listening {
            listener,
            host,
            identity,
            asks,
            notes,
            new_identity,
        })
    }

    /// Stops listening, as dropping it does, and says which phones were told `bye` `closing`
    /// (§3.1): the message went out before their link ended.
    pub fn stop(self) -> Vec<Fingerprint> {
        let Listening { listener, host, .. } = self;
        drop(listener);
        host.links.closed()
    }

    pub fn port(&self) -> u16 {
        self.listener.port()
    }

    /// The addresses it listens on, with the port: "192.168.1.20:7816".
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.listener.addresses()
    }

    /// Where it listens, each address with its adapter's name: "Wi-Fi 192.168.1.20".
    pub fn places(&self) -> Vec<String> {
        self.listener
            .places()
            .iter()
            .map(Local::to_string)
            .collect()
    }

    /// Where it listens, for the person: "Wi-Fi 192.168.1.20, port 7816", several adapters
    /// joined by commas.
    pub fn place(&self) -> String {
        format!("{}, port {}", self.places().join(", "), self.port())
    }

    /// ApduStudio's fingerprint, which a phone checks.
    pub fn fingerprint(&self) -> Fingerprint {
        self.identity.fingerprint
    }

    /// Opens a pairing, for two minutes: the offer whose code the person scans. One at a time:
    /// a new one closes the last.
    pub fn pair(&self) -> Result<Offer, String> {
        // Where it listens, and nowhere else.
        let addresses = self.addresses().iter().map(|a| a.ip()).collect();
        let offer = Offer::open(addresses, self.port(), self.fingerprint())?;
        self.host.pairings().offer(offer.clone());
        Ok(offer)
    }

    /// Closes the pairing, if one is open: a phone waiting for the person's answer is told no.
    pub fn stop_pairing(&self) {
        self.host.pairings().close();
    }

    /// Whether the pairing is still open: its two minutes aren't over, or a phone's question
    /// waits for the person.
    pub fn pairing_open(&self) -> bool {
        self.host.pairing_open()
    }

    /// The person forgot `phone`: the pairing that paired it, if it just did, no longer
    /// answers it `paired` again.
    pub fn forgot(&self, phone: &Fingerprint) {
        self.host.pairings().forget(phone);
    }

    /// Whether the phone with this fingerprint is linked.
    pub fn linked(&self, phone: &Fingerprint) -> bool {
        self.host.links.has(phone)
    }

    /// The pairings, as the connections see them.
    #[cfg(test)]
    pub fn pairings(&self) -> std::sync::MutexGuard<'_, Pairings> {
        self.host.pairings()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::mpsc;

    #[test]
    fn only_local_addresses_are_taken() {
        let local = [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.20",
            "169.254.10.1",
            "::ffff:192.168.1.20",
        ];
        // The phone link is IPv4 only; the loopback is no phone (the tests' listeners take it).
        let remote = [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "192.0.2.1",
            "127.0.0.1",
            "::1",
            "fe80::1",
            "fd12:3456::1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
            "ff02::1",
        ];
        for a in local {
            assert!(is_local(a.parse().unwrap()), "{a}");
        }
        for a in remote {
            assert!(!is_local(a.parse().unwrap()), "{a}");
        }
        // The addresses this PC listens on pass the peer check.
        if let Ok(kept) = interfaces::local() {
            assert!(kept.iter().all(|l| is_local(l.ip) && !l.ip.is_loopback()));
        }
    }

    /// A codec that does nothing: the connection ends after the handshake.
    fn no_codec() -> Serve {
        Arc::new(|_accepted: Accepted, _host: &Host| {})
    }

    /// A phone's side of the handshake, on the loopback.
    fn phone(port: u16, me: &Identity, pc: Fingerprint) -> io::Result<String> {
        let config = tls::client_config(me, pc).map_err(io::Error::other)?;
        let mut conn =
            rustls::ClientConnection::new(config, tls::server_name()).map_err(io::Error::other)?;
        let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut tls = rustls::Stream::new(&mut conn, &mut sock);
        tls.write_all(b"ping\n")?;
        let mut line = String::new();
        let mut byte = [0u8; 1];
        while tls.read(&mut byte)? == 1 && byte[0] != b'\n' {
            line.push(char::from(byte[0]));
        }
        Ok(line)
    }

    /// An echo in place of the codec: what the phone sent, with its fingerprint's start.
    fn echo() -> Serve {
        Arc::new(|mut a: Accepted, _host: &Host| {
            let mut byte = [0u8; 1];
            let mut line = Vec::new();
            while a.tls.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                line.push(byte[0]);
            }
            let reply = format!(
                "{} from {}\n",
                String::from_utf8_lossy(&line),
                a.fingerprint.short()
            );
            let _ = a.tls.write_all(reply.as_bytes());
            let _ = a.tls.flush();
        })
    }

    /// TLS 1.3 both ways: a paired phone gets through to the codec, another doesn't, nor any
    /// phone to a PC whose fingerprint isn't the one it paired with; while a pairing is open,
    /// any phone's certificate gets through (its token then decides).
    #[test]
    fn only_a_paired_phone_gets_past_the_handshake() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let paired = Identity::generate("Pixel 6").unwrap();
        let other = Identity::generate("Another").unwrap();
        let phones = Phones::default();
        phones.set_paired(&[super::super::pairing::Paired {
            device: "Pixel 6".into(),
            fingerprint: paired.fingerprint,
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }]);
        let (asks, _questions) = mpsc::channel();
        let host = Host {
            phones: phones.clone(),
            pairings: Arc::default(),
            asks,
            notes: mpsc::channel().0,
            links: Links::default(),
        };
        let l = Listener::start(Bind::Loopback, 0, &pc, host.clone(), echo()).unwrap();
        assert!(phones.listening());
        assert_eq!(phones.readers(), vec!["Phone Pixel 6 (NFC)".to_string()]);

        let said = phone(l.port(), &paired, pc.fingerprint).expect("a paired phone");
        assert_eq!(said, format!("ping from {}", paired.fingerprint.short()));
        assert!(phone(l.port(), &other, pc.fingerprint).is_err(), "unpaired");
        assert!(
            phone(l.port(), &paired, other.fingerprint).is_err(),
            "another PC"
        );

        host.pairings()
            .offer(Offer::open(Vec::new(), l.port(), pc.fingerprint).unwrap());
        assert!(phone(l.port(), &other, pc.fingerprint).is_ok(), "pairing");

        drop(l);
        assert!(!phones.listening());
        assert!(phones.readers().is_empty());
    }

    /// A phone the PC doesn't know reads why, the TLS alert access_denied, so the app can say
    /// "pair again" rather than "the link broke"; however soon it sends its first message.
    #[test]
    fn an_unknown_phone_reads_access_denied() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let stranger = Identity::generate("Another").unwrap();
        let (asks, _questions) = mpsc::channel();
        let host = Host {
            phones: Phones::default(),
            pairings: Arc::default(),
            asks,
            notes: mpsc::channel().0,
            links: Links::default(),
        };
        let l = Listener::start(Bind::Loopback, 0, &pc, host, echo()).unwrap();
        for _ in 0..20 {
            let e = phone(l.port(), &stranger, pc.fingerprint).unwrap_err();
            let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
            assert_eq!(
                tls,
                Some(&rustls::Error::AlertReceived(
                    rustls::AlertDescription::AccessDenied
                )),
                "{e}"
            );
        }
    }

    /// It listens on the addresses it is given, all on one port, and nowhere else; without an
    /// address on the local network it says so. A pairing's code gives where it listens.
    #[test]
    fn it_listens_on_the_local_addresses_only_and_the_code_gives_them() {
        let s = listen_on(&[IpAddr::from(Ipv4Addr::LOCALHOST)], 0).unwrap();
        assert_eq!(s.len(), 1);
        let at = s[0].local_addr().unwrap();
        assert_eq!(at.ip(), IpAddr::from(Ipv4Addr::LOCALHOST));
        assert_ne!(at.port(), 0);
        let e = listen_on(&[], 0).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AddrNotAvailable);

        let l = Listening::start(Bind::Loopback, 0, None, &Phones::default(), no_codec()).unwrap();
        assert!(l.addresses().iter().all(|a| a.ip().is_loopback()));
        assert!(l.addresses().iter().all(|a| a.port() == l.port()));
        let offer = l.pair().unwrap();
        let listened: Vec<IpAddr> = l.addresses().iter().map(|a| a.ip()).collect();
        assert_eq!(offer.addresses, listened);
        // "Loopback ::1, Loopback 127.0.0.1, port 50123": each address with its adapter.
        let place = l.place();
        assert!(place.contains("Loopback 127.0.0.1"), "{place}");
        assert!(place.ends_with(&format!(", port {}", l.port())), "{place}");
        assert_eq!(l.places().len(), l.addresses().len());
    }

    /// A phone that links and holds its link, until `stop`: its first message sent, its
    /// answer read.
    fn link(port: u16, me: &Identity, pc: Fingerprint) -> io::Result<impl Drop> {
        let config = tls::client_config(me, pc).map_err(io::Error::other)?;
        let conn =
            rustls::ClientConnection::new(config, tls::server_name()).map_err(io::Error::other)?;
        let sock = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut tls = StreamOwned::new(conn, sock);
        tls.write_all(b"hello\n")?;
        let mut answer = [0u8; 7];
        tls.read_exact(&mut answer)?;
        assert_eq!(&answer, b"linked\n");
        Ok(Held(tls))
    }

    struct Held<T>(#[allow(dead_code)] T);

    impl<T> Drop for Held<T> {
        fn drop(&mut self) {}
    }

    /// Whether the listener closed `sock`, within `within` of `since` (what it sent before is
    /// passed over).
    fn closed(sock: &mut TcpStream, since: Instant, within: Duration) -> bool {
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 512];
        let gone = loop {
            match sock.read(&mut buf) {
                Ok(0) => break true,
                Ok(_) => continue,
                Err(e) => {
                    break !matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    )
                }
            }
        };
        gone && since.elapsed() < within
    }

    /// A handshake ends by its deadline however slowly the peer sends; at most `unsettled`
    /// connections wait for their first message, and the next is closed at once; a linked
    /// phone, its first message sent, doesn't count, nor keeps another from linking.
    #[test]
    fn slow_peers_are_cut_off_and_never_hold_a_phone_out() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let paired = Identity::generate("Pixel 6").unwrap();
        let phones = Phones::default();
        phones.set_paired(&[super::super::pairing::Paired {
            device: "Pixel 6".into(),
            fingerprint: paired.fingerprint,
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }]);
        let (asks, _questions) = mpsc::channel();
        let host = Host {
            phones,
            pairings: Arc::default(),
            asks,
            notes: mpsc::channel().0,
            links: Links::default(),
        };
        // A codec that takes the first line as the first message, answers, and holds the link.
        let holds: Serve = Arc::new(|mut a: Accepted, _host: &Host| {
            let mut byte = [0u8; 1];
            let mut line = Vec::new();
            while a.tls.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                line.push(byte[0]);
            }
            if line.is_empty() {
                return;
            }
            a.unsettled.settle();
            let _ = a.tls.write_all(b"linked\n");
            let _ = a.tls.flush();
            while !a.stop.load(Ordering::Relaxed) {
                std::thread::sleep(POLL);
            }
        });
        let limits = Limits {
            handshake: Duration::from_millis(800),
            first_message: Duration::from_millis(800),
            unsettled: 2,
        };
        let l = Listener::start_with(Bind::Loopback, 0, &pc, host, holds, limits).unwrap();
        let settle_at = |n: usize| {
            let end = Instant::now() + Duration::from_secs(5);
            while l.unsettled() != n && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            l.unsettled()
        };

        // Three linked phones: none counts.
        let links: Vec<_> = (0..3)
            .map(|_| link(l.port(), &paired, pc.fingerprint).expect("linked"))
            .collect();
        assert_eq!(settle_at(0), 0);

        // Two slow peers: one silent, one sending a TLS record's header then a byte every
        // 100 ms. They take both places.
        let start = Instant::now();
        let mut silent = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port())).unwrap();
        let mut trickle = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port())).unwrap();
        let mut writer = trickle.try_clone().unwrap();
        let dripping = std::thread::spawn(move || {
            let _ = writer.write_all(&[0x16, 0x03, 0x01, 0x02, 0x00]);
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if writer.write_all(&[0]).is_err() {
                    break;
                }
            }
        });
        assert_eq!(settle_at(2), 2);

        // A third is closed at once.
        let mut third = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port())).unwrap();
        assert!(closed(&mut third, Instant::now(), Duration::from_secs(1)));

        // Both slow ones are cut off by the deadline, the dripping one too.
        assert!(closed(&mut silent, start, Duration::from_secs(3)));
        assert!(closed(&mut trickle, start, Duration::from_secs(3)));
        assert_eq!(settle_at(0), 0);
        dripping.join().unwrap();

        // A phone whose handshake ends but which sends nothing is cut off too.
        let config = tls::client_config(&paired, pc.fingerprint).unwrap();
        let mut conn = rustls::ClientConnection::new(config, tls::server_name()).unwrap();
        let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port())).unwrap();
        while conn.is_handshaking() {
            conn.complete_io(&mut sock).unwrap();
        }
        let shook = Instant::now();
        assert!(closed(&mut sock, shook, Duration::from_secs(3)));
        assert_eq!(settle_at(0), 0);

        // And another phone still links.
        let fourth = link(l.port(), &paired, pc.fingerprint).expect("linked");
        drop((links, fourth));
        drop(l);
    }

    /// A phone forgotten since it linked can't resume its last session: every handshake is a
    /// full one, its certificate checked against the phones paired now.
    #[test]
    fn a_forgotten_phone_can_t_resume_its_session() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let paired = Identity::generate("Pixel 6").unwrap();
        let phones = Phones::default();
        let pairing = super::super::pairing::Paired {
            device: "Pixel 6".into(),
            fingerprint: paired.fingerprint,
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        };
        phones.set_paired(std::slice::from_ref(&pairing));
        let (asks, _questions) = mpsc::channel();
        let host = Host {
            phones: phones.clone(),
            pairings: Arc::default(),
            asks,
            notes: mpsc::channel().0,
            links: Links::default(),
        };
        let l = Listener::start(Bind::Loopback, 0, &pc, host, echo()).unwrap();
        // One client configuration, with its sessions kept, for both connections.
        let config = tls::client_config(&paired, pc.fingerprint).unwrap();
        let ping = |config: &Arc<rustls::ClientConfig>| -> io::Result<String> {
            let mut conn = rustls::ClientConnection::new(config.clone(), tls::server_name())
                .map_err(io::Error::other)?;
            let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port()))?;
            sock.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut tls = rustls::Stream::new(&mut conn, &mut sock);
            tls.write_all(b"ping\n")?;
            let mut line = String::new();
            let mut byte = [0u8; 1];
            while tls.read(&mut byte)? == 1 && byte[0] != b'\n' {
                line.push(char::from(byte[0]));
            }
            Ok(line)
        };
        assert!(ping(&config).unwrap().starts_with("ping from"));
        // A phone offering to resume gets a full handshake.
        let mut conn = rustls::ClientConnection::new(config.clone(), tls::server_name()).unwrap();
        let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, l.port())).unwrap();
        while conn.is_handshaking() {
            conn.complete_io(&mut sock).unwrap();
        }
        assert_eq!(conn.handshake_kind(), Some(rustls::HandshakeKind::Full));
        drop((conn, sock));
        phones.set_paired(&[]);
        assert!(ping(&config).is_err(), "forgotten: no resumption");
        phones.set_paired(&[pairing]);
        assert!(ping(&config).unwrap().starts_with("ping from"));
    }

    #[test]
    fn a_port_in_use_is_said() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let (asks, _q) = mpsc::channel();
        let host = Host {
            phones: Phones::default(),
            pairings: Arc::default(),
            asks,
            notes: mpsc::channel().0,
            links: Links::default(),
        };
        let first = Listener::start(Bind::Loopback, 0, &pc, host.clone(), no_codec()).unwrap();
        let second = Listener::start(Bind::Loopback, first.port(), &pc, host, no_codec());
        let e = second.err().expect("in use");
        assert!(e.contains("is in use"), "{e}");
    }
}
