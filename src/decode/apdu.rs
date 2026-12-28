// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The command APDU (ISO/IEC 7816-4 §5) and the answer's status word (§5.6).

use super::*;

fn class(cla: u8) -> Field {
    let meaning = match cla {
        0xFF => {
            "Invalid in ISO/IEC 7816-4; used by PC/SC part 3 for commands to the reader".to_string()
        }
        0x00..=0x1F => {
            let sm = match (cla >> 2) & 0x03 {
                0 => "no secure messaging",
                1 => "proprietary secure messaging",
                2 => "secure messaging, header not processed",
                _ => "secure messaging, header authenticated",
            };
            format!(
                "Inter-industry; {}; {}; logical channel {}",
                if cla & 0x10 != 0 {
                    "chained: more commands follow"
                } else {
                    "last or only command of a chain"
                },
                sm,
                cla & 0x03
            )
        }
        0x40..=0x7F => format!(
            "Inter-industry (further); {}; {}; logical channel {}",
            if cla & 0x20 != 0 {
                "secure messaging, header not processed"
            } else {
                "no secure messaging"
            },
            if cla & 0x10 != 0 {
                "chained: more commands follow"
            } else {
                "last or only command of a chain"
            },
            (cla & 0x0F) + 4
        ),
        0x20..=0x3F => "Reserved for future use".to_string(),
        _ => "Proprietary class: its commands are the card issuer's".to_string(),
    };
    field(at(0, 1), "CLA", meaning, ISO4_CLA)
}

fn pcsc_pseudo(ins: u8, p1: u8, p2: u8) -> Option<(String, &'static str)> {
    Some(match ins {
        0xCA => match p1 {
            0x00 => ("GET DATA: the card's UID".into(), PCSC3_CMD),
            0x01 => (
                "GET DATA: the historical bytes of the ATS (type A)".into(),
                PCSC3_CMD,
            ),
            // What a phone tells of the card it activated: ApduStudio's own values, which
            // another reader may give a meaning of its own.
            0xF0..=0xF8 => {
                let what = match p1 {
                    0xF0 => "the ATQA (type A)",
                    0xF1 => "the SAK (type A)",
                    0xF2 => "the application data (type B)",
                    0xF3 => "the protocol information (type B)",
                    0xF4 => "the PMm (NFC-F)",
                    0xF5 => "the system code (NFC-F)",
                    0xF6 => "the DSFID (NFC-V)",
                    0xF7 => "the response flags (NFC-V)",
                    _ => "the higher-layer response (type B)",
                };
                (
                    format!(
                        "GET DATA: {what}, through a phone (P1 {p1:02X}: ApduStudio's own, not \
                         part 3's)"
                    ),
                    PHONE_GET_DATA,
                )
            }
            _ => (format!("GET DATA, P1 0x{p1:02X}"), PCSC3_CMD),
        },
        0x82 => ("LOAD KEYS: a key into the reader".into(), PCSC3_CMD),
        0x88 => (
            "AUTHENTICATE (obsolete: part 3 says to use GENERAL AUTHENTICATE)".into(),
            PCSC3_CMD,
        ),
        0x86 => ("GENERAL AUTHENTICATE".into(), PCSC3_CMD),
        0x20 => ("VERIFY (storage card): a PIN or password".into(), PCSC3_CMD),
        0xB0 => ("READ BINARY (storage card)".into(), PCSC3_CMD),
        0xD6 => ("UPDATE BINARY (storage card)".into(), PCSC3_CMD),
        0xC2 => match p2 {
            0x00 => ("MANAGE SESSION".into(), PCSC3_SUP2),
            0x01 => (
                "TRANSPARENT EXCHANGE: a frame to the card as it is".into(),
                PCSC3_SUP2,
            ),
            0x02 => ("SWITCH PROTOCOL".into(), PCSC3_SUP2),
            0x03 => ("INCREMENT / DECREMENT VALUE".into(), PCSC3_AMD1),
            _ => return None,
        },
        0x70 => (
            format!("A reader maker's own command, USB vendor ID 0x{p1:02X}{p2:02X}"),
            PCSC3_AMD1,
        ),
        _ => return None,
    })
}

fn p1p2(cla: u8, ins: u8, p1: u8, p2: u8) -> Vec<Field> {
    if cla == 0xFF || cla & 0x80 != 0 {
        return vec![
            field(at(2, 1), "P1", "Defined by the command", ISO4_CMD),
            field(at(3, 1), "P2", "Defined by the command", ISO4_CMD),
        ];
    }
    let (m1, m2) = match ins {
        0xA4 => (
            match p1 {
                0x00 => "Select by file identifier (MF, DF or EF)",
                0x01 => "Select a child DF",
                0x02 => "Select an EF under the current DF",
                0x03 => "Select the parent DF",
                0x04 => "Select by DF name",
                0x08 => "Select by path from the MF",
                0x09 => "Select by path from the current DF",
                _ => "Reserved selection",
            }
            .to_string(),
            format!(
                "{}; {}",
                match p2 & 0x03 {
                    0 => "first or only occurrence",
                    1 => "last occurrence",
                    2 => "next occurrence",
                    _ => "previous occurrence",
                },
                match (p2 >> 2) & 0x03 {
                    0 => "return the FCI",
                    1 => "return the FCP",
                    2 => "return the FMD",
                    _ => "no response data, or proprietary",
                }
            ),
        ),
        // Odd INS of the data unit and data object commands: P1-P2 name the file, and the
        // offset or tags are in the data field.
        0xB1 | 0xD7 | 0xD1 | 0x0F | 0xA1 | 0xCB | 0xDB | 0xCD | 0xD9 => {
            let fid = u16::from_be_bytes([p1, p2]);
            let what = match fid {
                0x0000 => "the current EF".to_string(),
                0x3FFF => "the current DF".to_string(),
                _ if p1 == 0 && p2 >> 5 == 0 && p2 != 0 => {
                    format!("short EF identifier {}", p2 & 0x1F)
                }
                _ => format!("file identifier {fid:04X}"),
            };
            (
                format!("With P2: {what}"),
                "With P1 (the file); the offset or tags are in the data field".to_string(),
            )
        }
        0xB0 | 0xD6 | 0xD0 | 0x0E | 0xA0 => {
            if p1 & 0x80 != 0 {
                (
                    format!("Short EF identifier {}", p1 & 0x1F),
                    format!("Offset {p2}"),
                )
            } else {
                let off = u16::from_be_bytes([p1 & 0x7F, p2]);
                (
                    format!("Offset {off} (high byte)"),
                    format!("Offset {off} (low byte)"),
                )
            }
        }
        0xB2 | 0xB3 | 0xDC | 0xDD | 0xD2 | 0xE2 | 0xA2 | 0x0C | 0x06 | 0x08 => {
            let sfi = p2 >> 3;
            let ef = if sfi == 0 {
                "current EF".to_string()
            } else {
                format!("short EF identifier {sfi}")
            };
            let mode = match p2 & 0x07 {
                4 => "record number P1",
                5 => "records from P1 to the last",
                6 => "records from the last to P1",
                0 => "first occurrence of record identifier P1",
                1 => "last occurrence of record identifier P1",
                2 => "next occurrence of record identifier P1",
                3 => "previous occurrence of record identifier P1",
                _ => "reserved",
            };
            (
                if p1 == 0 {
                    "Current record".to_string()
                } else {
                    format!("Record {p1}")
                },
                format!("{ef}; {mode}"),
            )
        }
        0x20 | 0x21 | 0x24 | 0x26 | 0x28 | 0x2C | 0x82 | 0x88 => (
            if p1 == 0 {
                "No information given".to_string()
            } else {
                format!("Algorithm or qualifier 0x{p1:02X}")
            },
            if p2 == 0 {
                "No information given".to_string()
            } else {
                format!(
                    "{} reference {}",
                    if p2 & 0x80 != 0 { "Specific" } else { "Global" },
                    p2 & 0x1F
                )
            },
        ),
        0xCA | 0xDA | 0xCC | 0xD8 => (
            format!("Tag {:04X} (high byte)", u16::from_be_bytes([p1, p2])),
            format!("Tag {:04X} (low byte)", u16::from_be_bytes([p1, p2])),
        ),
        0x70 => (
            match p1 {
                0x00 => "Open a logical channel",
                0x80 => "Close a logical channel",
                _ => "Reserved",
            }
            .to_string(),
            if p2 == 0 {
                "Channel chosen by the card".to_string()
            } else {
                format!("Channel {p2}")
            },
        ),
        _ => (
            "Defined by the command".to_string(),
            "Defined by the command".to_string(),
        ),
    };
    vec![
        field(at(2, 1), "P1", m1, ISO4_CMD),
        field(at(3, 1), "P2", m2, ISO4_CMD),
    ]
}

/// Decodes a command APDU.
pub fn command(apdu: &[u8]) -> Vec<Field> {
    let Some(c) = iso::parse_command(apdu) else {
        return vec![field(
            at(0, apdu.len()),
            "Command",
            format!(
                "{} bytes: no ISO/IEC 7816-4 case matches this length",
                apdu.len()
            ),
            ISO4_CMD,
        )];
    };
    let mut out = vec![class(c.cla)];
    let mut ins_reference = ISO4_CMD;
    let ins_meaning = if c.cla == 0xFF {
        match pcsc_pseudo(c.ins, c.p1, c.p2) {
            Some((name, reference)) => {
                ins_reference = reference;
                name
            }
            None => {
                ins_reference = PCSC3_CMD;
                "Not a PC/SC part 3 command".into()
            }
        }
    } else if c.ins >> 4 == 6 || c.ins >> 4 == 9 {
        "Invalid instruction (6X and 9X are T=0 procedure bytes)".into()
    } else {
        let name = iso::instruction_name(c.cla, c.ins).unwrap_or(if c.cla & 0x80 != 0 {
            "Proprietary instruction"
        } else {
            "Instruction not in this list"
        });
        if c.ins & 1 == 1 && c.cla & 0x80 == 0 {
            format!("{name} (odd INS: data in BER-TLV)")
        } else {
            name.to_string()
        }
    };
    out.push(field(at(1, 1), "INS", ins_meaning, ins_reference));
    out.extend(p1p2(c.cla, c.ins, c.p1, c.p2));
    let case = match (c.lc.is_some(), c.le.is_some()) {
        (false, false) => 1,
        (false, true) => 2,
        (true, false) => 3,
        (true, true) => 4,
    };
    let length = if c.extended { "extended" } else { "short" };
    // Each part shows its own bytes: Lc (1 byte, or 00 and 2 bytes when extended), the data,
    // then Le (what is left).
    let mut b = field(
        Span::None,
        "Body",
        format!("Case {case}, {length} lengths"),
        ISO4_CMD,
    );
    let mut le_at = 4usize;
    if let Some(lc) = c.lc {
        let lc_len = if c.extended { 3 } else { 1 };
        b.children.push(field(
            at(4, lc_len),
            "Lc",
            format!("{} of data", count_bytes(lc)),
            ISO4_CMD,
        ));
        let mut data = field(
            at(4 + lc_len, c.data.len()),
            "Data",
            count_bytes(lc),
            ISO4_CMD,
        );
        // FF C2's data are the supplement's BER-TLV data objects.
        if (c.cla, c.ins) == (0xFF, 0xC2) {
            if let Some(objects) = supplement::objects(c.data, c.p2, false) {
                data.meaning = format!("{}, read as BER-TLV", count_bytes(lc));
                data.at = Span::None;
                data.children = objects.into_iter().map(|f| f.shifted(4 + lc_len)).collect();
            }
        }
        b.children.push(data);
        le_at = 4 + lc_len + c.data.len();
    }
    if let Some(le) = c.le {
        b.children.push(field(
            at(le_at, apdu.len().saturating_sub(le_at)),
            "Le",
            format!("Up to {} expected back", count_bytes(le)),
            ISO4_CMD,
        ));
    }
    if case > 1 {
        out.push(b);
    } else {
        out.push(field(
            Span::None,
            "Body",
            "Case 1: no data, no answer data expected",
            ISO4_CMD,
        ));
    }
    out
}

/// Decodes a response: its data and its status word.
pub fn response(resp: &[u8]) -> Vec<Field> {
    response_to(None, resp)
}

/// Whether `data`, the answer to `command`, is the data object GET DATA asked for (INS `CA`,
/// P1-P2 its tag, ISO/IEC 7816-4): then it is BER-TLV, though its tag has no
/// interindustry name.
fn asked_object(command: Option<&[u8]>, data: &[u8]) -> bool {
    let Some(&[cla, 0xCA, p1, p2]) = command.and_then(|c| c.first_chunk::<4>()) else {
        return false;
    };
    let tag = if p1 == 0 {
        u32::from(p2)
    } else {
        u32::from(u16::from_be_bytes([p1, p2]))
    };
    cla != 0xFF && crate::tlv::first_tag(data) == Some(tag)
}

/// An answer, status word included, decoded; `command`, the command it answers, tells what its
/// data is when the data alone doesn't.
pub fn response_to(command: Option<&[u8]>, resp: &[u8]) -> Vec<Field> {
    let Some((data, sw)) = resp.split_last_chunk::<2>() else {
        return vec![field(
            at(0, resp.len()),
            "Answer",
            "Shorter than a status word",
            ISO4_SW,
        )];
    };
    let mut out = Vec::new();
    if !data.is_empty() {
        let mut d = field(Span::None, DATA, count_bytes(data.len()), ISO4_SW);
        let objects = match command {
            // FF C2's answer: the supplement's data objects.
            Some(&[0xFF, 0xC2, _, p2, ..]) => supplement::objects(data, p2, true),
            _ if asked_object(command, data) => crate::tlv::decode_any(data),
            _ => crate::tlv::decode(data),
        };
        if let Some(objects) = objects {
            d.meaning = format!("{}, read as BER-TLV", count_bytes(data.len()));
            d.children = objects;
        }
        out.push(d);
    }
    let [a, b] = *sw;
    let category = match a {
        0x90 if b == 0 => "Normal processing",
        0x61 => "Normal processing: more data available",
        0x62 => "Warning: the card's state is unchanged",
        0x63 => "Warning: the card's state has changed",
        0x64 => "Execution error: the card's state is unchanged",
        0x65 => "Execution error: the card's state has changed",
        0x66 => "Execution error: security related",
        0x67..=0x6F => "Checking error",
        _ => "Not an ISO/IEC 7816-4 status word: proprietary",
    };
    let mut meaning = category.to_string();
    if let Some(m) = iso::sw_meaning(a, b) {
        meaning = format!("{category}. {m}");
    }
    match a {
        0x61 => meaning.push_str(&format!(
            ". Send GET RESPONSE with Le = {:02X} to read them",
            b
        )),
        0x6C => meaning.push_str(&format!(". Send the command again with Le = {b:02X}")),
        _ => {}
    }
    // A class FF command is the reader's to carry out (PC/SC part 3): the status word is the
    // reader's, not the card's, whatever data the card gave it.
    if let Some(&[0xFF, ..]) = command {
        let m = iso::sw_meaning(a, b).unwrap_or_else(|| "Not an ISO/IEC 7816-4 meaning".into());
        let mut said = format!(
            "The reader's, not the card's: the reader carries out a class FF command itself. {m}"
        );
        if a == 0x6C {
            said.push_str(&format!(". Send the command again with Le = {b:02X}"));
        }
        out.push(field(at(data.len(), 2), SW, said, PCSC3_CMD));
        return out;
    }
    out.push(field(at(data.len(), 2), SW, meaning, ISO4_SW));
    out
}
