// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Listening for phones: ApduStudio's only network access, off until the person turns it on
//! (the Phones dialog in the window, `--phones` in a terminal), and stopped when ApduStudio
//! closes.
//!
//! The listener takes connections from local addresses only (private IPv4 ranges, link-local,
//! unique local IPv6, the loopback): a barrier to a relay through the internet, not proof
//! against a VPN or a tunnel. Each connection gets a thread of its own, the TLS 1.3 handshake
//! (`tls`: only a paired phone's certificate gets through, or any while a pairing is open),
//! then the link's codec (`Serve`), which speaks the protocol (`docs/phone-link.md`).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use rustls::{ServerConnection, StreamOwned};

use super::pairing::Offer;
use super::tls::{self, Fingerprint, Identity};
use super::Phones;

/// The port ApduStudio listens on unless the settings say another (`phone_port`): the one a
/// paired phone links to again. Provisional, until `docs/phone-link.md` v1 says.
pub const DEFAULT_PORT: u16 = 47_400;

/// How long a phone has to finish its TLS handshake.
pub const HANDSHAKE_TIME: Duration = Duration::from_secs(10);

/// The most connections served at once: phones, and attempts on their way.
pub const MAX_CONNECTIONS: usize = 8;

/// How often the listening threads look whether to stop.
const POLL: Duration = Duration::from_millis(50);

/// Whether a peer's address is on the local network: private IPv4 ranges (RFC 1918),
/// link-local, unique local IPv6 (fc00::/7), or the loopback (a USB link through adb, later).
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xFFC0) == 0xFE80 || (first & 0xFE00) == 0xFC00
        }
    }
}

/// The PC's addresses on the local network, for the pairing's code: those of the routes to
/// the internet (the interface a phone on the same network reaches), the IPv4 one first. None
/// is sent anywhere: a UDP socket "connected" only picks its route.
pub fn local_addresses() -> Vec<IpAddr> {
    let route = |bind: SocketAddr, to: SocketAddr| {
        let s = UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    // Documentation addresses (RFC 5737, RFC 3849): never answered, only routed.
    let v4 = route(
        (Ipv4Addr::UNSPECIFIED, 0).into(),
        (Ipv4Addr::new(192, 0, 2, 1), 9).into(),
    );
    let v6 = route(
        (Ipv6Addr::UNSPECIFIED, 0).into(),
        (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1), 9).into(),
    );
    [v4, v6]
        .into_iter()
        .flatten()
        .filter(|ip| is_local(*ip) && !ip.is_loopback())
        .collect()
}

/// Where to listen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    /// Every interface, IPv6 and IPv4: phones on the network.
    Network,
    /// The loopback only (the tests: no firewall's prompt).
    Loopback,
}

/// A phone asks to pair: the person answers, in the window or the terminal. Answering true
/// pairs it: whoever answers keeps it in the settings (`Phones::set_paired`) first.
pub struct Ask {
    /// The name the phone gives.
    pub device: String,
    pub fingerprint: Fingerprint,
    pub answer: Sender<bool>,
}

/// What a connection reaches: the phones, the open pairing, the person.
#[derive(Clone)]
pub struct Host {
    pub phones: Phones,
    /// The pairing open now, if any.
    pub offer: Arc<Mutex<Option<Offer>>>,
    /// Where a phone's request to pair goes.
    pub asks: Sender<Ask>,
}

impl Host {
    /// Whether a phone with this certificate may finish its handshake: a paired one, or any
    /// while a pairing is open (its token then decides).
    fn accepts(&self, fp: &Fingerprint) -> bool {
        self.phones.is_paired(fp)
            || self
                .offer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(Offer::open_now)
    }
}

/// A phone's connection once its handshake is done.
pub struct Accepted {
    pub tls: StreamOwned<ServerConnection, TcpStream>,
    pub peer: SocketAddr,
    /// The phone's certificate's fingerprint: a paired phone's, or one asking to pair.
    pub fingerprint: Fingerprint,
    /// Raised when ApduStudio stops listening: the codec ends the link.
    pub stop: Arc<AtomicBool>,
}

/// The link's codec: speaks the protocol on a connection until it ends.
pub type Serve = Arc<dyn Fn(Accepted, &Host) + Send + Sync>;

/// Listening for phones, until dropped.
pub struct Listener {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    port: u16,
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
        let sockets = listen(bind, port).map_err(|e| match e.kind() {
            io::ErrorKind::AddrInUse => format!(
                "Port {port} is in use: another ApduStudio, or another program, listens on it. \
                 Close it, or choose another port in the settings (phone_port)."
            ),
            _ => format!("ApduStudio can't listen on port {port}: {e}"),
        })?;
        let port = sockets
            .first()
            .and_then(|s| s.local_addr().ok())
            .map_or(port, |a| a.port());
        let accept_host = host.clone();
        let config = tls::server_config(
            identity,
            Arc::new(move |fp: &Fingerprint| accept_host.accepts(fp)),
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        for socket in sockets {
            let (stop, busy, host, serve, config) = (
                stop.clone(),
                busy.clone(),
                host.clone(),
                serve.clone(),
                config.clone(),
            );
            let t = std::thread::Builder::new()
                .name("phones".into())
                .spawn(move || accept_loop(socket, config, host, serve, stop, busy))
                .map_err(|e| format!("ApduStudio can't listen for phones: {e}"))?;
            threads.push(t);
        }
        host.phones.set_listening(true);
        Ok(Listener {
            stop,
            threads,
            port,
            host,
        })
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Listener {
    /// Stops listening; the links end, and the paired phones are no longer listed.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.host.phones.set_listening(false);
    }
}

/// The sockets to listen on: IPv6, then IPv4 where the IPv6 one doesn't take IPv4 as well
/// (Windows'); IPv4 alone without IPv6.
fn listen(bind: Bind, port: u16) -> io::Result<Vec<TcpListener>> {
    let (v6, v4): (IpAddr, IpAddr) = match bind {
        Bind::Network => (Ipv6Addr::UNSPECIFIED.into(), Ipv4Addr::UNSPECIFIED.into()),
        Bind::Loopback => (Ipv6Addr::LOCALHOST.into(), Ipv4Addr::LOCALHOST.into()),
    };
    let mut out = Vec::new();
    let mut port = port;
    match TcpListener::bind((v6, port)) {
        Ok(s) => {
            port = s.local_addr()?.port();
            out.push(s);
        }
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => return Err(e),
        Err(_) => {}
    }
    match TcpListener::bind((v4, port)) {
        Ok(s) => out.push(s),
        // A dual-stack IPv6 socket holds the IPv4 port too (Linux, macOS).
        Err(e) if e.kind() == io::ErrorKind::AddrInUse && !out.is_empty() => {}
        Err(e) if out.is_empty() => return Err(e),
        Err(_) => {}
    }
    for s in &out {
        s.set_nonblocking(true)?;
    }
    Ok(out)
}

fn accept_loop(
    socket: TcpListener,
    config: Arc<rustls::ServerConfig>,
    host: Host,
    serve: Serve,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicUsize>,
) {
    while !stop.load(Ordering::Relaxed) {
        let (stream, peer) = match socket.accept() {
            Ok(x) => x,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(POLL);
                continue;
            }
            Err(_) => {
                std::thread::sleep(POLL);
                continue;
            }
        };
        // Not from the local network, or too many at once: closed at once.
        if !is_local(peer.ip()) || busy.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            drop(stream);
            continue;
        }
        busy.fetch_add(1, Ordering::Relaxed);
        let (config, host, serve, stop, done) = (
            config.clone(),
            host.clone(),
            serve.clone(),
            stop.clone(),
            busy.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name(format!("phone {peer}"))
            .spawn(move || {
                if let Some(accepted) = handshake(stream, peer, config, stop) {
                    serve(accepted, &host);
                }
                done.fetch_sub(1, Ordering::Relaxed);
            });
        if spawned.is_err() {
            busy.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// The TLS handshake, within `HANDSHAKE_TIME`; None when it fails (a certificate refused, a
/// peer that isn't a phone of ours).
fn handshake(
    stream: TcpStream,
    peer: SocketAddr,
    config: Arc<rustls::ServerConfig>,
    stop: Arc<AtomicBool>,
) -> Option<Accepted> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(HANDSHAKE_TIME)).ok()?;
    stream.set_write_timeout(Some(HANDSHAKE_TIME)).ok()?;
    let _ = stream.set_nodelay(true);
    let mut conn = ServerConnection::new(config).ok()?;
    let mut sock = stream;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock).ok()?;
    }
    let fingerprint = tls::peer_fingerprint(&conn)?;
    Some(Accepted {
        tls: StreamOwned::new(conn, sock),
        peer,
        fingerprint,
        stop,
    })
}

/// The codec until protocol version 1 is written: the connection ends after the handshake.
pub fn no_codec() -> Serve {
    Arc::new(|_accepted: Accepted, _host: &Host| {})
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
        let host = Host {
            phones: phones.clone(),
            offer: Arc::new(Mutex::new(None)),
            asks: tx,
        };
        let listener = Listener::start(bind, port, &identity, host.clone(), serve)?;
        Ok(Listening {
            listener,
            host,
            identity,
            asks,
            new_identity,
        })
    }

    pub fn port(&self) -> u16 {
        self.listener.port()
    }

    /// ApduStudio's fingerprint, which a phone checks.
    pub fn fingerprint(&self) -> Fingerprint {
        self.identity.fingerprint
    }

    /// Opens a pairing, for two minutes: the offer whose code the person scans. One at a time:
    /// a new one closes the last.
    pub fn pair(&self) -> Result<Offer, String> {
        let offer = Offer::open(local_addresses(), self.port(), self.fingerprint())?;
        *self.offer() = Some(offer.clone());
        Ok(offer)
    }

    /// Closes the pairing, if one is open.
    pub fn stop_pairing(&self) {
        *self.offer() = None;
    }

    /// Whether the pairing is still open: none used its token, and its time isn't over.
    pub fn pairing_open(&self) -> bool {
        self.offer().as_ref().is_some_and(Offer::open_now)
    }

    fn offer(&self) -> std::sync::MutexGuard<'_, Option<Offer>> {
        self.host
            .offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
            "127.0.0.1",
            "::1",
            "fe80::1",
            "fd12:3456::1",
            "::ffff:192.168.1.20",
        ];
        let remote = [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "192.0.2.1",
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
        assert!(local_addresses().iter().all(|a| is_local(*a)));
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
        }]);
        let (asks, _questions) = mpsc::channel();
        let host = Host {
            phones: phones.clone(),
            offer: Arc::default(),
            asks,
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

        *host.offer.lock().unwrap() =
            Some(Offer::open(Vec::new(), l.port(), pc.fingerprint).unwrap());
        assert!(phone(l.port(), &other, pc.fingerprint).is_ok(), "pairing");

        drop(l);
        assert!(!phones.listening());
        assert!(phones.readers().is_empty());
    }

    #[test]
    fn a_port_in_use_is_said() {
        let pc = Identity::generate("ApduStudio").unwrap();
        let (asks, _q) = mpsc::channel();
        let host = Host {
            phones: Phones::default(),
            offer: Arc::default(),
            asks,
        };
        let first = Listener::start(Bind::Loopback, 0, &pc, host.clone(), no_codec()).unwrap();
        let second = Listener::start(Bind::Loopback, first.port(), &pc, host, no_codec());
        let e = second.err().expect("in use");
        assert!(e.contains("is in use"), "{e}");
    }
}
