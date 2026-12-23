// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The data objects of `FF C2`, the command that PC/SC part 3's supplemental document for
//! contactless ICCs adds (MANAGE SESSION, TRANSPARENT EXCHANGE and SWITCH PROTOCOL, by P2), and
//! those of its answer: BER-TLV, each object named as the supplement uses it, said in
//! ApduStudio's words. An object it doesn't name is shown as it is, and so are the objects of
//! INCREMENT / DECREMENT VALUE (P2 `03`, part 3's amendment 1). What a frame holds is its card
//! family's: a library's decoder may name it.

use super::*;
use crate::tlv::{self, TopObject};

/// The objects of `data`, those of `FF C2` with this P2, or of its answer (`answer`), each in
/// the bytes it was read from; None when the data don't wholly read as BER-TLV.
pub(super) fn objects(data: &[u8], p2: u8, answer: bool) -> Option<Vec<Field>> {
    let objs = tlv::top_level(data)?;
    Some(objs.iter().map(|o| object(o, p2, answer)).collect())
}

fn object(o: &TopObject<'_>, p2: u8, answer: bool) -> Field {
    let v = o.value;
    let span = at(o.first, o.header + v.len());
    let named: Option<(&str, String)> = match (answer, p2, o.tag) {
        (true, _, 0xC0) => return generic_status(o),
        (true, _, 0x80) => Some(("Version", version(v))),
        (true, _, 0x92) => Some((
            "Reception bit framing",
            format!(
                "{}: how many bits of the answer's last byte count, as the supplement codes it",
                shown(v)
            ),
        )),
        (true, _, 0x96) => Some((
            "Response status",
            format!(
                "{}: what the reader found in the card's answer (a CRC, parity or framing error, \
                 a collision), bit by bit as the supplement codes it",
                shown(v)
            ),
        )),
        (true, _, 0x97) => Some((
            "Card's answer",
            format!("{}, as the card sent it", count_bytes(v.len())),
        )),
        (false, 0x00..=0x02, 0x5F46) => Some(("Timer", timer(v))),
        (false, 0x00, 0x80) => Some((
            "Version",
            "Asks for the reader's version of the supplement".into(),
        )),
        (false, 0x00, 0x81) => Some((
            "Start transparent session",
            "The reader stops its own polling and presence checks until the session ends".into(),
        )),
        (false, 0x00, 0x82) => Some((
            "End transparent session",
            "The reader takes back its own polling and presence checks".into(),
        )),
        (false, 0x00, 0x83) => Some(("Turn off the field", "The reader's RF field off".into())),
        (false, 0x00, 0x84) => Some(("Turn on the field", "The reader's RF field on".into())),
        (false, 0x00, 0xFF6D) => Some((
            "Get parameter",
            format!("{}: reads a parameter of the reader", shown(v)),
        )),
        (false, 0x00, 0xFF6E) => Some((
            "Set parameter",
            format!("{}: sets a parameter of the reader", shown(v)),
        )),
        (false, 0x01, 0x90) => Some((
            "Transmission and reception flags",
            match v {
                [0x00, 0x00] => {
                    "00 00: the reader adds and checks the CRC and the parity, as the card's \
                     protocol has them"
                        .into()
                }
                _ => format!(
                    "{}: whether the reader adds and checks the CRC, the parity and the \
                     protocol's header, bit by bit as the supplement codes it",
                    shown(v)
                ),
            },
        )),
        (false, 0x01, 0x91) => Some(("Transmission bit framing", framing(v, "frame's"))),
        (false, 0x01, 0x92) => Some(("Reception bit framing", framing(v, "answer's"))),
        (false, 0x01, 0x93) => Some((
            "Transmit",
            format!(
                "{}: a frame sent to the card as it is, no answer awaited",
                count_bytes(v.len())
            ),
        )),
        (false, 0x01, 0x94) => Some(("Receive", "An answer awaited, no frame sent".into())),
        (false, 0x01, 0x95) => Some((
            "Transceive",
            format!(
                "{}: the frame sent to the card as it is, its answer awaited",
                count_bytes(v.len())
            ),
        )),
        (false, 0x02, 0x8F) => Some((
            "Switch protocol",
            format!(
                "{}: the standard and the layer to activate the card in, as the supplement codes \
                 them",
                shown(v)
            ),
        )),
        _ => None,
    };
    match named {
        Some((name, meaning)) => field(span, name, meaning, PCSC3_SUP2),
        None => field(
            span,
            format!("Tag {:X}", o.tag),
            format!("{}, shown as it is", count_bytes(v.len())),
            if p2 == 0x03 { PCSC3_AMD1 } else { PCSC3_SUP2 },
        ),
    }
}

/// The value's bytes, or "Empty".
fn shown(v: &[u8]) -> String {
    if v.is_empty() {
        "Empty".into()
    } else {
        hex(v)
    }
}

/// A time allowed for the answer: 4 bytes, in microseconds, the least significant first.
fn timer(v: &[u8]) -> String {
    let Ok(b) = <[u8; 4]>::try_from(v) else {
        return format!("{}: not the 4 bytes of a time", count_bytes(v.len()));
    };
    let us = u32::from_le_bytes(b);
    let ms = if us % 1000 == 0 {
        format!("{} ms", us / 1000)
    } else {
        format!("{:.3} ms", f64::from(us) / 1000.0)
    };
    format!(
        "{ms} allowed for the answer ({} µs, the least significant byte first)",
        thousands(us)
    )
}

/// "20,000".
fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// How many bits of the last byte count, for a frame or an answer.
fn framing(v: &[u8], whose: &str) -> String {
    match v {
        [0x00] => format!("00: the {whose} last byte whole"),
        _ => format!(
            "{}: how many bits of the {whose} last byte count, as the supplement codes it",
            shown(v)
        ),
    }
}

/// The reader's version of the supplement, in an answer.
fn version(v: &[u8]) -> String {
    match v {
        [0x01, 0x00, 0x00] => "The reader's version of the supplement: 1.0".into(),
        _ => format!("{}: the reader's version of the supplement", shown(v)),
    }
}

/// The generic error status that begins every answer: the number of the data object that
/// failed, 00 for the command as a whole, then a status word.
fn generic_status(o: &TopObject<'_>) -> Field {
    let v = o.value;
    let start = o.first + o.header;
    let mut f = field(
        at(o.first, o.header + v.len()),
        "Generic error status",
        "",
        PCSC3_SUP2,
    );
    let &[n, sw1, sw2] = v else {
        f.meaning = format!(
            "{}: not the 3 bytes the supplement gives it",
            count_bytes(v.len())
        );
        f.problem = Some(f.meaning.clone());
        return f;
    };
    let status = match (sw1, sw2) {
        (0x90, 0x00) => "No error".to_string(),
        (0x64, 0x01) => "No answer from the card".into(),
        (0x6A, 0x81) => "Not supported".into(),
        (0x6A, 0x80) => "The data are wrong".into(),
        (0x67, 0x00) => "Wrong length".into(),
        (0x6F, 0x00) => "No precise diagnosis".into(),
        _ => crate::iso::sw_meaning(sw1, sw2).unwrap_or_else(|| "Shown as it is".into()),
    };
    let which = match n {
        0x00 => "the command as a whole".to_string(),
        _ => format!("its data object number {n}"),
    };
    f.meaning = match (sw1, sw2) {
        (0x90, 0x00) => "No error".into(),
        _ => format!("{status}: {which}"),
    };
    f.children = vec![
        field(
            at(start, 1),
            "Object",
            match n {
                0x00 => "00: the command as a whole".to_string(),
                _ => format!("The command's data object number {n}, counted from 1"),
            },
            PCSC3_SUP2,
        ),
        field(at(start + 1, 2), "Status", status, PCSC3_SUP2),
    ];
    f
}
