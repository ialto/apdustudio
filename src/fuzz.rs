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
        &[0x3B, 0x65, 0x00, 0x00, 0x20, 0x63, 0xCB, 0xBC, 0x80],
        &[
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x6A,
        ],
        &[
            0x3B, 0xFF, 0x18, 0x00, 0xFF, 0x81, 0x31, 0xFE, 0x45, 0x65, 0x63, 0x11, 0x05, 0x40,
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
            0x00, 0xA4, 0x04, 0x00, 0x07, 0xA0, 0x00, 0x00, 0x00, 0x04, 0x10, 0x10, 0x00,
        ],
        &[0x00, 0xB2, 0x01, 0x0C, 0x00],
        &[0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34],
        &[0x80, 0xCA, 0x9F, 0x36, 0x00],
        &[0x00, 0xB0, 0x00, 0x00, 0x00, 0x01, 0x00],
        &[0xFF, 0xCA, 0x00, 0x00, 0x00],
        &[
            0x6F, 0x0F, 0x84, 0x07, 0xA0, 0x00, 0x00, 0x00, 0x04, 0x10, 0x10, 0xA5, 0x04, 0x50,
            0x02, 0x44, 0x4D, 0x90, 0x00,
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
            0x6F, 0x0F, 0x84, 0x07, 0xA0, 0x00, 0x00, 0x00, 0x04, 0x10, 0x10, 0xA5, 0x04, 0x50,
            0x02, 0x44, 0x4D,
        ],
        &[
            0x70, 0x0A, 0x50, 0x08, b'R', b'e', b'c', b'o', b'r', b'd', b' ', b'1',
        ],
        &[0x9F, 0x36, 0x02, 0x00, 0x2A],
        &[0xBF, 0x0C, 0x81, 0x03, 0x5F, 0x2D, 0x00],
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
