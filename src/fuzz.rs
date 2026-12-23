// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Pseudo-random inputs, from a fixed seed, for what reads bytes or text given by a card, a
//! file or a person: the ATR, commands and answers, BER-TLV, `.apdu` scripts, expected
//! answers. None may panic, and the places they find stay within what they read. A failure
//! names the input, so it becomes a test of its own. No dependency: a xorshift generator.

use crate::decode::{self, Field, Span};
use crate::{iso, scenario, tlv};

/// How many inputs each test tries.
const ROUNDS: usize = 20_000;

/// xorshift64*: enough to spread inputs, the same ones at each run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// Bytes: random ones, or a well-formed sample with a few bytes changed, cut or added,
    /// which reaches deeper into a parser than noise does.
    fn bytes(&mut self, samples: &[&[u8]]) -> Vec<u8> {
        let mut b: Vec<u8> = if samples.is_empty() || self.below(3) == 0 {
            (0..self.below(64)).map(|_| self.next() as u8).collect()
        } else {
            samples[self.below(samples.len())].to_vec()
        };
        for _ in 0..self.below(4) {
            match self.below(3) {
                0 if !b.is_empty() => {
                    let i = self.below(b.len());
                    b[i] = self.next() as u8;
                }
                1 if !b.is_empty() => b.truncate(self.below(b.len())),
                _ => b.push(self.next() as u8),
            }
        }
        b
    }
}

/// Every place a field (or one inside it) names is within `len` bytes.
fn within(fields: &[Field], len: usize, input: &[u8]) {
    for f in fields {
        match f.at {
            Span::None => {}
            Span::Bytes { first, len: n } => assert!(
                first.checked_add(n).is_some_and(|end| end <= len),
                "{} at bytes {first}+{n}, past {len}, in {input:02X?}",
                f.name
            ),
            Span::Bits { first, len: n } => assert!(
                first.checked_add(n).is_some_and(|end| end <= len * 8),
                "{} at bits {first}+{n}, past {len} bytes, in {input:02X?}",
                f.name
            ),
        }
        within(&f.children, len, input);
    }
}

#[test]
fn atrs_decode_without_panicking_within_their_bytes() {
    let samples: &[&[u8]] = &[
        &[
            0x3B, 0x88, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x77, 0x81, 0x80, 0x00, 0x7F,
        ],
        &[0x3B, 0x65, 0x00, 0x00, 0x41, 0x50, 0x44, 0x55, 0x31],
        &[
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x6A,
        ],
        &[
            0x3B, 0xFF, 0x18, 0x00, 0xFF, 0x81, 0x31, 0xFE, 0x41, 0x50, 0x44, 0x55, 0x01, 0x02,
        ],
        &[0x3B, 0x83, 0x80, 0x01, 0x53, 0x41, 0x4D, 0x5D],
    ];
    let mut r = Rng(0x00A7_2026);
    for _ in 0..ROUNDS {
        let atr = r.bytes(samples);
        let fields = decode::atr(&atr);
        within(&fields, atr.len(), &atr);
        let _ = decode::to_text(&fields, &atr);
    }
}

#[test]
fn commands_and_answers_decode_without_panicking_within_their_bytes() {
    let samples: &[&[u8]] = &[
        &[
            0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x00,
        ],
        &[0x00, 0xB2, 0x01, 0x0C, 0x00],
        &[0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34],
        &[0x80, 0xCA, 0xDF, 0x20, 0x00],
        &[0x00, 0xB0, 0x00, 0x00, 0x00, 0x01, 0x00],
        &[0xFF, 0xCA, 0x00, 0x00, 0x00],
        &[
            0x6F, 0x0E, 0x84, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0xA5, 0x04, 0x50, 0x02,
            0x44, 0x4D, 0x90, 0x00,
        ],
        &[0x61, 0x05],
        &[0x6A, 0x83],
    ];
    let mut r = Rng(0x7816_0004);
    for _ in 0..ROUNDS {
        let cmd = r.bytes(samples);
        let resp = r.bytes(samples);
        let fields = decode::command(&cmd);
        within(&fields, cmd.len(), &cmd);
        let _ = decode::to_text(&fields, &cmd);
        let _ = iso::parse_command(&cmd);
        let answer = decode::response_to(Some(&cmd), &resp);
        within(&answer, resp.len(), &resp);
        let _ = decode::to_text(&answer, &resp);
        within(&decode::response(&resp), resp.len(), &resp);
        let _ = iso::sw_problem(&resp);
    }
}

#[test]
fn ber_tlv_decodes_without_panicking_within_its_bytes() {
    let samples: &[&[u8]] = &[
        &[
            0x6F, 0x0E, 0x84, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0xA5, 0x04, 0x50, 0x02,
            0x44, 0x4D,
        ],
        &[
            0xE1, 0x0A, 0x50, 0x08, b'R', b'e', b'c', b'o', b'r', b'd', b' ', b'1',
        ],
        &[0xDF, 0x20, 0x02, 0x00, 0x2A],
        &[0xFF, 0x20, 0x81, 0x03, 0xDF, 0x22, 0x00],
        &[0x7F, 0x49, 0x82, 0x00, 0x03, 0x86, 0x01, 0x04],
    ];
    let mut r = Rng(0x0BE7_1F00);
    for _ in 0..ROUNDS {
        let data = r.bytes(samples);
        for fields in [tlv::decode(&data), tlv::decode_any(&data)]
            .into_iter()
            .flatten()
        {
            within(&fields, data.len(), &data);
            let _ = decode::to_text(&fields, &data);
        }
        let _ = tlv::first_tag(&data);
    }
}

#[test]
fn apdu_scripts_and_expected_answers_read_without_panicking() {
    const PIECES: &[&str] = &[
        "apdustudio-script 1\n",
        "card: ",
        "reader: ",
        "step: ",
        "expect: ",
        "atr: ",
        "code: ",
        "00 A4 04 00",
        "3F00",
        "<PIN, 4 bytes>",
        "<",
        ">",
        "?? ",
        "*",
        "# a comment\n",
        "\n",
        " ",
        "\t",
        "\r\n",
        "90 00",
        "6?",
        "zz",
        "é",
        "0x",
        "ffff",
        "61 *",
    ];
    let mut r = Rng(0x5C3A_A210);
    for _ in 0..ROUNDS {
        let text: String = (0..r.below(24))
            .map(|_| PIECES[r.below(PIECES.len())])
            .collect();
        if let Ok(sc) = scenario::parse(&text) {
            // What is read is written back as it reads again.
            let again = scenario::parse(&scenario::to_text(&sc))
                .unwrap_or_else(|e| panic!("{text:?} written back doesn't read: {e}"));
            assert_eq!(again.commands.len(), sc.commands.len(), "{text:?}");
            let _ = scenario::check(&sc);
        }
        let pattern: String = (0..r.below(6))
            .map(|_| PIECES[r.below(PIECES.len())])
            .collect();
        let answer = r.bytes(&[]);
        let _ = scenario::compare(&pattern, &answer);
        let _ = scenario::check_expected(&pattern);
        let _ = scenario::parse_hex(&pattern);
    }
}

#[test]
fn phone_link_lines_read_without_panicking_and_write_back_as_they_read() {
    use crate::reader::phone::codec::{self, Lines, Next};
    const SAMPLES: &[&str] = &[
        r#"{"type":"pair","versions":[2],"app":"0.1.0","device":"Pixel 6","token":"F0 41 50 44 55 01 A1 23 45 67 89 F0 41 50 44 55"}"#,
        r#"{"type":"hello","versions":[2,3],"app":"0.1.0","device":"Pixel \ud83d\udcf1","max_command":261,"extended":false}"#,
        r#"{"type":"card","state":"in","card":1041,"cause":"arrived","tech":"A","uid":"08 A1 23 45","atr":"3B 84 80 01 41 50 44 55 05","historical":"41 50 44 55","atqa":"04 00","sak":"20","max_command":65279,"extended":true}"#,
        r#"{"type":"card","state":"in","card":1042,"cause":"arrived","tech":"F","uid":"F0 41 A1 23 45 67 89 AB","pmm":"A1 23 45 67 89 AB CD EF","system_code":"A1 23","atr":"3B 8F 80 01 80 4F 0C A0 00 00 03 06 11 00 3B 00 00 00 00 42","max_command":285,"extended":true,"max_frame":255}"#,
        r#"{"type":"card","state":"in","card":1043,"cause":"arrived","tech":"B","uid":"A1 23 45 67","application_data":"A1 23 45 67","protocol_info":"00 81 71","atr":"3B 8F 80 01 80 4F 0C A0 00 00 03 06 07 00 00 00 00 00 00 6F","max_command":283,"extended":true,"max_frame":253,"storage_classes":["mifare_ultralight"]}"#,
        r#"{"type":"response","id":1,"outcome":"ok","answer":"6F 08 84 06 F0 41 50 44 55 01 90 00","us":18042}"#,
        r#"{"type":"reader","state":"ready","later":{"a":[1,2,{"b":null}]}}"#,
        r#"{"type":"bye","reason":"silent"}"#,
        r#"{"type":"command","id":1,"card":1041,"apdu":"00 A4 04 00 06 F0 41 50 44 55 01 00","timeout":5000,"show":{"name":"SELECT","reads":true,"from":"person","approved":false,"exchange":1}}"#,
        r#"{"type":"hello","version":2,"app":"1.5.0","pc":"DESKTOP-1","port":7816,"addresses":["192.168.1.20","10.0.0.5"]}"#,
        r#"{"type":"error","code":"version","text":"no version in common","versions":[2]}"#,
        r#"{"type":"meaning","id":1,"text":"Success"}"#,
        r#"{"type":"reset","id":2,"card":1041}"#,
    ];
    const PIECES: &[&str] = &[
        "{",
        "}",
        "[",
        "]",
        "\"",
        ":",
        ",",
        "\\",
        "\\u",
        "D83D",
        "\\uDCF1",
        "\\uD800",
        "00",
        "A4",
        " ",
        "\t",
        "0",
        "1",
        "-",
        ".",
        "e",
        "9007199254740992",
        "true",
        "null",
        "\"type\"",
        "\"card\"",
        "\"state\"",
        "\"in\"",
        "\"out\"",
        "\"tech\"",
        "\"F\"",
        "\"uid\"",
        "\"90 00\"",
        "é",
        "\u{1F4F1}",
        "\r",
        "\n",
        "\u{FEFF}",
        "[[[[[[[[[[[[[[[[[",
    ];
    let mut r = Rng(0x7816_1EAF);
    for _ in 0..ROUNDS {
        // A sample with pieces put in, taken out or changed; now and then, bytes at random.
        let mut line = SAMPLES[r.below(SAMPLES.len())].as_bytes().to_vec();
        for _ in 0..r.below(4) {
            let at = r.below(line.len() + 1);
            match r.below(3) {
                0 => {
                    let piece = PIECES[r.below(PIECES.len())];
                    line.splice(at..at, piece.bytes());
                }
                1 => {
                    let end = (at + r.below(8)).min(line.len());
                    line.drain(at..end);
                }
                _ if at < line.len() => line[at] = r.next() as u8,
                _ => {}
            }
        }
        if r.below(8) == 0 {
            line = r.bytes(&[]);
        }
        let shown = || String::from_utf8_lossy(&line).into_owned();
        // What reads is written back as it reads again.
        if let Ok(m) = codec::decode_phone(&line) {
            let again = m.encode();
            let back = codec::decode_phone(&again[..again.len() - 1]);
            assert_eq!(back.as_ref(), Ok(&m), "{}", shown());
        }
        if let Ok(m) = codec::decode_pc(&line) {
            let again = m.encode();
            let back = codec::decode_pc(&again[..again.len() - 1]);
            assert_eq!(back.as_ref(), Ok(&m), "{}", shown());
        }
        // The same bytes as a connection's: lines between its line feeds.
        let mut lines = Lines::default();
        let mut from = &line[..];
        while let Next::Line(l) = lines.read(&mut from).expect("a slice reads") {
            assert!(!l.contains(&b'\n'), "{}", shown());
        }
    }
}
