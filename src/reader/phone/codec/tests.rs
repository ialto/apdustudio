// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The codec against the phone link's vectors and transcripts (`tests/phone-link`), and the
//! framing's limits. The test files are read with serde_json, not with the codec's own reader.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::path::PathBuf;

use serde_json::Value as J;

use super::*;
use crate::reader::phone::{clean_name, json, reader_name};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/phone-link")
}

fn vectors(kind: &str) -> Vec<J> {
    let text = std::fs::read_to_string(folder().join("vectors.jsonl")).expect("vectors.jsonl");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<J>(l).expect("a vector"))
        .filter(|v| v["vector"] == kind)
        .collect()
}

/// A line as `encode` writes it, without its line feed.
fn body(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").expect("a line feed at the end")
}

fn str_of<'a>(v: &'a J, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{key} in {v}"))
}

fn ints_of(v: &J, key: &str) -> Vec<u64> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} in {v}"))
        .iter()
        .map(|n| n.as_u64().expect("an integer"))
        .collect()
}

#[test]
fn the_hex_vectors() {
    let all = vectors("hex");
    assert!(all.len() >= 11);
    for v in all {
        let text = str_of(&v, "text");
        let read = from_hex(text);
        assert_eq!(read.is_some(), v["valid"] == true, "{text:?}");
        if let Some(bytes) = read {
            assert_eq!(Some(bytes.len() as u64), v["bytes"].as_u64(), "{text:?}");
            assert_eq!(to_hex(&bytes), text);
        }
    }
}

#[test]
fn the_message_vectors() {
    let all = vectors("message");
    assert!(all.len() >= 61);
    for v in all {
        let line = match v["line"].as_str() {
            Some(line) => line.as_bytes().to_vec(),
            None => from_hex(str_of(&v, "line_hex")).expect("line_hex"),
        };
        let (why, valid) = (str_of(&v, "why"), v["valid"] == true);
        match str_of(&v, "from") {
            "phone" => {
                let read = decode_phone(&line);
                assert_eq!(read.is_ok(), valid, "{why}: {read:?}");
                if let Ok(m) = read {
                    assert_eq!(decode_phone(body(&m.encode())), Ok(m), "{why}");
                }
            }
            "pc" => {
                let read = decode_pc(&line);
                assert_eq!(read.is_ok(), valid, "{why}: {read:?}");
                if let Ok(m) = read {
                    assert_eq!(decode_pc(body(&m.encode())), Ok(m), "{why}");
                }
            }
            from => panic!("from {from}"),
        }
    }
}

#[test]
fn the_clean_vectors() {
    let all = vectors("clean");
    assert!(all.len() >= 11);
    for v in all {
        let why = str_of(&v, "why");
        let Ok(json::Value::Str(raw)) = json::parse(str_of(&v, "json")) else {
            panic!("{why}: not a JSON string");
        };
        let cleaned = clean_name(&raw);
        assert_eq!(cleaned, str_of(&v, "cleaned"), "{why}");
        assert_eq!(reader_name(&cleaned), str_of(&v, "reader"), "{why}");
    }
}

#[test]
fn the_versions_of_pair_and_hello_are_read_before_the_rest() {
    let read = |line: &str| opening(line.as_bytes());
    assert_eq!(
        read(r#"{"type": "hello", "versions": [2, 3], "device": "Pixel 6", "x": null}"#),
        Some(Opening {
            versions: vec![2, 3],
            device: Some("Pixel 6".into()),
        })
    );
    assert_eq!(
        read(r#"{"versions": [4], "type": "pair", "device": 6, "token": 1}"#),
        Some(Opening {
            versions: vec![4],
            device: None,
        })
    );
    let long = format!(
        r#"{{"type": "hello", "versions": [2], "device": "{}"}}"#,
        "x".repeat(41)
    );
    assert_eq!(read(&long).unwrap().device, None);
    // Nothing for another message, versions written otherwise, or a line that isn't one JSON
    // object: the whole decoding says what is wrong.
    for line in [
        r#"{"type": "reader", "versions": [2]}"#,
        r#"{"type": "hello"}"#,
        r#"{"type": "hello", "versions": [0]}"#,
        r#"{"type": "hello", "versions": [2.0]}"#,
        r#"{"type": "hello", "versions": []}"#,
        r#"{"type": "hello", "versions": [2], "versions": [3]}"#,
        r#"[{"type": "hello", "versions": [2]}]"#,
        r#"{"type": "hello", "versions": [2], "device": "\ud800"}"#,
        "{\"type\": \"hello\", \"versions\": [2]}\r",
    ] {
        assert_eq!(read(line), None, "{line}");
    }
}

#[test]
fn the_version_vectors() {
    let all = vectors("version");
    assert!(all.len() >= 6);
    for v in all {
        let got = choose_version(&ints_of(&v, "phone"), &ints_of(&v, "pc"));
        let want = match (v["chosen"].as_u64(), v["update"].as_str()) {
            (Some(chosen), None) => Ok(chosen),
            (None, Some("apdustudio")) => Err(Update::ApduStudio),
            (None, Some("app")) => Err(Update::App),
            _ => panic!("{v}"),
        };
        assert_eq!(got, want, "{v}");
    }
    assert_eq!(choose_version(&[2], VERSIONS), Ok(2));
    assert_eq!(
        choose_version(&[1], VERSIONS),
        Err(Update::App),
        "version 1 is gone"
    );
}

/// The messages of the transcripts that are meant to be protocol errors: (file, line).
const MALFORMED: &[(&str, usize)] = &[("bad-message-from-pc", 7)];

/// The lines of a later version that version 2 can't read whole, whose `type` and `versions`
/// it reads first (§7).
const OPENED_ONLY: &[(&str, usize)] = &[("version-hello-unreadable", 3)];

#[test]
fn every_message_of_the_transcripts_reads_and_is_written_back_as_it_was() {
    let mut files = 0;
    let mut messages = 0;
    for entry in std::fs::read_dir(folder()).expect("tests/phone-link") {
        let path = entry.expect("an entry").path();
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if path.extension().is_none_or(|e| e != "jsonl") || name == "vectors" {
            continue;
        }
        files += 1;
        let text = std::fs::read_to_string(&path).expect("a transcript");
        for (i, line) in text.lines().enumerate().skip(1) {
            let at = format!("{name}:{}", i + 1);
            let v: J = serde_json::from_str(line).unwrap_or_else(|e| panic!("{at}: {e}"));
            for end in ["phone", "pc"] {
                let Some(message) = v.get(end) else { continue };
                messages += 1;
                let raw = serde_json::to_vec(message).expect("JSON");
                let written = match end {
                    "phone" => decode_phone(&raw).map(|m| m.encode()),
                    _ => decode_pc(&raw).map(|m| m.encode()),
                };
                if MALFORMED.contains(&(name, i + 1)) {
                    assert!(written.is_err(), "{at} reads, though it is malformed");
                    continue;
                }
                if OPENED_ONLY.contains(&(name, i + 1)) {
                    assert!(written.is_err(), "{at} reads whole");
                    assert!(opening(&raw).is_some(), "{at}: no type and versions read");
                    continue;
                }
                let written = written.unwrap_or_else(|e| panic!("{at}: {e}"));
                let back: J = serde_json::from_slice(&written).expect("JSON");
                // Fields this end doesn't know are left out when it writes the message again.
                if !name.starts_with("unknown-fields") {
                    assert_eq!(&back, message, "{at}");
                }
            }
        }
    }
    // Version 1's: 58 transcripts, 380 messages. A file added is read as well.
    assert!(files >= 58, "{files} transcripts");
    assert!(messages >= 380, "{messages} messages");
}

#[test]
fn the_card_s_optional_facts() {
    let card = |extra: &str| {
        decode_phone(
            format!(
                r#"{{"type":"card","state":"in","card":5,"cause":"arrived","tech":"A","uid":"08 B2 34 56","atqa":"44 00","sak":"00","atr":"3B 8F 80 01 80 4F 0C A0 00 00 03 06 03 00 03 00 00 00 00 68","max_command":283,"extended":true,"max_frame":253{extra}}}"#
            )
            .as_bytes(),
        )
    };
    let classes = |extra: &str| match card(extra) {
        Ok(Phone::Card(Card::In { tag, .. })) => tag.storage_classes,
        other => panic!("{extra}: {other:?}"),
    };
    assert_eq!(classes(""), []);
    // The order the phone gives; a word this end doesn't know left out, as the list is open.
    assert_eq!(
        classes(r#","storage_classes":["mifare_ultralight","x_9","mifare_classic"]"#),
        [StorageClass::MifareUltralight, StorageClass::MifareClassic]
    );
    assert_eq!(classes(r#","storage_classes":["later_class_2"]"#), []);
    let err = |extra: &str| card(extra).unwrap_err().0;
    assert_eq!(
        err(r#","storage_classes":["mifare_classic","Mifare"]"#),
        "card storage_classes: \"Mifare\" isn't a word of 1 to 32 lower-case letters, digits \
         and _."
    );
    assert_eq!(
        err(r#","storage_classes":["x_9","x_9"]"#),
        "card storage_classes: \"x_9\" given twice."
    );
    for bad in [
        r#","storage_classes":[]"#,
        r#","storage_classes":null"#,
        r#","storage_classes":[null]"#,
        r#","storage_classes":["é"]"#,
        r#","storage_classes":["a-b"]"#,
        r#","storage_classes":[" a"]"#,
    ] {
        assert!(card(bad).is_err(), "{bad}");
    }
    // Written again without the words it left out, and not at all when none is left.
    let m = card(r#","storage_classes":["later_class_2"]"#).unwrap();
    assert!(!String::from_utf8(m.encode()).unwrap().contains("storage"));
}

#[test]
fn errors_name_the_message_and_the_field() {
    let err = |line: &str| decode_phone(line.as_bytes()).unwrap_err().0;
    assert_eq!(
        err(r#"{"type":"reader","state":"sleeping"}"#),
        "reader state: not one of ready, away, nfc_off, nfc_stuck."
    );
    assert_eq!(err(r#"{"type":"reader"}"#), "reader state: missing.");
    assert_eq!(
        err(r#"{"type":"reader","state":null}"#),
        "reader state: null where a word belongs."
    );
    assert_eq!(
        err(r#"{"type":"response","id":1,"outcome":"ok","answer":"90 00","us":1.0}"#),
        "response us: a number that isn't a plain integer where an integer belongs."
    );
    assert_eq!(
        err(r#"{"type":"response","id":1,"outcome":"ok","answer":"90","us":0}"#),
        "response answer: 1 byte, where 2 to 65538 belong."
    );
    assert_eq!(
        err(r#"{"type":"ping"}"#),
        "ping: a message the PC sends, not the phone."
    );
    assert_eq!(
        err(r#"{"type":"bogus"}"#),
        "type: \"bogus\" isn't a message."
    );
    assert_eq!(
        err(r#"{"type":5}"#),
        "type: an integer where a word belongs."
    );
    assert_eq!(err(r#"{"kind":"pong"}"#), "a message without a type.");
    assert_eq!(err("[1]"), "a line that holds an array, not an object.");
    let pc = decode_pc(
        br#"{"type":"command","id":1,"card":1,"apdu":"00 A4 04 00","timeout":5,"show":{"name":"","reads":1,"from":"person","approved":false,"exchange":1}}"#,
    )
    .unwrap_err()
    .0;
    assert_eq!(
        pc,
        "command show.reads: an integer where a boolean belongs."
    );
}

#[test]
fn a_line_is_one_object_in_utf_8_without_a_carriage_return() {
    for bad in [
        &b""[..],
        b" ",
        b"{\"type\":\"pong\"}\r",
        b"{\"type\":\"pong\",\r\"x\":1}",
        b"{\"type\":\"pong\"}\n",
        b"\xEF\xBB\xBF{\"type\":\"pong\"}",
        b"{\"type\":\"pong\"} {}",
        b"{\"type\":\"pong\",\"x\":\"\xFF\"}",
        b"{\"type\":\"pong\",\"x\":\"\xC3\"}",
    ] {
        assert!(
            decode_phone(bad).is_err(),
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
    // Tabs and spaces between tokens; no other space.
    assert_eq!(decode_phone(b"\t{ \"type\"\t:\"pong\" } "), Ok(Phone::Pong));
    for space in ["\u{C}", "\u{B}", "\u{A0}", "\u{3000}"] {
        let line = format!("{{{space}\"type\":\"pong\"}}");
        assert!(decode_phone(line.as_bytes()).is_err(), "{line:?}");
    }
}

#[test]
fn bytes_that_arent_utf_8_are_no_message() {
    let line = |inside: &[u8]| [&b"{\"type\":\"pong\",\"x\":\""[..], inside, b"\"}"].concat();
    assert_eq!(
        decode_phone(&line("\u{10FFFF}\u{FEFF}Ã©".as_bytes())),
        Ok(Phone::Pong)
    );
    for bad in [
        &b"\xED\xA0\x80"[..],    // a surrogate, U+D800, encoded
        b"\xED\xBF\xBF",         // U+DFFF
        b"\xC0\xAF",             // an overlong slash
        b"\xE0\x80\xAF",         // the same, on three bytes
        b"\xF0\x80\x80\xAF",     // on four
        b"\xF4\x90\x80\x80",     // past U+10FFFF
        b"\xF8\x88\x80\x80\x80", // five bytes
        b"\xC3",                 // cut short
        b"\xE2\x82",
        b"\x80", // a continuation alone
        b"\xFE",
    ] {
        let message = decode_phone(&line(bad)).unwrap_err().0;
        assert_eq!(message, "bytes that aren't UTF-8.", "{bad:02X?}");
        assert!(decode_pc(&[bad, &b"{\"type\":\"ping\"}"[..]].concat()).is_err());
    }
    // A byte order mark is UTF-8, but no space of JSON's: before the object, no message.
    assert!(decode_phone(b"\xEF\xBB\xBF{\"type\":\"pong\"}").is_err());
}

#[test]
fn the_line_s_object_is_level_1_of_16() {
    let pong = |levels: usize| {
        let inner = levels - 1;
        format!(
            "{{\"type\":\"pong\",\"later\":{}{}}}",
            "[".repeat(inner),
            "]".repeat(inner)
        )
    };
    assert_eq!(decode_phone(pong(16).as_bytes()), Ok(Phone::Pong));
    let e = decode_phone(pong(17).as_bytes()).unwrap_err().0;
    assert!(e.contains("nested more than 16 deep"), "{e}");
}

#[test]
fn each_end_sends_its_own_words() {
    let phone = |l: &str| decode_phone(l.as_bytes());
    let pc = |l: &str| decode_pc(l.as_bytes());
    // bye: stopped from the phone only, replaced from the PC only.
    assert_eq!(
        phone(r#"{"type":"bye","reason":"stopped"}"#),
        Ok(Phone::Bye(Bye::Stopped))
    );
    assert!(phone(r#"{"type":"bye","reason":"replaced"}"#).is_err());
    assert_eq!(
        pc(r#"{"type":"bye","reason":"replaced"}"#),
        Ok(Pc::Bye(Bye::Replaced))
    );
    assert!(pc(r#"{"type":"bye","reason":"stopped"}"#).is_err());
    // error: the phone sends protocol only.
    assert!(phone(r#"{"type":"error","code":"protocol","text":"x"}"#).is_ok());
    assert!(phone(r#"{"type":"error","code":"no_response","text":"x"}"#).is_err());
    assert!(pc(r#"{"type":"error","code":"no_response","text":"x"}"#).is_ok());
    // version's versions, required with it only.
    assert!(pc(r#"{"type":"error","code":"version","text":"x"}"#).is_err());
    assert_eq!(
        pc(r#"{"type":"error","code":"version","text":"","versions":[2]}"#),
        Ok(Pc::Error(LinkError::new(Code::Version, "")))
    );
    // Messages of the other end.
    for ty in ["pair", "reader", "card", "response", "pong"] {
        assert!(pc(&format!(r#"{{"type":"{ty}"}}"#)).is_err(), "{ty}");
    }
    for ty in ["paired", "command", "cancel", "reset", "meaning", "ping"] {
        assert!(phone(&format!(r#"{{"type":"{ty}"}}"#)).is_err(), "{ty}");
    }
}

#[test]
fn fields_that_dont_apply_are_left_aside() {
    let phone = |l: &str| decode_phone(l.as_bytes());
    // A reset's ok has no answer; an answer to anything but ok doesn't apply.
    assert_eq!(
        phone(r#"{"type":"response","id":2,"outcome":"ok","us":40000}"#),
        Ok(Phone::Response(Response {
            id: 2,
            outcome: Outcome::Ok,
            answer: None,
            us: 40000,
            nfc_timeout: None,
        }))
    );
    assert_eq!(
        phone(r#"{"type":"response","id":2,"outcome":"lost","answer":5,"us":0}"#),
        Ok(Phone::Response(Response {
            id: 2,
            outcome: Outcome::Lost,
            answer: None,
            us: 0,
            nfc_timeout: None,
        }))
    );
    // The NFC timeout the phone used goes with a timeout only (§9.3).
    assert_eq!(
        phone(r#"{"type":"response","id":2,"outcome":"failed","nfc_timeout":"x","us":0}"#),
        Ok(Phone::Response(Response {
            id: 2,
            outcome: Outcome::Failed,
            answer: None,
            us: 0,
            nfc_timeout: None,
        }))
    );
    assert_eq!(
        phone(r#"{"type":"response","id":2,"outcome":"timeout","nfc_timeout":1570,"us":1571000}"#),
        Ok(Phone::Response(Response {
            id: 2,
            outcome: Outcome::Timeout,
            answer: None,
            us: 1_571_000,
            nfc_timeout: Some(1570),
        }))
    );
    for bad in [r#""1570""#, "0", "-1"] {
        let line = format!(
            r#"{{"type":"response","id":2,"outcome":"timeout","nfc_timeout":{bad},"us":0}}"#
        );
        assert!(phone(&line).is_err(), "{line}");
    }
    // A token in hello, historical bytes for type B, an ATQA for an NFC-V card.
    assert!(phone(
        r#"{"type":"hello","versions":[2],"app":"0.1.0","device":"Pixel 6","token":null}"#
    )
    .is_ok());
    let b = phone(
        r#"{"type":"card","state":"in","card":7,"cause":"reset","tech":"B","uid":"A1 23 45 67","atr":"3B 88 80 01 A1 23 45 67 00 81 71 00 59","historical":"zz","application_data":"A1 23 45 67","protocol_info":"00 81 71","max_command":261,"extended":false}"#,
    );
    assert!(
        matches!(
            b,
            Ok(Phone::Card(Card::In {
                historical: None,
                ..
            }))
        ),
        "{b:?}"
    );
    assert!(phone(r#"{"type":"card","state":"in","card":8,"cause":"arrived","tech":"V","uid":"A1 23 45 67 89 AB 41 F0","dsfid":"00","response_flags":"00","atqa":1,"atr":"3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63","max_command":283,"extended":true,"max_frame":253}"#).is_ok());
    // A pair's token is 16 bytes.
    let pair = |token: &str| {
        phone(&format!(
            r#"{{"type":"pair","versions":[2],"app":"0.1.0","device":"Pixel 6","token":"{token}"}}"#
        ))
    };
    assert!(pair(&to_hex(&[0xA1; 16])).is_ok());
    assert!(pair(&to_hex(&[0xA1; 15])).is_err());
}

#[test]
fn every_message_is_written_so_it_reads_back() {
    let limits = Limits {
        max_command: 65_544,
        extended: true,
    };
    let hello = Hello {
        versions: vec![1, 2],
        app: "0.1.0".into(),
        device: "Pixel \"6\"\u{1F4F1}".into(),
        limits: Some(limits),
    };
    let tag = |tech| Tag {
        uid: vec![0xA1, 0x23, 0x45, 0x67, 0x89, 0xAB, 0x41, 0xF0],
        tech,
        storage_classes: Vec::new(),
    };
    // A storage card, its ATR made up as §8.3 lays one out.
    let storage = |card, tag, max_frame: usize| {
        Phone::Card(Card::In {
            card,
            cause: Cause::Arrived,
            tag,
            atr: vec![
                0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x0B, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x63,
            ],
            historical: None,
            limits: Limits {
                max_command: max_frame + 30,
                extended: true,
            },
            hi_layer_response: None,
            max_frame: Some(max_frame),
        })
    };
    let phones = [
        Phone::Pair {
            hello: hello.clone(),
            token: [0xF0; 16],
        },
        Phone::Hello(Hello {
            limits: None,
            ..hello
        }),
        Phone::Reader(ReaderState::NfcStuck),
        Phone::Card(Card::In {
            card: INT_MAX,
            cause: Cause::Reset,
            tag: tag(Tech::A {
                atqa: [0x04, 0x00],
                sak: 0x20,
            }),
            atr: vec![0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05],
            historical: Some(vec![0x41, 0x50, 0x44, 0x55]),
            limits,
            hi_layer_response: None,
            max_frame: None,
        }),
        Phone::Card(Card::In {
            card: 4,
            cause: Cause::Arrived,
            tag: Tag {
                storage_classes: vec![StorageClass::MifareClassic],
                ..tag(Tech::B {
                    application_data: [0xA1, 0x23, 0x45, 0x67],
                    protocol_info: vec![0x00, 0x81, 0x71],
                })
            },
            atr: vec![
                0x3B, 0x88, 0x80, 0x01, 0xA1, 0x23, 0x45, 0x67, 0x00, 0x81, 0x71, 0x00, 0x59,
            ],
            historical: None,
            limits,
            hi_layer_response: Some(vec![0xA1, 0x23]),
            max_frame: None,
        }),
        storage(
            1,
            Tag {
                storage_classes: vec![StorageClass::MifareUltralight, StorageClass::MifareClassic],
                ..tag(Tech::B {
                    application_data: [0xA1, 0x23, 0x45, 0x67],
                    protocol_info: vec![0x00, 0x81, 0x71, 0x00],
                })
            },
            1,
        ),
        storage(
            2,
            tag(Tech::F {
                pmm: [0xA1; 8],
                system_code: [0xA1, 0x23],
            }),
            255,
        ),
        storage(
            3,
            tag(Tech::V {
                dsfid: 0,
                response_flags: 0,
            }),
            FRAME_MAX,
        ),
        Phone::Card(Card::Out { card: 3 }),
        Phone::Response(Response {
            id: 9,
            outcome: Outcome::Ok,
            answer: Some(vec![0x90; ANSWER_MAX]),
            us: 0,
            nfc_timeout: None,
        }),
        Phone::Response(Response {
            id: 9,
            outcome: Outcome::Interrupted,
            answer: None,
            us: 1,
            nfc_timeout: None,
        }),
        Phone::Response(Response {
            id: 9,
            outcome: Outcome::Timeout,
            answer: None,
            us: 1_571_000,
            nfc_timeout: Some(1570),
        }),
        Phone::Pong,
        Phone::Bye(Bye::Silent),
        Phone::Error(LinkError::new(Code::Protocol, "a\nb")),
    ];
    for m in phones {
        let line = m.encode();
        assert!(line.len() <= LINE_MAX, "{m:?}");
        assert_eq!(decode_phone(body(&line)), Ok(m));
    }
    let welcome = Welcome {
        version: 2,
        app: "1.5.0".into(),
        pc: "DESKTOP-1".into(),
        port: 7816,
        addresses: vec!["192.168.1.20".into(), "10.0.0.5".into()],
    };
    let pcs = [
        Pc::Hello(welcome.clone()),
        Pc::Paired(welcome),
        Pc::Command(Command {
            id: 1,
            card: 1041,
            apdu: vec![0x00; COMMAND_MAX],
            timeout: 600_000,
            reading: true,
            show: Show {
                name: "GET DATA: the card's UID".into(),
                reads: true,
                from: Origin::Agent,
                approved: false,
                exchange: 12,
            },
        }),
        Pc::Command(Command {
            id: 2,
            card: 1041,
            apdu: vec![0x00, 0x20, 0x00, 0x80],
            timeout: 10_000,
            reading: false,
            show: Show {
                name: "VERIFY".into(),
                reads: false,
                from: Origin::Agent,
                approved: true,
                exchange: 13,
            },
        }),
        Pc::Cancel { id: 1 },
        Pc::Reset { id: 2, card: 1041 },
        Pc::Meaning {
            id: 1,
            text: "Success".into(),
        },
        Pc::Ping,
        Pc::Bye(Bye::Replaced),
        Pc::Error(LinkError::new(Code::Version, "no version in common")),
        Pc::Error(LinkError::new(Code::NoResponse, "")),
    ];
    for m in pcs {
        let line = m.encode();
        assert!(line.len() <= LINE_MAX, "{m:?}");
        assert_eq!(decode_pc(body(&line)), Ok(m));
    }
    assert_eq!(
        Pc::Ping.encode(),
        b"{\"type\":\"ping\"}\n".to_vec(),
        "compact, one line"
    );
    assert_eq!(
        LinkError::new(Code::Protocol, &"é".repeat(600)).text,
        "é".repeat(TEXT_MAX)
    );
}

/// Bytes given out a few at a time, with a time limit passed now and then.
struct Drip {
    parts: VecDeque<io::Result<Vec<u8>>>,
}

impl Drip {
    fn new(data: &[u8], size: usize) -> Drip {
        let mut parts = VecDeque::new();
        for (i, chunk) in data.chunks(size).enumerate() {
            if i % 3 == 1 {
                parts.push_back(Err(io::ErrorKind::TimedOut.into()));
            }
            parts.push_back(Ok(chunk.to_vec()));
        }
        Drip { parts }
    }
}

impl Read for Drip {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.parts.pop_front() {
            None => Ok(0),
            Some(Err(e)) => Err(e),
            Some(Ok(mut part)) => {
                let n = part.len().min(buf.len());
                buf[..n].copy_from_slice(&part[..n]);
                if n < part.len() {
                    self.parts.push_front(Ok(part.split_off(n)));
                }
                Ok(n)
            }
        }
    }
}

/// Every line of `from`, a time limit retried, until it ends or a line is too long.
fn all_lines(from: &mut impl Read) -> Vec<Next> {
    let mut lines = Lines::default();
    let mut out = Vec::new();
    loop {
        match lines.read(from) {
            Ok(Next::Line(l)) => out.push(Next::Line(l)),
            Ok(end) => {
                out.push(end);
                return out;
            }
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::TimedOut),
        }
        assert!(lines.kept.len() <= LINE_MAX);
    }
}

#[test]
fn lines_end_at_their_line_feed_whatever_the_reads() {
    let data = b"{\"type\":\"pong\"}\n\n{\"type\":\"ping\"}\nleft";
    let want = vec![
        Next::Line(b"{\"type\":\"pong\"}".to_vec()),
        Next::Line(Vec::new()),
        Next::Line(b"{\"type\":\"ping\"}".to_vec()),
        Next::Closed,
    ];
    for size in 1..=data.len() {
        assert_eq!(all_lines(&mut Drip::new(data, size)), want, "{size}");
    }
}

#[test]
fn a_line_holds_262_144_bytes_at_most_its_line_feed_included() {
    let line = |n: usize| [vec![b'x'; n - 1], vec![b'\n']].concat();
    // Two lines at the limit, back to back, in reads of any size.
    let data = [line(LINE_MAX), line(LINE_MAX), line(3)].concat();
    for size in [1_000, 16_384, 100_000, data.len()] {
        let got = all_lines(&mut Drip::new(&data, size));
        let lengths: Vec<_> = got
            .iter()
            .map(|n| match n {
                Next::Line(l) => l.len(),
                _ => 0,
            })
            .collect();
        assert_eq!(lengths, [LINE_MAX - 1, LINE_MAX - 1, 2, 0], "{size}");
        assert_eq!(got.last(), Some(&Next::Closed));
    }
    // One byte more is too long, found once the limit is passed: what follows isn't read.
    let data = [line(10), line(LINE_MAX + 1), line(10)].concat();
    let got = all_lines(&mut Drip::new(&data, 50_000));
    assert_eq!(got.len(), 2);
    assert_eq!(got[1], Next::TooLong);
    // A line that never ends is too long all the same.
    let mut endless = io::repeat(b'{');
    let mut lines = Lines::default();
    assert_eq!(lines.read(&mut endless).expect("read"), Next::TooLong);
    assert_eq!(lines.kept.len(), LINE_MAX);
}
