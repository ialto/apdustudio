// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

use super::*;
use crate::reader::phone::listener::{Bind, Limits, Listener};
use crate::reader::phone::pairing::Paired;
use crate::reader::phone::pairing::{self, Offer, Pairings};
use crate::reader::phone::tls::{self, Identity};
use crate::reader::phone::Phones;
use std::cell::{Cell, RefCell};
use std::net::Ipv4Addr;
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;

// The phone's messages, as the transcripts in tests/phone-link write them.
const HELLO: &str = r#"{"type": "hello", "versions": [2], "app": "0.1.0", "device": "Pixel 6", "max_command": 65279, "extended": true}"#;
const HELLO_NEWER: &str = r#"{"type": "hello", "versions": [3, 4], "app": "0.1.0", "device": "Pixel 6", "max_command": 65279, "extended": true}"#;
const PAIR: &str = r#"{"type": "pair", "versions": [2], "app": "0.1.0", "device": "Pixel 6", "token": "3C 7A 19 E2 05 8B 41 D6 0F 93 27 AE 5C 18 F4 6B"}"#;
const READER: &str = r#"{"type": "reader", "state": "ready"}"#;
const CARD: &str = r#"{"type": "card", "state": "in", "card": 1041, "cause": "arrived", "tech": "A", "uid": "08 A1 23 45", "atr": "3B 84 80 01 41 50 44 55 05", "historical": "41 50 44 55", "atqa": "04 00", "sak": "20", "max_command": 65279, "extended": true}"#;
const RESPONSE_7: &str =
    r#"{"type": "response", "id": 7, "outcome": "ok", "answer": "90 00", "us": 5000}"#;
// The PC's hello, as the transcripts write it.
const PC_HELLO: &str = r#"{"type": "hello", "version": 2, "app": "1.5.0", "pc": "DESKTOP-1", "port": 7816, "addresses": ["192.168.1.20", "10.0.0.5"]}"#;

const PHONE: Fingerprint = Fingerprint([0xE0; 32]);
const STRANGER: Fingerprint = Fingerprint([0x5A; 32]);

/// The PC's side as the transcripts set it up: one paired phone, a pairing open or not, with
/// the transcripts' token; the person's answers.
struct Desk {
    paired: RefCell<Vec<(Fingerprint, String)>>,
    pairings: RefCell<Pairings>,
    /// The number of the connection whose lines are given now.
    conn: Cell<u64>,
    /// The questions to the person, by number, in order.
    asked: RefCell<Vec<u64>>,
}

/// The transcripts' token, and their PC's fingerprint.
const TOKEN: [u8; 16] = [
    0x3C, 0x7A, 0x19, 0xE2, 0x05, 0x8B, 0x41, 0xD6, 0x0F, 0x93, 0x27, 0xAE, 0x5C, 0x18, 0xF4, 0x6B,
];
const PC: Fingerprint = Fingerprint([0x90; 32]);

impl Desk {
    fn with(paired: Vec<(Fingerprint, String)>) -> Desk {
        Desk {
            paired: RefCell::new(paired),
            pairings: RefCell::default(),
            conn: Cell::new(1),
            asked: RefCell::default(),
        }
    }

    fn paired() -> Desk {
        Desk::with(vec![(PHONE, "Pixel 6".into())])
    }

    fn nobody() -> Desk {
        Desk::with(Vec::new())
    }

    /// A pairing open now, with the transcripts' token; the phone paired already.
    fn pairing() -> Desk {
        Desk::paired().opened()
    }

    /// A pairing open now, and no phone paired: the pairing transcripts' setup.
    fn open() -> Desk {
        Desk::nobody().opened()
    }

    fn opened(self) -> Desk {
        let desk = self;
        desk.pairings.borrow_mut().offer(Offer {
            addresses: vec!["192.168.1.20".parse().unwrap()],
            port: 7816,
            pc: PC,
            token: TOKEN,
            opened: Instant::now(),
        });
        desk
    }

    /// The person answers the last question at `now`, the window keeping the phone on a yes;
    /// whether it still waited.
    fn answer(&self, phone: Fingerprint, yes: bool, now: Instant) -> bool {
        let question = *self.asked.borrow().last().expect("a question");
        let kept = yes.then(|| "Pixel 6".to_string());
        let waited = self.pairings.borrow_mut().answer(question, kept, now);
        if waited && yes {
            self.paired.borrow_mut().push((phone, "Pixel 6".into()));
        }
        waited
    }

    /// What connection `conn` hears.
    fn hear(&self, conn: u64) -> Option<Told> {
        self.pairings.borrow_mut().hear(conn)
    }

    /// The lines that follow are connection `conn`'s.
    fn on(&self, conn: u64) -> &Desk {
        self.conn.set(conn);
        self
    }
}

impl Context for Desk {
    fn paired(&self, phone: &Fingerprint) -> Option<String> {
        self.paired
            .borrow()
            .iter()
            .find(|(f, _)| f == phone)
            .map(|(_, d)| d.clone())
    }

    fn pairing_open(&self, now: Instant) -> bool {
        self.pairings.borrow().is_open(now)
    }

    fn pair(&self, phone: &Fingerprint, _device: &str, token: &[u8; 16], now: Instant) -> PairTurn {
        let turn = self
            .pairings
            .borrow_mut()
            .pair(*phone, token, self.conn.get(), now);
        match turn {
            Turn::Ask {
                since, question, ..
            } => {
                self.asked.borrow_mut().push(question);
                PairTurn::Ask { since }
            }
            Turn::Retry { since } => PairTurn::Retry { since },
            Turn::Again { name } => PairTurn::Again { name },
            Turn::Wrong { third } => PairTurn::Wrong { third },
            Turn::TwoDevices => PairTurn::TwoDevices,
            Turn::NoPairing => PairTurn::NoPairing,
        }
    }

    fn withdraw(&self, phone: &Fingerprint) -> bool {
        self.pairings.borrow_mut().withdraw(self.conn.get(), phone)
    }

    fn welcome(&self, version: u64) -> Welcome {
        Welcome {
            version,
            app: "1.5.0".into(),
            pc: "DESKTOP-1".into(),
            port: 7816,
            addresses: vec!["192.168.1.20".into(), "10.0.0.5".into()],
        }
    }

    fn place(&self) -> String {
        "Wi-Fi 192.168.1.20".into()
    }
}

/// A connection of `phone` whose handshake ended at `t0`, with the phone link's 5 s.
fn after_handshake(phone: Fingerprint) -> (Connection, Instant) {
    let t0 = Instant::now();
    (Connection::new(phone, t0 + Duration::from_secs(5)), t0)
}

fn sent(dos: &[Do]) -> Vec<Pc> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Send(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn told(dos: &[Do]) -> Vec<Notice> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Tell(n) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// The `error` sent, its code and text.
fn error(dos: &[Do]) -> (Code, String) {
    match sent(dos).as_slice() {
        [Pc::Error(e)] => (e.code, e.text.clone()),
        other => panic!("one error, not {other:?}"),
    }
}

fn closes(dos: &[Do]) -> bool {
    dos.last() == Some(&Do::Close)
}

/// A line, given at `t`, to a connection.
fn give(c: &mut Connection, line: &str, t: Instant, desk: &Desk) -> Vec<Do> {
    c.line(line.as_bytes(), t, desk)
}

#[test]
fn the_first_message_comes_within_one_deadline() {
    let desk = Desk::paired();
    // silent-start: nothing within 5 s, and the PC closes, saying nothing.
    let (mut c, t0) = after_handshake(PHONE);
    assert_eq!(c.deadline(), Some(t0 + Duration::from_secs(5)));
    assert!(c.tick(t0 + Duration::from_millis(4999)).is_empty());
    let dos = c.tick(t0 + Duration::from_secs(5));
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");
    assert!(told(&dos)[0].say.is_none(), "for the log only");
    assert!(c.ended() && c.tick(t0 + Duration::from_secs(6)).is_empty());

    // A line that ends after the deadline is too late, however early it began.
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, HELLO, t0 + Duration::from_secs(5), &desk);
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");

    // Just in time: the deadline is lifted, and the place given back.
    let (mut c, t0) = after_handshake(PHONE);
    let t = t0 + Duration::from_millis(4999);
    let dos = give(&mut c, HELLO, t, &desk);
    assert_eq!(dos[0], Do::Settle);
    // The link's own deadline follows: its first ping.
    assert!(c.linked() && c.deadline() == Some(t + PING_AFTER));
}

#[test]
fn a_paired_phone_s_hello_gets_the_pc_s_and_the_link_begins() {
    let desk = Desk::paired();
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, HELLO, t0, &desk);
    // The connection becomes the phone's link before the PC's hello goes (§11.3).
    assert_eq!(dos[..2], [Do::Settle, Do::Link]);
    assert_eq!(
        sent(&dos),
        vec![codec::decode_pc(PC_HELLO.as_bytes()).unwrap()]
    );
    assert!(!closes(&dos));
    let log = &told(&dos)[0];
    assert_eq!(log.say, None);
    assert_eq!(
        log.log,
        "Pixel 6 linked: ApduStudio for Android 0.1.0, version 2 of the phone link."
    );
    // reader first, then the card; nothing to answer.
    assert_eq!(give(&mut c, READER, t0, &desk), first_reader());
    assert_eq!(give(&mut c, CARD, t0, &desk), vec![Do::Changed]);
    assert!(c.linked() && !c.ended());
    // The link is told once. Each change of the reader after it is told too, a connection open
    // or not, in the words connecting would give (§8.1): the reader goes from the PC, and comes
    // back. The same state again tells nothing.
    let said = |dos: Vec<Do>| -> Vec<Option<String>> {
        assert_eq!(dos.first(), Some(&Do::Changed));
        told(&dos).into_iter().map(|n| n.say).collect()
    };
    let away = r#"{"type": "reader", "state": "away"}"#;
    assert_eq!(
        said(give(&mut c, away, t0, &desk)),
        [Some(
            "Pixel 6's reader isn't there. The phone's app left the screen: bring it back to go \
             on."
            .to_string()
        )]
    );
    assert_eq!(said(give(&mut c, away, t0, &desk)), []);
    let nfc_off = r#"{"type": "reader", "state": "nfc_off"}"#;
    assert_eq!(
        said(give(&mut c, nfc_off, t0, &desk)),
        [Some(
            "Pixel 6's reader isn't there. The phone's NFC is off: turn it on in the phone's \
             settings."
                .to_string()
        )]
    );
    let stuck = r#"{"type": "reader", "state": "nfc_stuck"}"#;
    assert_eq!(
        said(give(&mut c, stuck, t0, &desk)),
        [Some(
            "Pixel 6's reader isn't there. The phone's NFC isn't answering: turn NFC off and on \
             in the phone's settings."
                .to_string()
        )]
    );
    assert_eq!(
        said(give(&mut c, READER, t0, &desk)),
        [Some("Pixel 6's reader is ready again.".to_string())]
    );
    assert_eq!(said(give(&mut c, READER, t0, &desk)), []);
    // Told, not a warning: the words say what to do, and the phone comes back by itself.
    let dos = give(&mut c, away, t0, &desk);
    assert!(matches!(&told(&dos)[..], [n] if !n.warning), "{dos:?}");

    // A link whose reader isn't ready says why, as connecting to it would.
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    let nfc_off = r#"{"type": "reader", "state": "nfc_off"}"#;
    assert_eq!(
        give(&mut c, nfc_off, t0, &desk),
        vec![
            Do::Changed,
            Do::Tell(Notice::say(
                "Pixel 6 linked over Wi-Fi 192.168.1.20. The phone's NFC is off: turn it on in \
                 the phone's settings."
                    .into(),
                false
            ))
        ]
    );

    // unknown-fields-from-phone: fields this end doesn't know are left aside.
    let (mut c, t0) = after_handshake(PHONE);
    let hello = HELLO.replace(r#""extended": true"#, r#""extended": true, "battery": 81"#);
    assert_eq!(sent(&give(&mut c, &hello, t0, &desk)).len(), 1);
    let reader = r#"{"type": "reader", "state": "ready", "antenna": "center"}"#;
    assert_eq!(give(&mut c, reader, t0, &desk), first_reader());

    // A paired phone links while a pairing is open as well.
    let (mut c, t0) = after_handshake(PHONE);
    assert!(matches!(
        sent(&give(&mut c, HELLO, t0, &Desk::pairing()))[..],
        [Pc::Hello(_)]
    ));
}

/// What a link's first `reader`, ready, gives: the reader changed, and the person told of the
/// link once, where it came in and the reader's state.
fn first_reader() -> Vec<Do> {
    vec![
        Do::Changed,
        Do::Tell(Notice::say(
            "Pixel 6 linked over Wi-Fi 192.168.1.20: its reader is ready.".into(),
            false,
        )),
    ]
}

/// The PC's hello at `t0`, then the phone's `reader`: a link.
fn linked_at(desk: &Desk) -> (Connection, Instant) {
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, desk);
    assert_eq!(give(&mut c, READER, t0, desk), first_reader());
    (c, t0)
}

#[test]
fn on_a_link_the_pc_pings_after_5_s_of_its_own_silence() {
    let desk = Desk::paired();
    let (mut c, t0) = linked_at(&desk);
    let ms = |n| t0 + Duration::from_millis(n);
    assert_eq!(c.deadline(), Some(ms(5000)));
    assert!(c.tick(ms(4999)).is_empty());
    assert_eq!(c.tick(ms(5000)), [Do::Send(Pc::Ping)]);
    assert!(c.tick(ms(5000)).is_empty(), "once");

    // keepalive: what comes doesn't put off the ping, which follows the PC's own silence; the
    // phone's pong keeps the link.
    let (mut c, t0) = linked_at(&desk);
    let ms = |n| t0 + Duration::from_millis(n);
    for n in 1..=4 {
        assert_eq!(give(&mut c, CARD, ms(n * 1000), &desk), vec![Do::Changed]);
        assert!(c.tick(ms(n * 1000)).is_empty());
    }
    assert_eq!(c.deadline(), Some(ms(5000)));
    assert_eq!(c.tick(ms(5000)), [Do::Send(Pc::Ping)]);
    assert!(give(&mut c, r#"{"type": "pong"}"#, ms(5040), &desk).is_empty());
    assert_eq!(c.deadline(), Some(ms(10_000)));
    assert_eq!(c.tick(ms(10_000)), [Do::Send(Pc::Ping)]);
    assert!(give(&mut c, r#"{"type": "pong"}"#, ms(10_040), &desk).is_empty());
    assert!(c.linked());
}

#[test]
fn a_link_on_which_nothing_came_for_12_s_ends_silent() {
    // silent-phone: pings at 5 s and 10 s, unanswered; at 12 s, bye silent.
    let desk = Desk::paired();
    let (mut c, t0) = linked_at(&desk);
    let ms = |n| t0 + Duration::from_millis(n);
    assert_eq!(c.tick(ms(5000)), [Do::Send(Pc::Ping)]);
    assert_eq!(c.tick(ms(10_000)), [Do::Send(Pc::Ping)]);
    assert_eq!(c.deadline(), Some(ms(12_000)));
    assert!(c.tick(ms(11_999)).is_empty());
    let dos = c.tick(ms(12_000));
    assert_eq!(sent(&dos), [Pc::Bye(Bye::Silent)]);
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some("The link to Pixel 6 ended: nothing came from the phone for 12 s.")
    );
    assert!(n.warning);
    assert!(closes(&dos) && c.ended() && c.deadline().is_none());
    assert!(c.tick(ms(20_000)).is_empty());

    // The 12 s run from the last line, whatever it was.
    let (mut c, t0) = linked_at(&desk);
    let ms = |n| t0 + Duration::from_millis(n);
    assert_eq!(c.tick(ms(5000)), [Do::Send(Pc::Ping)]);
    assert_eq!(give(&mut c, CARD, ms(9000), &desk), vec![Do::Changed]);
    assert_eq!(c.tick(ms(10_000)), [Do::Send(Pc::Ping)]);
    assert_eq!(c.tick(ms(15_000)), [Do::Send(Pc::Ping)]);
    assert_eq!(c.deadline(), Some(ms(20_000)));
    assert_eq!(c.tick(ms(20_000)), [Do::Send(Pc::Ping)]);
    assert_eq!(c.deadline(), Some(ms(21_000)));
    assert!(c.tick(ms(20_999)).is_empty());
    assert_eq!(sent(&c.tick(ms(21_000))), [Pc::Bye(Bye::Silent)]);
}

#[test]
fn a_new_link_of_the_same_phone_replaces_the_old() {
    // replaced: the old link hears bye replaced, and closes.
    let desk = Desk::paired();
    let (mut old, _) = linked_at(&desk);
    let dos = old.replaced();
    assert_eq!(sent(&dos), [Pc::Bye(Bye::Replaced)]);
    assert_eq!(told(&dos)[0].say, None, "for the log only");
    assert!(closes(&dos) && old.ended());
    assert!(old.replaced().is_empty());

    // The links: one per phone; a new one flags the old, which leaves the new in place when it
    // ends.
    let links = Links::default();
    let (a, b) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    links.link(PHONE, &a);
    links.link(PHONE, &a);
    assert!(!a.load(Ordering::Relaxed), "a link doesn't replace itself");
    links.link(STRANGER, &Arc::new(AtomicBool::new(false)));
    links.link(PHONE, &b);
    assert!(a.load(Ordering::Relaxed) && !b.load(Ordering::Relaxed));
    assert_eq!(links.count(), 2);
    links.gone(&PHONE, &a);
    assert_eq!(links.count(), 2);
    links.gone(&PHONE, &b);
    assert_eq!(links.count(), 1);
}

#[test]
fn the_versions_are_judged_first_and_the_person_told_what_to_update() {
    // version-phone-newer.
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, HELLO_NEWER, t0, &Desk::paired());
    let Pc::Error(e) = &sent(&dos)[0] else {
        panic!("{dos:?}")
    };
    assert_eq!(e.code, Code::Version);
    assert_eq!(e.versions, Some(vec![2]));
    assert_eq!(
        e.text,
        "ApduStudio speaks version 2 of the phone link; this phone's app needs 3 or 4: update \
         ApduStudio."
    );
    let n = &told(&dos)[0];
    assert_eq!(n.update, Some(Update::ApduStudio));
    assert!(n.warning);
    assert_eq!(
        n.say.as_deref(),
        Some(
            "ApduStudio speaks version 2 of the phone link; Pixel 6's app needs 3 or 4: update \
             ApduStudio."
        )
    );
    assert!(closes(&dos) && c.ended());

    // Before the phone: a device this PC doesn't keep, during a pairing, hears of versions
    // too. The person reads of "the phone asking to pair", not of the name it gives itself,
    // which goes to the log file only, cleaned.
    let (mut c, t0) = after_handshake(STRANGER);
    let pair = PAIR
        .replace("[2]", "[4]")
        .replace("Pixel 6", "Pixel\u{202E} 8");
    let dos = give(&mut c, &pair, t0, &Desk::pairing());
    assert_eq!(error(&dos).0, Code::Version);
    assert!(!dos.contains(&Do::Link));
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some(
            "ApduStudio speaks version 2 of the phone link; the app of the phone asking to pair \
             needs 4: update ApduStudio."
        )
    );
    assert_eq!((n.warning, n.update), (true, Some(Update::ApduStudio)));
    assert_eq!(
        n.log,
        format!(
            "A device this PC doesn't keep (fingerprint {}), which gives its name as Pixel 8: {}",
            STRANGER.short(),
            n.say.as_deref().unwrap()
        )
    );
    // Outside a pairing (a phone forgotten since its handshake), the log file alone.
    let (mut c, t0) = after_handshake(STRANGER);
    let dos = give(&mut c, &pair, t0, &Desk::paired());
    let n = &told(&dos)[0];
    assert_eq!((n.say.as_deref(), n.warning, n.update), (None, false, None));
    assert!(n.log.ends_with("No pairing is open."), "{}", n.log);
    assert_eq!(error(&dos).0, Code::Version);

    // The versions are read before the rest, which a later version may write otherwise:
    // fields gone, of another type, too long.
    for line in [
        r#"{"type": "hello", "versions": [3]}"#,
        r#"{"type": "hello", "versions": [3], "app": 2, "device": ["Pixel", 6], "extended": "yes"}"#,
        r#"{"type": "pair", "versions": [3], "device": "Pixel 6", "token": {"code": 7}}"#,
    ] {
        let (mut c, t0) = after_handshake(PHONE);
        let dos = give(&mut c, line, t0, &Desk::paired());
        assert_eq!(error(&dos).0, Code::Version, "{line}");
        assert_eq!(told(&dos)[0].update, Some(Update::ApduStudio), "{line}");
    }
    // A stranger without a readable name: the log says none.
    let (mut c, t0) = after_handshake(STRANGER);
    let dos = give(
        &mut c,
        r#"{"type": "pair", "versions": [3], "device": 6}"#,
        t0,
        &Desk::pairing(),
    );
    let log = &told(&dos)[0].log;
    assert!(log.contains("): ApduStudio speaks"), "{log}");
    // With a version in common, the message is read whole: what it lacks is a protocol
    // error. Versions that can't be read are one too.
    for line in [
        r#"{"type": "hello", "versions": [2]}"#,
        r#"{"type": "hello", "versions": [2, 3], "app": 2, "device": "Pixel 6"}"#,
        r#"{"type": "hello", "versions": "2", "app": "0.1.0", "device": "Pixel 6"}"#,
        r#"{"type": "hello", "versions": [], "app": "0.1.0", "device": "Pixel 6"}"#,
        r#"{"type": "hello", "versions": [2], "versions": [2]}"#,
    ] {
        let (mut c, t0) = after_handshake(PHONE);
        let dos = give(&mut c, line, t0, &Desk::paired());
        assert_eq!(error(&dos).0, Code::Protocol, "{line}");
    }

    assert_eq!(listed(&[3, 2, 2]), "2 or 3");
    assert_eq!(listed(&[1, 2, 3]), "1, 2 or 3");
    assert_eq!(listed(&[7]), "7");
    assert_eq!(version_word(&[2, 2]), "version");
    assert_eq!(version_word(&[2, 3]), "versions");
}

#[test]
fn the_phone_is_judged_by_the_connection_s_key_at_its_first_message() {
    let not_paired = |desk: &Desk, phone: Fingerprint, line: &str| {
        let (mut c, t0) = after_handshake(phone);
        let dos = give(&mut c, line, t0, desk);
        assert_eq!(
            error(&dos),
            (Code::NotPaired, "This PC doesn't know this phone.".into()),
            "{line}"
        );
        assert!(closes(&dos));
        assert!(told(&dos)[0].say.is_none(), "for the log only");
    };
    // pair-unknown-hello: during a pairing, a device the PC doesn't keep may send pair only.
    not_paired(&Desk::pairing(), STRANGER, HELLO);
    not_paired(&Desk::pairing(), STRANGER, READER);
    // Outside a pairing, such a device, which the handshake should have refused, gets
    // not_paired whatever it sends, pair included.
    for line in [HELLO, PAIR, READER, CARD] {
        not_paired(&Desk::paired(), STRANGER, line);
    }
    // A phone forgotten since its handshake is judged as it is now.
    not_paired(&Desk::nobody(), PHONE, HELLO);

    // pair-expired-paired: a phone the PC keeps asks to pair, no pairing open.
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, PAIR, t0, &Desk::paired());
    assert_eq!(
        error(&dos),
        (
            Code::NoPairing,
            "ApduStudio has no pairing open: the code expired, was used, or its dialog was \
             closed."
                .into()
        )
    );
    assert!(closes(&dos));

    // A paired phone's first message is pair or hello.
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, READER, t0, &Desk::paired());
    assert_eq!(
        error(&dos),
        (
            Code::Protocol,
            "reader: a connection's first message is pair or hello.".into()
        )
    );
}

// The PC's paired, as the transcripts write it, and a pair with another token.
const PC_PAIRED: &str = r#"{"type": "paired", "version": 2, "app": "1.5.0", "pc": "DESKTOP-1", "port": 7816, "addresses": ["192.168.1.20", "10.0.0.5"]}"#;
const PAIR_WRONG: &str = r#"{"type": "pair", "versions": [2], "app": "0.1.0", "device": "Pixel 6", "token": "91 0B 44 D7 6E 02 B8 3A C5 71 E9 0D 26 8F 4A B3"}"#;

fn secs(t0: Instant, s: u64) -> Instant {
    t0 + Duration::from_secs(s)
}

/// A connection of `phone` that sent `PAIR` at `t`, on `desk`'s connection `conn`: the person
/// is asked.
fn asking(desk: &Desk, conn: u64, phone: Fingerprint, t: Instant) -> Connection {
    let mut c = Connection::new(phone, t + Duration::from_secs(5));
    let dos = give(&mut c, PAIR, t, desk.on(conn));
    assert_eq!(dos[0], Do::Settle);
    assert!(sent(&dos).is_empty() && !closes(&dos), "{dos:?}");
    assert!(c.asking());
    c
}

/// pair: the person is asked, and accepts; the PC sends paired, and the link goes on.
#[test]
fn a_phone_pairs_once_the_person_accepts() {
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c = asking(&desk, 1, PHONE, t0);
    assert_eq!(
        told(&give(
            &mut Connection::new(PHONE, secs(t0, 5)),
            PAIR,
            t0,
            &Desk::open()
        ))[0]
            .log,
        "A phone that calls itself \"Pixel 6\" (fingerprint E0E0:E0E0) asks to pair: the person \
         is asked."
            .replace("E0E0:E0E0", &PHONE.short())
    );
    // No ping before the link (§11.1): the answer's 120 s only.
    assert_eq!(c.deadline(), Some(secs(t0, 120)));
    assert!(c.tick(secs(t0, 5)).is_empty() && c.tick(secs(t0, 12)).is_empty());
    assert_eq!(desk.hear(1), None);
    assert!(desk.answer(PHONE, true, secs(t0, 20)));
    let told_ = desk.hear(1).expect("the answer");
    let dos = c.heard(told_, secs(t0, 20), &desk);
    assert_eq!(dos[0], Do::Link);
    assert_eq!(
        sent(&dos),
        vec![codec::decode_pc(PC_PAIRED.as_bytes()).unwrap()]
    );
    assert_eq!(
        told(&dos)[0].log,
        "Pixel 6 paired and linked: ApduStudio for Android 0.1.0, version 2 of the phone link."
    );
    assert_eq!(told(&dos)[0].linked, Some(PHONE));
    assert!(c.linked() && !closes(&dos));
    assert_eq!(c.deadline(), Some(secs(t0, 20) + PING_AFTER));
    assert_eq!(give(&mut c, READER, secs(t0, 21), &desk), first_reader());
    assert_eq!(give(&mut c, CARD, secs(t0, 21), &desk), vec![Do::Changed]);
    // The pairing is over.
    assert!(!desk.pairing_open(secs(t0, 21)));

    // A phone the PC keeps may pair again, while a pairing is open (§4.2).
    let desk = Desk::pairing();
    let _ = asking(&desk, 1, PHONE, t0);

    // A yes taken just before the question's end, heard after it: the phone is paired, not
    // told no_answer, as the PC keeps it.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, true, t0 + Duration::from_millis(119_990)));
    let dos = c.due(secs(t0, 120) + POLL, || desk.hear(1), &desk);
    assert_eq!(dos[0], Do::Link, "{dos:?}");
    assert!(matches!(sent(&dos)[..], [Pc::Paired(_)]));
    // Nothing to hear: the deadline.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let dos = c.due(secs(t0, 120), || desk.hear(1), &desk);
    assert_eq!(error(&dos).0, Code::NoAnswer);
    assert!(
        c.due(secs(t0, 121), || desk.hear(1), &desk).is_empty(),
        "closed"
    );
}

/// pair-refused, pair-no-answer: either ends the pairing, and the connection.
#[test]
fn the_person_refuses_or_doesn_t_answer() {
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, false, t0));
    let dos = c.heard(desk.hear(1).unwrap(), t0, &desk);
    assert_eq!(
        error(&dos),
        (
            Code::Refused,
            "The person at the PC refused to pair this phone.".into()
        )
    );
    assert!(closes(&dos) && c.ended());
    assert!(!desk.pairing_open(t0));

    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    assert!(c.tick(t0 + Duration::from_millis(119_999)).is_empty());
    let dos = c.tick(secs(t0, 120));
    assert_eq!(
        error(&dos),
        (
            Code::NoAnswer,
            "Nobody answered in ApduStudio's window within two minutes.".into()
        )
    );
    let n = &told(&dos)[0];
    assert_eq!(n.say.as_deref(), Some("Nobody answered: pairing stopped."));
    assert!(n.warning && closes(&dos));
    assert!(!desk.answer(PHONE, true, secs(t0, 120)), "too late");
    assert!(!desk.pairing_open(secs(t0, 120)));

    // Closing the pairing while the person is asked: no yes.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    desk.pairings.borrow_mut().close();
    let dos = c.heard(desk.hear(1).unwrap(), t0, &desk);
    assert_eq!(error(&dos).0, Code::Refused);
}

/// pair-retry, pair-retry-after-accept: the same key again is the same phone.
#[test]
fn the_same_phone_trying_again_is_answered_once() {
    // The connection drops while the person is asked: the question stays, and the phone's
    // new connection waits for the answer, its 120 s from the first pair.
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    let dos = c1.closed();
    assert!(sent(&dos).is_empty() && closes(&dos));
    assert!(told(&dos)[0].log.contains("the question stays"));
    let mut c2 = asking(&desk, 2, PHONE, secs(t0, 1));
    assert_eq!(c2.deadline(), Some(secs(t0, 120)));
    assert!(desk.answer(PHONE, true, secs(t0, 2)));
    let dos = c2.heard(desk.hear(2).unwrap(), secs(t0, 2), &desk);
    assert!(matches!(sent(&dos)[..], [Pc::Paired(_)]));

    // The older connection, still open, closes saying nothing.
    let desk = Desk::open();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    let _c2 = asking(&desk, 2, PHONE, secs(t0, 1));
    let dos = c1.heard(desk.hear(1).unwrap(), secs(t0, 1), &desk);
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");

    // The person accepted, and paired was lost with the connection: the same pair, within
    // 120 s, gets paired at once, with no question.
    let desk = Desk::open();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, true, secs(t0, 1)));
    let _ = c1.closed();
    let mut c2 = Connection::new(PHONE, secs(t0, 7));
    let dos = give(&mut c2, PAIR, secs(t0, 2), desk.on(2));
    assert_eq!(dos[..2], [Do::Settle, Do::Link]);
    assert_eq!(
        sent(&dos),
        vec![codec::decode_pc(PC_PAIRED.as_bytes()).unwrap()]
    );
    assert_eq!(desk.asked.borrow().len(), 1, "asked once");
    assert!(c2.linked());

    // The PC doesn't keep it yet (or no longer), and a pairing is open: it is linked under
    // the name the person's answer kept, not a name of none.
    let desk = Desk::open();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, true, secs(t0, 1)));
    let _ = c1.closed();
    desk.paired.borrow_mut().clear();
    let desk = desk.opened();
    let mut c2 = Connection::new(PHONE, secs(t0, 7));
    let dos = give(&mut c2, PAIR, secs(t0, 2), desk.on(2));
    assert!(matches!(sent(&dos)[..], [Pc::Paired(_)]));
    assert!(
        told(&dos)[0].log.starts_with("Pixel 6 paired and linked"),
        "{}",
        told(&dos)[0].log
    );
    // Forgotten: the token no longer pairs it again; the open pairing (here, with the same
    // token) asks the person.
    let desk = Desk::open();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, true, secs(t0, 1)));
    let _ = c1.closed();
    desk.paired.borrow_mut().clear();
    desk.pairings.borrow_mut().forget(&PHONE);
    let desk = desk.opened();
    let mut c2 = Connection::new(PHONE, secs(t0, 7));
    let dos = give(&mut c2, PAIR, secs(t0, 2), desk.on(2));
    assert!(sent(&dos).is_empty() && c2.asking(), "{dos:?}");
    assert_eq!(desk.asked.borrow().len(), 2, "asked again");
}

/// pair-two-devices: both connections get pairing_stopped, and both ends say so.
#[test]
fn a_second_device_with_the_code_stops_the_pairing() {
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    let mut c2 = Connection::new(STRANGER, secs(t0, 5));
    let dos = give(&mut c2, PAIR, t0, desk.on(2));
    let stopped = (
        Code::PairingStopped,
        "Two devices tried to pair with this code.".to_string(),
    );
    assert_eq!(error(&dos), stopped);
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some("Two devices tried to pair with this code. Pairing stopped: start again.")
    );
    assert!(n.warning && closes(&dos));
    let dos = c1.heard(desk.hear(1).unwrap(), t0, &desk);
    assert_eq!(error(&dos), stopped);
    assert!(closes(&dos));
    assert!(!desk.answer(PHONE, true, t0), "the question is withdrawn");
    assert!(!desk.pairing_open(t0));
}

/// The phone stops (bye, error, or something the PC can't read) as the person accepts, before
/// its connection heard the yes: the phone wins, as no `paired` carried the yes, and the
/// window is to take the yes back.
#[test]
fn a_phone_that_stops_as_the_person_accepts_is_not_paired() {
    let t0 = Instant::now();
    let lines = [
        r#"{"type": "bye", "reason": "stopped"}"#,
        r#"{"type": "error", "code": "protocol", "text": "Line too long"}"#,
        READER,
    ];
    for line in lines {
        let desk = Desk::open();
        let mut c = asking(&desk, 1, PHONE, t0);
        assert!(desk.answer(PHONE, true, secs(t0, 1)), "kept by the window");
        let dos = give(&mut c, line, secs(t0, 1), &desk);
        assert!(closes(&dos), "{dos:?}");
        assert!(
            !sent(&dos).iter().any(|m| matches!(m, Pc::Paired(_))),
            "{line}"
        );
        let n = &told(&dos)[0];
        assert_eq!(n.undo, Some(PHONE), "{line}");
        assert!(n.warning);
        let say = n.say.as_deref().unwrap();
        assert!(say.ends_with(": nothing was paired."), "{say}");
        if line != READER {
            assert_eq!(
                say,
                "The phone stopped pairing as you accepted it: nothing was paired."
            );
            assert!(
                n.log.contains("The person's yes came before it"),
                "{}",
                n.log
            );
        }
        // Its retry with the token isn't paired again under a name the PC no longer keeps
        // (After is dropped): no pairing is open, and the window forgot it.
        desk.paired.borrow_mut().clear();
        let mut c = Connection::new(PHONE, secs(t0, 7));
        let dos = give(&mut c, PAIR, secs(t0, 2), desk.on(2));
        assert_eq!(error(&dos).0, Code::NotPaired, "{dos:?}");
    }

    // A phone the PC kept before pairs again, and stops as the person accepts: the window
    // gives it its earlier entry back.
    let desk = Desk::pairing();
    let mut c = asking(&desk, 1, PHONE, t0);
    assert!(desk.answer(PHONE, true, secs(t0, 1)));
    let dos = give(
        &mut c,
        r#"{"type": "bye", "reason": "stopped"}"#,
        secs(t0, 1),
        &desk,
    );
    let n = &told(&dos)[0];
    assert_eq!(n.undo, Some(PHONE));
    assert_eq!(
        n.say.as_deref(),
        Some("The phone stopped pairing as you accepted it: it stays paired as before.")
    );

    // Without a yes, nothing to forget.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let dos = give(&mut c, r#"{"type": "bye", "reason": "stopped"}"#, t0, &desk);
    assert_eq!(told(&dos)[0].undo, None);
}

/// pair-closed-while-asking, pair-replaced-while-asking: the person closes the pairing, or
/// opens another, while the question waits: refused, and nothing kept.
#[test]
fn a_pairing_closed_or_replaced_while_asking_refuses_the_phone() {
    let t0 = Instant::now();
    let refused = |desk: &Desk, c: &mut Connection, text: &str| {
        let dos = c.heard(desk.hear(1).expect("told"), t0, desk);
        assert_eq!(error(&dos), (Code::Refused, text.to_string()));
        assert!(closes(&dos) && told(&dos)[0].say.is_none(), "{dos:?}");
        assert!(!desk.answer(PHONE, true, t0), "the question is withdrawn");
        assert!(desk.paired.borrow().is_empty());
    };
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    desk.pairings.borrow_mut().close();
    refused(&desk, &mut c, "The pairing was closed in ApduStudio.");
    assert!(!desk.pairing_open(t0));

    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    desk.pairings.borrow_mut().offer(Offer {
        addresses: vec!["192.168.1.20".parse().unwrap()],
        port: 7816,
        pc: PC,
        token: [0x5E; 16],
        opened: t0,
    });
    refused(
        &desk,
        &mut c,
        "A new pairing replaced this one in ApduStudio.",
    );
    assert!(desk.pairing_open(t0), "the new one");
}

/// pair-wrong-while-asking: another device's third wrong token, while the question waits,
/// stops the pairing; the phone asking is told pairing_stopped, and the window says it once.
#[test]
fn another_device_s_third_wrong_code_stops_the_pairing_while_asking() {
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c1 = asking(&desk, 1, PHONE, t0);
    for n in 1..=3 {
        let mut c2 = Connection::new(STRANGER, secs(t0, 5));
        let dos = give(&mut c2, PAIR_WRONG, t0, desk.on(2));
        assert_eq!(
            error(&dos),
            (
                Code::WrongCode,
                "This isn't the code ApduStudio shows now.".into()
            )
        );
        assert!(closes(&dos));
        assert_eq!(
            told(&dos)[0].say.as_deref(),
            (n == 3)
                .then_some("A device sent 3 wrong pairing codes: pairing stopped. Start again.")
        );
        if n < 3 {
            assert_eq!(desk.hear(1), None, "the question still waits");
        }
    }
    let dos = c1.heard(desk.hear(1).expect("told"), t0, &desk);
    assert_eq!(
        error(&dos),
        (
            Code::PairingStopped,
            "A device sent 3 wrong pairing codes.".into()
        )
    );
    assert!(closes(&dos) && told(&dos)[0].say.is_none(), "{dos:?}");
    assert!(!desk.answer(PHONE, true, t0) && !desk.pairing_open(t0));
    assert!(desk.paired.borrow().is_empty());
}

/// pair-phone-stops: bye from the phone while the question waits withdraws it; the pairing
/// stays open, the phone scans again, is asked again, and the person accepts.
#[test]
fn a_phone_that_stops_while_asking_may_pair_again() {
    const PAIR_LIMITS: &str = r#"{"type": "pair", "versions": [2], "app": "0.1.0", "device": "Pixel 6", "max_command": 65279, "extended": true, "token": "3C 7A 19 E2 05 8B 41 D6 0F 93 27 AE 5C 18 F4 6B"}"#;
    let desk = Desk::open();
    let t0 = Instant::now();
    let mut c = Connection::new(PHONE, secs(t0, 5));
    let dos = give(&mut c, PAIR_LIMITS, t0, desk.on(1));
    assert!(sent(&dos).is_empty() && c.asking(), "{dos:?}");
    let dos = give(&mut c, r#"{"type": "bye", "reason": "stopped"}"#, t0, &desk);
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");
    assert_eq!(
        told(&dos)[0].say.as_deref(),
        Some("The phone stopped pairing.")
    );
    assert!(desk.pairing_open(secs(t0, 1)));

    let mut c = Connection::new(PHONE, secs(t0, 6));
    let dos = give(&mut c, PAIR_LIMITS, secs(t0, 1), desk.on(2));
    assert!(sent(&dos).is_empty() && c.asking(), "{dos:?}");
    assert_eq!(desk.asked.borrow().len(), 2, "a question of its own");
    assert!(desk.answer(PHONE, true, secs(t0, 2)));
    let dos = c.heard(desk.hear(2).expect("the answer"), secs(t0, 2), &desk);
    assert!(matches!(sent(&dos)[..], [Pc::Paired(_)]));
    assert!(c.linked());
    assert_eq!(give(&mut c, READER, secs(t0, 3), &desk), first_reader());
    assert_eq!(desk.paired.borrow().len(), 1);
}

/// pair-wrong-code, pair-three-wrong.
#[test]
fn wrong_codes_are_told_and_the_third_stops_the_pairing() {
    let desk = Desk::open();
    let t0 = Instant::now();
    let wrong = (
        Code::WrongCode,
        "This isn't the code ApduStudio shows now.".to_string(),
    );
    for n in 1..=3 {
        let mut c = Connection::new(PHONE, secs(t0, 5));
        let dos = give(&mut c, PAIR_WRONG, t0, desk.on(n));
        assert_eq!(error(&dos), wrong);
        assert!(closes(&dos));
        let note = &told(&dos)[0];
        if n < 3 {
            assert_eq!(note.say, None);
            assert!(desk.pairing_open(t0));
        } else {
            assert_eq!(
                note.say.as_deref(),
                Some("A device sent 3 wrong pairing codes: pairing stopped. Start again.")
            );
        }
    }
    // The pairing stopped: the right code no longer pairs (the handshake refuses it now).
    assert!(!desk.pairing_open(t0));
    let mut c = Connection::new(PHONE, secs(t0, 5));
    assert_eq!(
        error(&give(&mut c, PAIR, t0, desk.on(4))).0,
        Code::NotPaired
    );

    // pair-wrong-code: a wrong code, then the right one pairs.
    let desk = Desk::open();
    let mut c = Connection::new(PHONE, secs(t0, 5));
    assert_eq!(error(&give(&mut c, PAIR_WRONG, t0, desk.on(1))), wrong);
    let _ = asking(&desk, 2, PHONE, t0);
}

/// While the person is asked, the phone sends nothing but bye or error, and either withdraws
/// the question; a protocol error does too. A connection that drops keeps it.
#[test]
fn while_the_person_is_asked_the_phone_waits() {
    let t0 = Instant::now();
    let question_waits = |desk: &Desk| {
        let question = *desk.asked.borrow().last().unwrap();
        desk.pairings.borrow().asks(question, t0)
    };
    // bye: the person at the phone gave up.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let dos = give(&mut c, r#"{"type": "bye", "reason": "closing"}"#, t0, &desk);
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");
    let n = &told(&dos)[0];
    assert_eq!(n.say.as_deref(), Some("The phone stopped pairing."));
    assert!(n.warning && n.log.contains("The question is withdrawn"));
    assert!(!question_waits(&desk) && !desk.answer(PHONE, true, t0));
    // The pairing stays open: the phone may scan the code again.
    assert!(desk.pairing_open(t0));
    let _ = asking(&desk, 2, PHONE, t0);
    assert_eq!(desk.asked.borrow().len(), 2);

    // error: the phone's protocol error.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let error_line = r#"{"type": "error", "code": "protocol", "text": "Line too long"}"#;
    let dos = give(&mut c, error_line, t0, &desk);
    assert!(sent(&dos).is_empty() && closes(&dos), "{dos:?}");
    let n = &told(&dos)[0];
    assert_eq!(n.say.as_deref(), Some("The phone stopped pairing."));
    assert!(n.log.ends_with("Its words: Line too long"), "{}", n.log);
    assert!(!question_waits(&desk) && desk.pairing_open(t0));

    // A protocol error found here: error protocol, and the question withdrawn.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let dos = give(&mut c, READER, t0, &desk);
    assert_eq!(
        error(&dos),
        (
            Code::Protocol,
            "reader: the phone waits for the person's answer.".into()
        )
    );
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some(
            "The phone asking to pair sent something this ApduStudio doesn't read: the \
             question is withdrawn."
        )
    );
    assert!(
        !n.say.as_ref().unwrap().contains("Pixel"),
        "no name of the phone's"
    );
    assert!(!question_waits(&desk) && desk.pairing_open(t0));

    // The connection drops: the question stays, for the phone to connect again.
    let desk = Desk::open();
    let mut c = asking(&desk, 1, PHONE, t0);
    let dos = c.closed();
    assert!(told(&dos)[0].say.is_none() && question_waits(&desk));

    // ApduStudio stops listening: the connection closes, saying nothing.
    let mut c = asking(&desk, 2, PHONE, t0);
    assert_eq!(c.stop(), vec![Do::Close]);
}

#[test]
fn a_protocol_error_ends_the_connection_and_says_why() {
    let desk = Desk::paired();
    let linked = || {
        let (mut c, t0) = after_handshake(PHONE);
        assert!(!give(&mut c, HELLO, t0, &desk).is_empty());
        (c, t0)
    };

    // bad-message-from-phone: a response to a request the PC didn't send.
    let (mut c, t0) = linked();
    assert_eq!(give(&mut c, READER, t0, &desk), first_reader());
    assert_eq!(give(&mut c, CARD, t0, &desk), vec![Do::Changed]);
    let dos = give(&mut c, RESPONSE_7, t0, &desk);
    assert_eq!(
        error(&dos),
        (
            Code::Protocol,
            "response: no request 7 awaits an answer.".into()
        )
    );
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some("The link to Pixel 6 ended: it sent something this ApduStudio doesn't read.")
    );
    assert!(n.log.ends_with("response: no request 7 awaits an answer."));
    assert!(closes(&dos) && c.ended());
    assert!(give(&mut c, READER, t0, &desk).is_empty(), "closed");

    // The link's first message is reader.
    let (mut c, t0) = linked();
    assert_eq!(
        error(&give(&mut c, CARD, t0, &desk)).1,
        "card: the link's first message is reader."
    );
    // hello once.
    let (mut c, t0) = linked();
    give(&mut c, READER, t0, &desk);
    assert_eq!(
        error(&give(&mut c, HELLO, t0, &desk)).1,
        "hello: the link has begun already."
    );
    // long-line-from-phone.
    let (mut c, _) = linked();
    give(&mut c, READER, t0, &desk);
    let dos = c.too_long(&desk);
    assert_eq!(
        error(&dos),
        (Code::Protocol, "a line of more than 262,144 bytes.".into())
    );
    assert!(closes(&dos));
    // A line that is no message, first: the codec's words, and the place given back.
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, "{\"type\": \"hello\"", t0, &desk);
    assert_eq!(dos[0], Do::Settle);
    let (code, words) = error(&dos);
    assert_eq!(code, Code::Protocol);
    assert!(words.starts_with("a line that isn't JSON"), "{words}");
    assert_eq!(
        told(&dos)[0].say.as_deref(),
        Some("Pixel 6 couldn't link: it sent something this ApduStudio doesn't read.")
    );
    // From a device this PC doesn't keep: for the log only.
    let (mut c, t0) = after_handshake(STRANGER);
    let dos = give(&mut c, "[]", t0, &Desk::pairing());
    assert_eq!(error(&dos).0, Code::Protocol);
    assert!(told(&dos)[0].say.is_none());
    // A message only the PC sends.
    let (mut c, t0) = linked();
    give(&mut c, READER, t0, &desk);
    assert_eq!(
        error(&give(&mut c, r#"{"type": "ping"}"#, t0, &desk)).1,
        "ping: a message the PC sends, not the phone."
    );
}

#[test]
fn the_phone_ends_the_link_with_bye_or_error() {
    let desk = Desk::paired();
    let linked = || {
        let (mut c, t0) = after_handshake(PHONE);
        give(&mut c, HELLO, t0, &desk);
        give(&mut c, READER, t0, &desk);
        (c, t0)
    };
    for (reason, say, warning) in [
        ("stopped", "The person at Pixel 6 stopped the link.", false),
        ("closing", "Pixel 6 closed the link.", false),
        (
            "forgotten",
            "Pixel 6 forgot this PC: pair again to use it.",
            true,
        ),
        (
            "silent",
            "Pixel 6 ended the link: nothing came from ApduStudio for 12 s.",
            true,
        ),
    ] {
        let (mut c, t0) = linked();
        let bye = format!(r#"{{"type": "bye", "reason": "{reason}"}}"#);
        let dos = give(&mut c, &bye, t0, &desk);
        assert!(sent(&dos).is_empty(), "{reason}: nothing answers a bye");
        let n = &told(&dos)[0];
        assert_eq!((n.say.as_deref(), n.warning), (Some(say), warning));
        // Forgotten: the PC forgets the phone too (§4.4).
        assert_eq!(
            n.forgotten,
            (reason == "forgotten").then_some(PHONE),
            "{reason}"
        );
        assert!(closes(&dos) && c.ended());
    }
    // Before reader too. A link the PC keeps the day of (§4.3).
    let (mut c, t0) = after_handshake(PHONE);
    let dos = give(&mut c, HELLO, t0, &desk);
    assert_eq!(told(&dos)[0].linked, Some(PHONE));
    assert_eq!(told(&dos)[0].forgotten, None);
    let dos = give(&mut c, r#"{"type": "bye", "reason": "stopped"}"#, t0, &desk);
    assert!(sent(&dos).is_empty() && closes(&dos));

    // The phone's error: ApduStudio's words for the person, the phone's in the log, cleaned.
    let (mut c, t0) = linked();
    let error_line =
        r#"{"type": "error", "code": "protocol", "text": "command: id 3\u202E twice.\nBye"}"#;
    let dos = give(&mut c, error_line, t0, &desk);
    assert!(sent(&dos).is_empty());
    let n = &told(&dos)[0];
    assert_eq!(
        n.say.as_deref(),
        Some("Pixel 6 ended the link: it found an error in what ApduStudio sent.")
    );
    assert!(
        n.log.ends_with("Its words: command: id 3 twice. Bye"),
        "{}",
        n.log
    );
    assert!(closes(&dos));
}

#[test]
fn stopping_listening_says_bye_on_a_link_and_nothing_before() {
    let desk = Desk::paired();
    let (mut c, _) = after_handshake(PHONE);
    assert_eq!(c.stop(), vec![Do::Close]);
    assert!(c.ended() && c.stop().is_empty());

    // listener-off.
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    give(&mut c, READER, t0, &desk);
    give(&mut c, CARD, t0, &desk);
    assert_eq!(c.stop(), vec![Do::Send(Pc::Bye(Bye::Closing)), Do::Close]);

    // The phone closed, or the network dropped the connection: nothing to say on it, but the
    // person is told, a connection open or not (the app sent to the phone's Home screen, the
    // next "linked" came from nowhere).
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    give(&mut c, READER, t0, &desk);
    let dos = c.closed();
    assert!(sent(&dos).is_empty() && closes(&dos));
    let n = told(&dos);
    assert_eq!(n.len(), 1);
    assert_eq!(
        n[0].say.as_deref(),
        Some(
            "The link to Pixel 6 ended: its connection closed, as when the app leaves the \
             phone's screen or the network drops. Pixel 6 links again by itself while \
             ApduStudio for Android is open on it."
        )
    );
    assert!(!n[0].warning);
    assert!(c.closed().is_empty());
    // Once a bye ended the link, its connection's close says nothing more.
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    give(&mut c, r#"{"type": "bye", "reason": "closing"}"#, t0, &desk);
    assert!(c.closed().is_empty());
}

#[test]
fn the_pc_s_name_and_addresses_fit_its_hello() {
    let name = pc_name();
    assert!(
        (1..=codec::PC_MAX).contains(&name.chars().count()),
        "{name}"
    );
    let ips: Vec<IpAddr> = [
        "192.168.1.20",
        "fe80::1",
        "10.0.0.5",
        "172.16.0.1",
        "169.254.1.1",
        "192.168.2.1",
    ]
    .iter()
    .map(|a| a.parse().unwrap())
    .collect();
    assert_eq!(
        addresses(&ips),
        vec!["192.168.1.20", "10.0.0.5", "172.16.0.1", "169.254.1.1"]
    );
}

// ------------------------------------------------------------ the reader on the link

const SELECT: [u8; 12] = [
    0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x00,
];

fn select() -> link::Command {
    link::Command {
        apdu: SELECT.to_vec(),
        timeout: Duration::from_secs(5),
        words: link::Words {
            name: "SELECT".into(),
            reads: true,
            approved: false,
            by: Some(link::Origin::Person),
            // The wire counts: a caller that gives none.
            exchange: None,
        },
    }
}

fn show(exchange: u64) -> Show {
    Show {
        name: "SELECT".into(),
        reads: true,
        from: link::Origin::Person,
        approved: false,
        exchange,
    }
}

fn ms_after(t0: Instant, ms: u64) -> Instant {
    t0 + Duration::from_millis(ms)
}

/// A link with the card 1041 on the phone.
fn with_card(desk: &Desk) -> (Connection, Instant) {
    let (mut c, t0) = linked_at(desk);
    assert_eq!(give(&mut c, CARD, t0, desk), vec![Do::Changed]);
    (c, t0)
}

#[test]
fn the_link_keeps_the_reader_and_the_card_as_the_phone_reports_them() {
    let desk = Desk::paired();
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    assert_eq!(c.view(), View::default(), "nothing before reader");
    give(&mut c, READER, t0, &desk);
    assert_eq!(
        c.view(),
        View {
            reader: Some(Reader::Ready),
            card: None,
            left: 0,
        }
    );
    give(&mut c, CARD, t0, &desk);
    let a = c.view().card.expect("the card");
    assert_eq!(a.number, 1041);
    assert_eq!(a.uid, [0x08, 0xA1, 0x23, 0x45]);
    assert_eq!(
        a.atr,
        [0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05]
    );
    assert_eq!(
        a.limits,
        link::Limits {
            max_command: 65_279,
            extended: true
        }
    );
    assert_eq!(a.max_frame, None);
    // The card leaves: its activation ended, removed.
    give(
        &mut c,
        r#"{"type": "card", "state": "out", "card": 1041}"#,
        t0,
        &desk,
    );
    assert_eq!(c.view().card, None);
    assert_eq!(c.gone().get(&1041), Some(&Gone::Removed));
    // The cards that left are counted, so that a look before and a look after see it.
    assert_eq!(c.view().left, 1);
    // Activated again without out: the activation before ended by a reset.
    let card_in = |n: u64, cause: &str| {
        CARD.replace("1041", &n.to_string())
            .replace("arrived", cause)
    };
    give(&mut c, &card_in(1042, "arrived"), t0, &desk);
    give(&mut c, &card_in(1043, "reset"), t0, &desk);
    assert_eq!(c.gone().get(&1042), Some(&Gone::Reset));
    assert_eq!(c.view().card.unwrap().number, 1043);
    assert_eq!(c.view().left, 1, "a reset isn't a card that left");
    // A storage card, an NFC-F one, with the ATR and the limits the phone gives it; the one
    // before left.
    let nfc_f = r#"{"type": "card", "state": "in", "card": 1044, "cause": "arrived", "tech": "F", "uid": "F0 41 A1 23 45 67 89 AB", "pmm": "A1 23 45 67 89 AB CD EF", "system_code": "A1 23", "atr": "3B 8F 80 01 80 4F 0C A0 00 00 03 06 11 00 3B 00 00 00 00 42", "max_command": 285, "extended": true, "max_frame": 255}"#;
    assert_eq!(give(&mut c, nfc_f, t0, &desk), vec![Do::Changed]);
    let a = c.view().card.unwrap();
    assert_eq!(
        (a.atr.len(), a.max_frame, a.limits.max_command),
        (20, Some(255), 285)
    );
    assert_eq!(c.gone().get(&1043), Some(&Gone::Removed));
    assert_eq!(c.view().left, 2, "another card in its place: the card left");
    // The app leaves the screen.
    give(
        &mut c,
        r#"{"type": "card", "state": "out", "card": 1044}"#,
        t0,
        &desk,
    );
    give(&mut c, r#"{"type": "reader", "state": "away"}"#, t0, &desk);
    assert_eq!(c.view().reader, Some(Reader::Away));
    // A link that ends shows nothing.
    c.closed();
    assert_eq!(c.view(), View::default());
}

#[test]
fn a_command_goes_with_its_number_and_its_answer_comes_back_with_its_meaning() {
    let desk = Desk::paired();
    // Before the link's reader: nothing is sent.
    let (mut c, t0) = after_handshake(PHONE);
    give(&mut c, HELLO, t0, &desk);
    assert_eq!(
        c.command(1041, &select(), show(1), t0),
        Err(Failure::NotLinked)
    );

    let (mut c, t0) = with_card(&desk);
    let (id, dos) = c.command(1041, &select(), show(1), t0).unwrap();
    assert_eq!(id, 1);
    assert_eq!(
        dos,
        vec![Do::Send(Pc::Command(codec::Command {
            id: 1,
            card: 1041,
            apdu: SELECT.to_vec(),
            timeout: 5000,
            reading: true,
            show: show(1),
        }))]
    );
    // One at a time.
    assert_eq!(
        c.command(1041, &select(), show(2), t0),
        Err(Failure::NotLinked)
    );
    // ApduStudio's deadline: the NFC timeout, 5,068 ms, then 5 s (§9.3).
    assert_eq!(
        c.deadline(),
        Some(ms_after(t0, 10_068).min(t0 + PING_AFTER))
    );
    let fci = r#"{"type": "response", "id": 1, "outcome": "ok", "answer": "6F 08 84 06 F0 41 50 44 55 01 90 00", "us": 1200}"#;
    let dos = give(&mut c, fci, ms_after(t0, 40), &desk);
    assert_eq!(
        dos,
        vec![
            Do::Finish(
                1,
                Ok(Reply::Answer(Answer {
                    bytes: vec![
                        0x6F, 0x08, 0x84, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x90, 0x00
                    ],
                    took: Duration::from_micros(1200),
                }))
            ),
            Do::Send(Pc::Meaning {
                id: 1,
                text: crate::iso::sw_meaning(0x90, 0x00).unwrap(),
            }),
        ]
    );
    // The next request has the next number.
    let (id, _) = c.command(1041, &select(), show(2), t0).unwrap();
    assert_eq!(id, 2);
    // A response to no request awaiting one: a protocol error, and the request fails.
    let dos = give(&mut c, RESPONSE_7, t0, &desk);
    assert_eq!(dos[0], Do::Finish(2, Err(Failure::Ended)));
    assert_eq!(
        error(&dos),
        (
            Code::Protocol,
            "response: no request 7 awaits an answer.".into()
        )
    );
}

#[test]
fn a_reset_binds_to_the_activation_it_brings() {
    let desk = Desk::paired();
    let (mut c, t0) = with_card(&desk);
    let (id, dos) = c.reset(1041, t0).unwrap();
    assert_eq!(dos, vec![Do::Send(Pc::Reset { id, card: 1041 })]);
    assert_eq!(c.deadline(), Some(t0 + PING_AFTER));
    let ok = format!(r#"{{"type": "response", "id": {id}, "outcome": "ok", "us": 640000}}"#);
    // An ok before the new activation came is a protocol error.
    let mut early = with_card(&desk).0;
    early.reset(1041, t0).unwrap();
    let dos = give(&mut early, &ok, t0, &desk);
    assert_eq!(dos[0], Do::Finish(id, Err(Failure::Ended)));
    assert_eq!(
        error(&dos).1,
        "response: a reset's ok comes after the card's new activation."
    );
    // The card's new activation, then the ok: its number.
    let again = CARD.replace("1041", "1042").replace("arrived", "reset");
    give(&mut c, &again, t0, &desk);
    assert_eq!(c.gone().get(&1041), Some(&Gone::Reset));
    assert_eq!(
        give(&mut c, &ok, t0, &desk),
        vec![Do::Finish(id, Ok(Reply::Reset(1042)))]
    );
    // An outcome a reset doesn't have.
    let (id, _) = c.reset(1042, t0).unwrap();
    let lost = format!(r#"{{"type": "response", "id": {id}, "outcome": "lost", "us": 0}}"#);
    assert_eq!(
        error(&give(&mut c, &lost, t0, &desk)).1,
        "response: lost doesn't answer a reset."
    );
    // A reset's deadline: 15 s (§9.3).
    let (mut c, t0) = with_card(&desk);
    c.reset(1041, t0).unwrap();
    give(
        &mut c,
        r#"{"type": "pong"}"#,
        t0 + Duration::from_secs(4),
        &desk,
    );
    c.tick(t0 + PING_AFTER);
    give(
        &mut c,
        r#"{"type": "pong"}"#,
        t0 + Duration::from_secs(9),
        &desk,
    );
    c.tick(t0 + PING_AFTER * 2);
    give(
        &mut c,
        r#"{"type": "pong"}"#,
        t0 + Duration::from_secs(14),
        &desk,
    );
    assert_eq!(c.deadline(), Some(t0 + Duration::from_secs(15)));
}

/// §9.1, §9.3: a command the guard counts as reading says so, which lets the phone give it less
/// time after a failed command; a `timeout` then says the time the phone used, when less than
/// both ends compute. ApduStudio's own deadline stays the NFC timeout and 5 s.
#[test]
fn a_reading_command_says_so_and_a_shortened_time_out_is_read() {
    let desk = Desk::paired();
    let sent = |dos: &[Do]| -> String {
        match dos {
            [Do::Send(m)] => String::from_utf8(m.encode()).unwrap(),
            _ => panic!("{dos:?}"),
        }
    };
    // Reading: the field, true; not reading: no field.
    let (mut c, t0) = with_card(&desk);
    let (_, dos) = c.command(1041, &select(), show(1), t0).unwrap();
    assert!(
        sent(&dos).contains(r#""timeout":5000,"reading":true,"show":"#),
        "{}",
        sent(&dos)
    );
    let (mut c, t0) = with_card(&desk);
    let verify = Show {
        name: "VERIFY".into(),
        reads: false,
        ..show(2)
    };
    let (_, dos) = c.command(1041, &select(), verify, t0).unwrap();
    assert!(!sent(&dos).contains("reading"), "{}", sent(&dos));
    assert!(matches!(&dos[..], [Do::Send(Pc::Command(m))] if !m.reading));

    // The NFC timeout the phone used: read when less than the 5,068 ms both ends compute;
    // otherwise, or without it, a timeout as before.
    for (field, gives) in [
        (
            r#", "nfc_timeout": 1570"#,
            Some(Duration::from_millis(1570)),
        ),
        (r#", "nfc_timeout": 5068"#, None),
        ("", None),
    ] {
        let (mut c, t0) = with_card(&desk);
        let (id, _) = c.command(1041, &select(), show(1), t0).unwrap();
        assert_eq!(
            c.deadline(),
            Some(ms_after(t0, 10_068).min(t0 + PING_AFTER))
        );
        let timeout = format!(
            r#"{{"type": "response", "id": {id}, "outcome": "timeout", "us": 1571000{field}}}"#
        );
        assert_eq!(
            give(&mut c, &timeout, ms_after(t0, 1600), &desk),
            vec![Do::Finish(id, Err(Failure::Timeout(gives)))],
            "{timeout}"
        );
    }
}

#[test]
fn a_cancel_goes_once_and_the_response_says_what_the_card_had() {
    let desk = Desk::paired();
    let (mut c, t0) = with_card(&desk);
    let (id, _) = c.command(1041, &select(), show(1), t0).unwrap();
    assert_eq!(c.cancel(id, t0), vec![Do::Send(Pc::Cancel { id })]);
    assert!(c.cancel(id, t0).is_empty(), "once");
    let interrupted =
        format!(r#"{{"type": "response", "id": {id}, "outcome": "interrupted", "us": 900}}"#);
    assert_eq!(
        give(&mut c, &interrupted, t0, &desk),
        vec![Do::Finish(id, Err(Failure::Interrupted))]
    );
    // Interrupted though ApduStudio didn't cancel it: stopped on the phone (§11.2).
    let (id, _) = c.command(1041, &select(), show(2), t0).unwrap();
    let interrupted =
        format!(r#"{{"type": "response", "id": {id}, "outcome": "interrupted", "us": 900}}"#);
    assert_eq!(
        give(&mut c, &interrupted, t0, &desk),
        vec![Do::Finish(id, Err(Failure::StoppedOnPhone))]
    );
    // A reset isn't cancelled; nor is a request that ended.
    let (id, _) = c.reset(1041, t0).unwrap();
    assert!(c.cancel(id, t0).is_empty());
    assert!(c.cancel(id - 1, t0).is_empty());
}

#[test]
fn no_response_by_apdustudio_s_deadline_ends_the_link() {
    let desk = Desk::paired();
    let (mut c, t0) = with_card(&desk);
    let (id, _) = c.command(1041, &select(), show(1), t0).unwrap();
    // The phone keeps the link alive meanwhile.
    for n in 1..=10 {
        give(&mut c, r#"{"type": "pong"}"#, ms_after(t0, n * 1000), &desk);
        c.tick(ms_after(t0, n * 1000));
    }
    let by = ms_after(t0, 10_068);
    assert_eq!(c.deadline(), Some(by));
    let dos = c.tick(by);
    assert_eq!(dos[0], Do::Finish(id, Err(Failure::NoResponse)));
    assert_eq!(error(&dos).0, Code::NoResponse);
    assert_eq!(
        told(&dos)[0].say.as_deref(),
        Some("Pixel 6 didn't answer in time: ApduStudio ended the link.")
    );
    assert!(closes(&dos) && c.ended());
}

/// What ends a link, in a test.
type End = fn(&mut Connection, Instant, &Desk) -> Vec<Do>;

#[test]
fn a_request_fails_when_the_link_ends_and_is_never_sent_again() {
    let desk = Desk::paired();
    let ends: [(&str, End, Failure); 6] = [
        ("closed", |c, _, _| c.closed(), Failure::Ended),
        ("stop", |c, _, _| c.stop(), Failure::Ended),
        ("replaced", |c, _, _| c.replaced(), Failure::Ended),
        (
            "bye stopped",
            |c, t, d| give(c, r#"{"type": "bye", "reason": "stopped"}"#, t, d),
            Failure::StoppedOnPhone,
        ),
        (
            "bye closing",
            |c, t, d| give(c, r#"{"type": "bye", "reason": "closing"}"#, t, d),
            Failure::Ended,
        ),
        (
            "error",
            |c, t, d| {
                give(
                    c,
                    r#"{"type": "error", "code": "protocol", "text": "x"}"#,
                    t,
                    d,
                )
            },
            Failure::Ended,
        ),
    ];
    for (how, end, failure) in ends {
        let (mut c, t0) = with_card(&desk);
        let (id, _) = c.command(1041, &select(), show(1), t0).unwrap();
        let dos = end(&mut c, t0, &desk);
        assert_eq!(dos[0], Do::Finish(id, Err(failure)), "{how}");
        assert!(closes(&dos), "{how}");
        assert_eq!(
            c.command(1041, &select(), show(2), t0),
            Err(Failure::NotLinked),
            "{how}"
        );
    }
    // Silent: the request fails too.
    let (mut c, t0) = with_card(&desk);
    let (id, _) = c
        .command(
            1041,
            &link::Command {
                timeout: Duration::from_secs(60),
                ..select()
            },
            show(1),
            t0,
        )
        .unwrap();
    c.tick(t0 + PING_AFTER);
    let dos = c.tick(t0 + SILENT_AFTER);
    assert_eq!(dos[0], Do::Finish(id, Err(Failure::Ended)));
}

/// The vectors `outcome`: each outcome of a command or a reset gives the code they name,
/// through the core and the phone's reader (§10.1).
#[test]
fn the_outcome_vectors() {
    use crate::reader::{Disp, Proto, Share};
    let desk = Desk::paired();
    let all = tls::tests::link_vectors("outcome");
    assert!(all.len() >= 14);
    for v in all {
        let outcome = v["outcome"].as_str().unwrap();
        let (mut c, t0) = with_card(&desk);
        let reset = v["request"] == "reset";
        let (id, _) = if reset {
            c.reset(1041, t0).unwrap()
        } else {
            c.command(1041, &select(), show(1), t0).unwrap()
        };
        if reset && outcome == "ok" {
            let again = CARD.replace("1041", "1042").replace("arrived", "reset");
            give(&mut c, &again, t0, &desk);
        }
        let answer = if !reset && outcome == "ok" {
            r#", "answer": "90 00""#
        } else {
            ""
        };
        let line = format!(
            r#"{{"type": "response", "id": {id}, "outcome": "{outcome}"{answer}, "us": 10}}"#
        );
        let dos = give(&mut c, &line, t0, &desk);
        let Do::Finish(_, result) = &dos[0] else {
            panic!("{v}: {dos:?}")
        };
        let Some(scard) = v["scard"].as_str() else {
            assert!(result.is_ok(), "{v}");
            continue;
        };
        let Err(f) = result else {
            panic!("{v}: {result:?}")
        };
        // The phone's reader gives this failure its code.
        let phones = Phones::default();
        phones.add_simulated("Pixel 6", Arc::new(Failing(f.clone())));
        let pcsc = crate::reader::fake::FakeSystem::with_card("PC/SC Reader 0", &[0x3B, 0x00]);
        let mut s = (crate::reader::phone::opener(pcsc.raw_opener(), phones))().unwrap();
        let mut l = s
            .connect("Phone Pixel 6 (NFC)", Share::Shared, Proto::Any)
            .unwrap();
        let e = if reset {
            l.reconnect(Share::Shared, Proto::Any, Disp::Reset)
                .unwrap_err()
        } else {
            l.transmit(&SELECT, 258).unwrap_err()
        };
        // In the connection's words: a phone's SCARD_E_CANCELLED isn't a stalled reader's.
        assert!(l.explain(e).is_some(), "{v}: words that help");
        let text = crate::card::link_error_text(l.as_ref(), e);
        assert!(text.contains(&format!("({scard},")), "{v}: {text}");
    }
}

/// A phone with the card 1041 whose every request fails as it says.
struct Failing(Failure);

impl PhoneLink for Failing {
    fn view(&self) -> View {
        View {
            reader: Some(Reader::Ready),
            card: Some(Activation {
                number: 1041,
                atr: vec![0x3B, 0x80, 0x80, 0x01, 0x01],
                limits: link::Limits {
                    max_command: 261,
                    extended: false,
                },
                max_frame: None,
                uid: vec![0x08, 0xA1, 0x23, 0x45],
                facts: None,
            }),
            left: 0,
        }
    }

    fn gone(&self, _: u64) -> Gone {
        Gone::Removed
    }

    fn transmit(
        &self,
        _: u64,
        _: &link::Command,
        _: Duration,
        _: &link::Stop,
    ) -> Result<Answer, Failure> {
        Err(self.0.clone())
    }

    fn reset(&self, _: u64, _: Duration) -> Result<u64, Failure> {
        Err(self.0.clone())
    }

    fn ended(&self) -> Option<String> {
        None
    }
}

// -------------------------------------------------------------------- over TLS

/// A phone over TLS on the loopback: the lines it sends and reads.
struct Linked {
    tls: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
    lines: Lines,
}

impl Linked {
    /// Connects to `port` as `me`, checking the PC's key is `pc`; the handshake done.
    fn connect(port: u16, me: &Identity, pc: Fingerprint) -> Linked {
        let config = tls::client_config(me, pc).unwrap();
        let mut conn = rustls::ClientConnection::new(config, tls::server_name()).unwrap();
        let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        while conn.is_handshaking() {
            conn.complete_io(&mut sock).unwrap();
        }
        Linked {
            tls: rustls::StreamOwned::new(conn, sock),
            lines: Lines::default(),
        }
    }

    /// As `connect`, with `line` sent in the same write as the handshake's last flight (its
    /// Finished): the PC reads both at once, as it may from a phone that sends its first
    /// message at once.
    fn connect_saying(port: u16, me: &Identity, pc: Fingerprint, line: &str) -> Linked {
        let config = tls::client_config(me, pc).unwrap();
        let mut conn = rustls::ClientConnection::new(config, tls::server_name()).unwrap();
        let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        sock.set_nodelay(true).unwrap();
        // Up to the PC's Finished: the phone's last flight is then queued, not sent.
        while conn.is_handshaking() {
            while conn.wants_write() {
                conn.write_tls(&mut sock).unwrap();
            }
            conn.read_tls(&mut sock).unwrap();
            conn.process_new_packets().unwrap();
        }
        conn.writer().write_all(line.as_bytes()).unwrap();
        conn.writer().write_all(b"\n").unwrap();
        let mut out = Vec::new();
        while conn.wants_write() {
            conn.write_tls(&mut out).unwrap();
        }
        sock.write_all(&out).unwrap();
        Linked {
            tls: rustls::StreamOwned::new(conn, sock),
            lines: Lines::default(),
        }
    }

    fn send(&mut self, line: &str) {
        self.tls.write_all(line.as_bytes()).unwrap();
        self.tls.write_all(b"\n").unwrap();
        self.tls.flush().unwrap();
    }

    /// The PC's next message; None once it closed.
    #[track_caller]
    fn read(&mut self) -> Option<Pc> {
        match self.lines.read(&mut self.tls) {
            Ok(Next::Line(l)) => Some(codec::decode_pc(&l).expect("a message from the PC")),
            Ok(Next::Closed) => None,
            other => panic!("{other:?}"),
        }
    }
}

/// A listener on the loopback, serving with `serve`, for a paired "Pixel 6"; its notes and
/// links.
fn listening(limits: Limits) -> (Listener, Identity, Identity, Receiver<Notice>, Links) {
    listening_with(&Phones::default(), limits)
}

/// As `listening`, with `phones`.
fn listening_with(
    phones: &Phones,
    limits: Limits,
) -> (Listener, Identity, Identity, Receiver<Notice>, Links) {
    let pc = Identity::generate("ApduStudio").unwrap();
    let phone = Identity::generate("Pixel 6").unwrap();
    phones.set_paired(&[Paired {
        device: "Pixel 6".into(),
        fingerprint: phone.fingerprint,
        paired: "2026-12-19".into(),
        last_linked: String::new(),
    }]);
    let (asks, _) = mpsc::channel();
    let (told, notes) = mpsc::channel();
    let links = Links::default();
    let host = Host {
        phones: phones.clone(),
        pairings: Arc::default(),
        asks,
        notes: told,
        links: links.clone(),
    };
    phones.set_listening(true);
    let l = Listener::start_with(Bind::Loopback, 0, &pc, host, serve(), limits).unwrap();
    (l, pc, phone, notes, links)
}

/// The first note to come within a few seconds.
fn note(notes: &Receiver<Notice>) -> Notice {
    notes.recv_timeout(Duration::from_secs(5)).expect("a note")
}

#[test]
fn over_tls_a_paired_phone_links_and_stopping_listening_says_bye() {
    let (l, pc, phone, notes, links) = listening(Limits::SPEC);
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    let Some(Pc::Hello(w)) = p.read() else {
        panic!("the PC's hello")
    };
    assert_eq!(
        w,
        Welcome {
            version: 2,
            app: crate::app::APP_VERSION.into(),
            pc: pc_name(),
            port: l.port(),
            addresses: vec!["127.0.0.1".into()],
        }
    );
    assert!(note(&notes).log.starts_with("Pixel 6 linked"));
    p.send(READER);
    // Its first reader tells the person the link, where it came in: this PC's end of it.
    let told = note(&notes);
    assert!(
        told.say
            .as_deref()
            .is_some_and(|s| s.starts_with("Pixel 6 linked over ")
                && s.ends_with("127.0.0.1: its reader is ready.")),
        "{told:?}"
    );
    assert_eq!(l.unsettled(), 0);
    // Stopping waits for the link's bye (§3.1): ApduStudio may end right after.
    drop(l);
    assert_eq!(links.count(), 0, "the link ended before listening stopped");
    // The bye went out: the window says the phone was told.
    assert_eq!(links.closed(), [phone.fingerprint]);
    assert_eq!(p.read(), Some(Pc::Bye(Bye::Closing)));
    assert_eq!(p.read(), None, "then TLS's close_notify");
}

/// A first message that comes in the same segment as the handshake's end is read at once: TLS
/// holds it, and the socket has nothing more to say. Waiting on the socket, the PC would let
/// the first message's deadline pass, and the phone would wait for its hello until then.
#[test]
fn over_tls_a_hello_that_comes_with_the_handshake_s_end_is_answered() {
    let (l, pc, phone, notes, _) = listening(Limits::SPEC);
    let asked = Instant::now();
    let mut p = Linked::connect_saying(l.port(), &phone, pc.fingerprint, HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "answered after {:?}",
        asked.elapsed()
    );
    assert!(note(&notes).log.starts_with("Pixel 6 linked"));
    p.send(READER);
    assert!(note(&notes)
        .say
        .is_some_and(|s| s.ends_with("its reader is ready.")));
}

/// §4.4: the person forgets a linked phone on the PC: `bye` `forgotten`, then the close. The
/// phone's reader goes at once (the transcript forget-on-pc).
#[test]
fn over_tls_a_phone_forgotten_on_the_pc_is_told_so_and_closed() {
    let phones = Phones::default();
    let (l, pc, phone, notes, links) = listening_with(&phones, Limits::SPEC);
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    // Up to the note its first reader gives.
    while !note(&notes).log.contains("linked over") {}
    soon("the phone's reader is linked", || {
        phones.shown().iter().any(|s| s.linked)
    });
    while notes.try_recv().is_ok() {}
    // As the window forgets it: no longer among the paired phones.
    phones.set_paired(&[]);
    assert_eq!(p.read(), Some(Pc::Bye(Bye::Forgotten)));
    assert_eq!(p.read(), None, "then TLS's close_notify");
    assert!(note(&notes).log.contains("is forgotten"));
    soon("the link is gone", || !links.has(&phone.fingerprint));
}

/// One deadline for the first message, which bytes coming one at a time don't move.
#[test]
fn over_tls_a_first_message_sent_a_byte_at_a_time_is_cut_off_at_its_deadline() {
    let limits = Limits {
        first_message: Duration::from_millis(800),
        ..Limits::SPEC
    };
    let (l, pc, phone, notes, _) = listening(limits);
    let p = Linked::connect(l.port(), &phone, pc.fingerprint);
    let shook = Instant::now();
    let (mut tls, sock) = p.tls.into_parts();
    let mut writer = sock.try_clone().unwrap();
    // The hello's first 40 bytes, one a TLS record every 100 ms: 4 s, and no line feed.
    let dripping = std::thread::spawn(move || {
        for b in HELLO.bytes().take(40) {
            if tls.writer().write_all(&[b]).is_err() {
                break;
            }
            while tls.wants_write() {
                if tls.write_tls(&mut writer).is_err() {
                    return tls;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        tls
    });
    // The PC sends nothing, closes at the deadline, and gives the place back.
    let mut reader = sock;
    let mut buf = [0u8; 4096];
    let mut got = 0;
    let gone = loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break shook.elapsed(),
            Ok(n) => got += n,
        }
    };
    assert!(
        gone >= Duration::from_millis(700) && gone < Duration::from_millis(2500),
        "closed after {gone:?}"
    );
    // Only the close_notify alert came: one TLS record, no message.
    assert!(got < 64, "{got} bytes before the close");
    assert!(note(&notes).log.contains("sent no message in time"));
    assert_eq!(l.unsettled(), 0);
    let _ = dripping.join();
}

#[test]
fn over_tls_no_version_in_common_is_said_to_both_ends() {
    let (l, pc, phone, notes, _) = listening(Limits::SPEC);
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO_NEWER);
    let Some(Pc::Error(e)) = p.read() else {
        panic!("an error")
    };
    assert_eq!((e.code, e.versions), (Code::Version, Some(vec![2])));
    assert_eq!(p.read(), None);
    let n = note(&notes);
    assert_eq!(n.update, Some(Update::ApduStudio));
    drop(l);
}

#[test]
fn over_tls_a_new_link_of_the_same_phone_replaces_the_old() {
    let (l, pc, phone, notes, links) = listening(Limits::SPEC);
    let mut old = Linked::connect(l.port(), &phone, pc.fingerprint);
    old.send(HELLO);
    assert!(matches!(old.read(), Some(Pc::Hello(_))));
    old.send(READER);
    assert!(note(&notes).log.starts_with("Pixel 6 linked"));
    // The phone lost the old link without a word, and links again.
    let mut new = Linked::connect(l.port(), &phone, pc.fingerprint);
    new.send(HELLO);
    assert!(matches!(new.read(), Some(Pc::Hello(_))));
    assert_eq!(old.read(), Some(Pc::Bye(Bye::Replaced)));
    assert_eq!(old.read(), None);
    drop(old);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(links.count(), 1, "the old link's end leaves the new one");
    new.send(READER);
    drop(new);
    let end = Instant::now() + Duration::from_secs(3);
    while links.count() > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(links.count(), 0);
    drop(l);
}

/// The ping comes 5 s after the PC last sent, however much the phone sends meanwhile.
#[test]
fn over_tls_the_pc_pings_while_the_phone_keeps_sending() {
    let (l, pc, phone, _notes, _) = listening(Limits::SPEC);
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    let hello_came = Instant::now();
    p.send(READER);
    p.tls
        .sock
        .set_read_timeout(Some(Duration::from_millis(250)))
        .unwrap();
    let ping = loop {
        p.send(CARD);
        match p.lines.read(&mut p.tls) {
            Ok(Next::Line(l)) => break codec::decode_pc(&l).unwrap(),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                assert!(hello_came.elapsed() < Duration::from_secs(8), "no ping");
            }
            other => panic!("{other:?}"),
        }
    };
    let after = hello_came.elapsed();
    assert_eq!(ping, Pc::Ping);
    assert!(
        after >= Duration::from_millis(4900) && after < Duration::from_millis(6500),
        "a ping after {after:?}"
    );
    drop(l);
}

/// pair, over TLS: a phone the PC doesn't keep gets past the handshake while a pairing is open,
/// the person is asked with the comparison value, and the link goes on after paired.
#[test]
fn over_tls_a_phone_pairs_once_the_person_accepts() {
    let pc = Identity::generate("ApduStudio").unwrap();
    let phone = Identity::generate("Pixel 6").unwrap();
    let phones = Phones::default();
    let (asks_to, asks) = mpsc::channel();
    let (told, notes) = mpsc::channel();
    let links = Links::default();
    let pairings: Arc<Mutex<Pairings>> = Arc::default();
    let offer = Offer {
        addresses: Vec::new(),
        port: 0,
        pc: pc.fingerprint,
        token: TOKEN,
        opened: Instant::now(),
    };
    pairings.lock().unwrap().offer(offer);
    let host = Host {
        phones: phones.clone(),
        pairings: pairings.clone(),
        asks: asks_to,
        notes: told,
        links: links.clone(),
    };
    let l = Listener::start_with(Bind::Loopback, 0, &pc, host, serve(), Limits::SPEC).unwrap();
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(PAIR);
    let ask = asks
        .recv_timeout(Duration::from_secs(5))
        .expect("the question");
    assert_eq!(ask.device, "Pixel 6");
    assert_eq!(ask.fingerprint, phone.fingerprint);
    assert_eq!(
        ask.comparison,
        pairing::comparison(&TOKEN, &pc.fingerprint, &phone.fingerprint)
    );
    assert!(ask.question.waits());
    assert!(note(&notes).log.contains("asks to pair"));
    // The window keeps the phone as it answers.
    phones.set_paired(&[Paired {
        device: "Pixel 6".into(),
        fingerprint: phone.fingerprint,
        paired: "2026-12-19".into(),
        last_linked: String::new(),
    }]);
    assert!(ask.question.answer(Some("Pixel 6".into())));
    assert!(!ask.question.waits());
    let Some(Pc::Paired(w)) = p.read() else {
        panic!("paired")
    };
    assert_eq!(w.version, 2);
    assert!(note(&notes).log.starts_with("Pixel 6 paired and linked"));
    p.send(READER);
    assert!(links.has(&phone.fingerprint));
    drop(l);
    assert_eq!(p.read(), Some(Pc::Bye(Bye::Closing)));
}

/// Waits until `f` holds, 5 s at most.
fn soon(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// §9.4, the transcripts cancel and cancel-after-answer: a stopped call sends cancel, waits
/// for the phone's response past stall's grace, and ends as the response says.
#[test]
fn over_tls_a_stopped_command_is_cancelled_and_ends_as_the_phone_says() {
    use crate::reader::{stall, CardLink, Disp, Error, Proto, Share};
    use std::sync::atomic::{AtomicBool, Ordering};
    let phones = Phones::default();
    let (l, pc, phone, _notes, _) = listening_with(&phones, Limits::SPEC);
    let reader = "Phone Pixel 6 (NFC)";
    let pcsc = crate::reader::fake::FakeSystem::with_card("PC/SC Reader 0", &[0x3B, 0x00]);
    let mut s = (crate::reader::phone::opener(pcsc.raw_opener(), phones.clone()))().unwrap();
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    p.send(CARD);
    soon("the card", || phones.activation(reader) == Some(1041));
    let card_in = |n: u64| {
        CARD.replace("1041", &n.to_string())
            .replace("arrived", "reset")
    };
    let stop = Arc::new(AtomicBool::new(false));
    let call = |mut card: Box<dyn CardLink>| {
        let flag = stop.clone();
        std::thread::spawn(move || {
            let stopped = move || flag.load(Ordering::SeqCst);
            let r = stall::stop_when(stopped, || card.transmit(&SELECT, 258));
            (card, r)
        })
    };
    // Sent, stopped: cancel goes; the phone takes its time, past stall's grace.
    let stopped = |p: &mut Linked, id: u64, on: u64| {
        let Some(Pc::Command(c)) = p.read() else {
            panic!("the command")
        };
        assert_eq!((c.id, c.card), (id, on));
        stop.store(true, Ordering::SeqCst);
        assert_eq!(p.read(), Some(Pc::Cancel { id }));
        std::thread::sleep(stall::GRACE + Duration::from_millis(300));
    };
    let card = s.connect(reader, Share::Shared, Proto::Any).unwrap();

    // cancel: the card had it; the phone activates it again, then interrupted.
    let running = call(card);
    stopped(&mut p, 1, 1041);
    p.send(&card_in(1042));
    p.send(r#"{"type": "response", "id": 1, "outcome": "interrupted", "us": 1200}"#);
    let (mut card, r) = running.join().unwrap();
    assert_eq!(r, Err(Error::Cancelled));
    assert!(
        card.stall().is_none() && s.stalls().is_empty(),
        "not stalled"
    );
    assert!(card
        .explain(Error::Cancelled)
        .unwrap()
        .starts_with("Stopped while the card had it"));
    stop.store(false, Ordering::SeqCst);
    assert_eq!(card.transmit(&SELECT, 258), Err(Error::ResetCard));
    card.reconnect(Share::Shared, Proto::Any, Disp::Leave)
        .unwrap();

    // Cancelled before the card had it: the same card goes on.
    let running = call(card);
    stopped(&mut p, 2, 1042);
    p.send(r#"{"type": "response", "id": 2, "outcome": "cancelled", "us": 0}"#);
    let (card, r) = running.join().unwrap();
    assert_eq!(r, Err(Error::Cancelled));
    assert_eq!(
        card.explain(Error::Cancelled).as_deref(),
        Some("Stopped before it reached the card.")
    );
    stop.store(false, Ordering::SeqCst);
    let running = call(card);
    let Some(Pc::Command(c)) = p.read() else {
        panic!("the command")
    };
    assert_eq!((c.id, c.card), (3, 1042));
    p.send(r#"{"type": "response", "id": 3, "outcome": "ok", "answer": "90 00", "us": 3000}"#);
    let (card, r) = running.join().unwrap();
    assert_eq!(r, Ok(vec![0x90, 0x00]));
    assert!(matches!(p.read(), Some(Pc::Meaning { id: 3, .. })));

    // cancel-after-answer: the card answered as the phone closed it: the answer is the
    // call's, and the connection then gives SCARD_W_RESET_CARD.
    let running = call(card);
    stopped(&mut p, 4, 1042);
    p.send(&card_in(1043));
    p.send(r#"{"type": "response", "id": 4, "outcome": "ok", "answer": "6A 82", "us": 1150000}"#);
    let (mut card, r) = running.join().unwrap();
    assert_eq!(r, Ok(vec![0x6A, 0x82]));
    assert!(matches!(p.read(), Some(Pc::Meaning { id: 4, .. })));
    stop.store(false, Ordering::SeqCst);
    assert_eq!(card.transmit(&SELECT, 258), Err(Error::ResetCard));
    drop(p);
    drop(l);
}

/// A stop asked before the command goes: nothing is sent, and the call fails at once.
#[test]
fn over_tls_a_command_stopped_before_it_goes_is_never_sent() {
    let phones = Phones::default();
    let (l, pc, phone, _notes, _) = listening_with(&phones, Limits::SPEC);
    let reader = "Phone Pixel 6 (NFC)";
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    p.send(CARD);
    soon("the card", || phones.activation(reader) == Some(1041));
    let (link, _) = phones.why_not(reader).unwrap();
    let stop = link::Stop::default();
    stop.ask();
    assert_eq!(link.cancel(&stop), Duration::ZERO, "nothing on its way");
    let command = link::Command {
        apdu: SELECT.to_vec(),
        timeout: Duration::from_secs(10),
        words: crate::reader::phone::words(&SELECT, None),
    };
    let r = link.transmit(1041, &command, Duration::from_secs(15), &stop);
    assert_eq!(r, Err(Failure::Cancelled));
    // The next command is the first sent: id 1.
    stop.clear();
    let running =
        std::thread::spawn(move || link.transmit(1041, &command, Duration::from_secs(15), &stop));
    let Some(Pc::Command(c)) = p.read() else {
        panic!("the command")
    };
    assert_eq!(c.id, 1);
    p.send(r#"{"type": "response", "id": 1, "outcome": "ok", "answer": "90 00", "us": 3000}"#);
    assert!(running.join().unwrap().is_ok());
    drop(p);
    drop(l);
}

/// A call that waited its turn has its whole time once its command goes: counted from its
/// start, it would give up before the link's deadline, saying the phone didn't answer.
#[test]
fn over_tls_a_call_s_time_starts_once_its_turn_comes() {
    let phones = Phones::default();
    let (l, pc, phone, _notes, _) = listening_with(&phones, Limits::SPEC);
    let reader = "Phone Pixel 6 (NFC)";
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    p.send(CARD);
    soon("the card", || phones.activation(reader) == Some(1041));
    let (link, _) = phones.why_not(reader).unwrap();
    let command = link::Command {
        apdu: SELECT.to_vec(),
        timeout: Duration::from_secs(10),
        words: crate::reader::phone::words(&SELECT, None),
    };
    let call = |wait: Duration| {
        let (link, command) = (link.clone(), command.clone());
        std::thread::spawn(move || link.transmit(1041, &command, wait, &link::Stop::default()))
    };
    let first = call(Duration::from_secs(5));
    let Some(Pc::Command(c)) = p.read() else {
        panic!("the first command")
    };
    assert_eq!(c.id, 1);
    // The second waits its turn 1.5 s, then the phone takes 1 s more: within its 2 s.
    let second = call(Duration::from_secs(2));
    std::thread::sleep(Duration::from_millis(1500));
    p.send(r#"{"type": "response", "id": 1, "outcome": "ok", "answer": "90 00", "us": 3000}"#);
    assert!(first.join().unwrap().is_ok());
    let c = loop {
        match p.read() {
            Some(Pc::Command(c)) => break c,
            Some(Pc::Meaning { .. }) => {}
            other => panic!("the second command: {other:?}"),
        }
    };
    assert_eq!(c.id, 2);
    std::thread::sleep(Duration::from_secs(1));
    p.send(r#"{"type": "response", "id": 2, "outcome": "ok", "answer": "90 00", "us": 3000}"#);
    assert_eq!(
        second.join().unwrap().map(|a| a.bytes),
        Ok(vec![0x90, 0x00])
    );
    drop(p);
    drop(l);
}

/// §9.5: a command tells the phone who sends it, whether the person approved it, and the
/// number its exchange is listed by; the commands of one call share it.
#[test]
fn over_tls_a_command_tells_the_phone_who_sends_it_and_its_exchange_s_number() {
    use crate::reader::{Origin, Proto, Sender, Share};
    let phones = Phones::default();
    let (l, pc, phone, _notes, _) = listening_with(&phones, Limits::SPEC);
    let reader = "Phone Pixel 6 (NFC)";
    let pcsc = crate::reader::fake::FakeSystem::with_card("PC/SC Reader 0", &[0x3B, 0x00]);
    let mut s = (crate::reader::phone::opener(pcsc.raw_opener(), phones.clone()))().unwrap();
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    p.send(CARD);
    soon("the card", || phones.activation(reader) == Some(1041));
    let mut card = s.connect(reader, Share::Shared, Proto::Any).unwrap();
    let mut shown = Vec::new();
    let mut send = |card: Box<dyn crate::reader::CardLink>, apdu: Vec<u8>| {
        let call = std::thread::spawn(move || {
            let mut card = card;
            let r = card.transmit(&apdu, 258);
            (card, r)
        });
        let Some(Pc::Command(c)) = p.read() else {
            panic!("the command")
        };
        shown.push(c.show);
        p.send(&format!(
            r#"{{"type": "response", "id": {}, "outcome": "ok", "answer": "90 00", "us": 3000}}"#,
            c.id
        ));
        let (card, r) = call.join().unwrap();
        assert_eq!(r, Ok(vec![0x90, 0x00]));
        assert!(matches!(p.read(), Some(Pc::Meaning { .. })));
        card
    };
    // An agent's VERIFY, which the person approved, then its GET RESPONSE: one exchange.
    card.sent_by(Sender {
        origin: Origin::Agent,
        exchange: 7,
        within: None,
        cleared: Some(crate::reader::Clearance::Approved),
    });
    card = send(card, vec![0x00, 0x20, 0x00, 0x80, 0x02, 0x12, 0x34]);
    card = send(card, vec![0x00, 0xC0, 0x00, 0x00, 0x02]);
    // The person's SELECT, listed by 0: the window's first entry, sent as it is.
    card.sent_by(Sender {
        origin: Origin::Person,
        exchange: 0,
        within: None,
        cleared: None,
    });
    drop(send(card, SELECT.to_vec()));
    let show = |name: &str, reads, from, approved, exchange| Show {
        name: name.into(),
        reads,
        from,
        approved,
        exchange,
    };
    assert_eq!(
        shown,
        [
            show("VERIFY", false, Origin::Agent, true, 7),
            show("GET RESPONSE", true, Origin::Agent, false, 7),
            show("SELECT", true, Origin::Person, false, 0),
        ]
    );
    drop(p);
    drop(l);
}

#[test]
fn over_tls_a_linked_phone_is_a_reader_its_card_answers_and_a_link_s_end_fails_the_call() {
    use crate::reader::{Proto, Share};
    let phones = Phones::default();
    let (l, pc, phone, _notes, _) = listening_with(&phones, Limits::SPEC);
    let reader = "Phone Pixel 6 (NFC)";
    let pcsc = crate::reader::fake::FakeSystem::with_card("PC/SC Reader 0", &[0x3B, 0x00]);
    let mut s = (crate::reader::phone::opener(pcsc.raw_opener(), phones.clone()))().unwrap();
    assert_eq!(
        s.connect(reader, Share::Shared, Proto::Any).err(),
        Some(crate::reader::Error::ReaderUnavailable),
        "not linked"
    );
    let mut p = Linked::connect(l.port(), &phone, pc.fingerprint);
    p.send(HELLO);
    assert!(matches!(p.read(), Some(Pc::Hello(_))));
    p.send(READER);
    p.send(CARD);
    soon("the card", || phones.activation(reader) == Some(1041));
    let mut card = s.connect(reader, Share::Shared, Proto::Any).unwrap();
    assert_eq!(
        card.status().unwrap().atr,
        [0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05]
    );
    let call = std::thread::spawn(move || {
        let r = card.transmit(&SELECT, 258);
        (card, r)
    });
    let Some(Pc::Command(command)) = p.read() else {
        panic!("the command")
    };
    assert_eq!((command.id, command.card), (1, 1041));
    assert_eq!(command.apdu, SELECT);
    assert_eq!(command.timeout, 10_000, "10 s by default (§9.3)");
    assert_eq!(command.show.name, "SELECT");
    assert!(command.show.reads);
    p.send(r#"{"type": "response", "id": 1, "outcome": "ok", "answer": "6A 82", "us": 3000}"#);
    let (mut card, r) = call.join().unwrap();
    assert_eq!(r, Ok(vec![0x6A, 0x82]));
    let Some(Pc::Meaning { id: 1, text }) = p.read() else {
        panic!("its meaning")
    };
    assert_eq!(Some(text), crate::iso::sw_meaning(0x6A, 0x82));

    // The link ends while a command awaits its response: the call fails, and the reader is
    // no longer linked.
    let call = std::thread::spawn(move || {
        let r = card.transmit(&SELECT, 258);
        (card, r)
    });
    let Some(Pc::Command(command)) = p.read() else {
        panic!("the command")
    };
    assert_eq!(command.id, 2);
    drop(p);
    let (card, r) = call.join().unwrap();
    assert_eq!(r, Err(crate::reader::Error::ReaderUnavailable));
    assert!(card
        .explain(crate::reader::Error::ReaderUnavailable)
        .unwrap()
        .starts_with("The link to the phone ended during this command"));
    soon("gone", || phones.activation(reader).is_none());
    drop(l);
}
