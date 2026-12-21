// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What a contactless card tells of itself as it is activated, by ISO/IEC 14443-3: a type A
//! card's answer to request (ATQA), its select acknowledge (SAK) and its UID; a type B card's
//! PUPI, application data and protocol information, from its answer to request (ATQB). A PC/SC
//! reader keeps them to itself; a phone passes them on (phone link §6.1, `card`).
//!
//! Each byte is decoded on its own, as the ATR's are. What ISO/IEC 14443-3 doesn't define is
//! said to be so, and shown as it is.

use super::{field, Field, Span};

const A: &str = "ISO/IEC 14443-3, type A";
const B: &str = "ISO/IEC 14443-3, type B";

/// The carrier frequency, in Hz: the frame waiting times count its periods.
const FC: f64 = 13_560_000.0;

/// The largest frame a card takes, in bytes, by the code its ATQB gives; past the end: not
/// defined.
const FRAME_SIZES: [u16; 13] = [16, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024, 2048, 4096];

/// A field whose bytes break ISO/IEC 14443-3: `problem` says how, after its meaning.
fn breaking(mut f: Field, problem: Option<String>) -> Field {
    f.problem = problem;
    f
}

/// The bits of `b` named by their numbers, b8 the most significant: "b7, b4".
fn set_bits(b: u8, of: &[u8]) -> Vec<String> {
    of.iter()
        .filter(|n| b & (1 << (*n - 1)) != 0)
        .map(|n| format!("b{n}"))
        .collect()
}

/// "and" between the last two: "a", "a and b", "a, b and c".
fn and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The UID's size, by the ATQA's b8 and b7: its bytes and its name.
fn uid_size(atqa: [u8; 2]) -> Option<(usize, &'static str)> {
    match atqa[0] >> 6 {
        0 => Some((4, "single")),
        1 => Some((7, "double")),
        2 => Some((10, "triple")),
        _ => None,
    }
}

/// A type A card's ATQA, its two bytes in the order the card sends them: the least significant
/// first, b8 to b1, then b16 to b9.
pub fn atqa(atqa: [u8; 2]) -> Field {
    let (low, high) = (atqa[0], atqa[1]);
    let mut first = Vec::new();
    let mut broken = Vec::new();
    match uid_size(atqa) {
        Some((n, name)) => first.push(format!("a UID of {n} bytes ({name} size)")),
        None => {
            first.push("UID size 11".into());
            broken.push("b8 b7 11: a UID size ISO/IEC 14443-3 doesn't define".to_string());
        }
    }
    let frame = set_bits(low, &[5, 4, 3, 2, 1]);
    match frame.as_slice() {
        [one] => first.push(format!("bit frame anticollision: {one} set")),
        [] => {
            first.push("bit frame anticollision: none of b5 to b1 set".into());
            broken.push("ISO/IEC 14443-3 asks for one of b5 to b1 set".into());
        }
        many => {
            first.push(format!("bit frame anticollision: {} set", and(many)));
            broken.push("ISO/IEC 14443-3 asks for one only of b5 to b1 set".into());
        }
    }
    if low & 0x20 != 0 {
        broken.push("b6 set, which ISO/IEC 14443-3 keeps at 0 (RFU)".into());
    }
    let first = breaking(
        field(
            Span::bytes(0, 1),
            "b8 to b1",
            {
                let mut s = first.join("; ");
                s[..1].make_ascii_uppercase();
                s
            },
            A,
        ),
        (!broken.is_empty()).then(|| broken.join("; ")),
    );
    let second = breaking(
        field(
            Span::bytes(1, 1),
            "b16 to b9",
            format!(
                "b12 to b9 {:04b}: the card's own coding (proprietary); b16 to b13 {:04b} (RFU)",
                high & 0x0F,
                high >> 4
            ),
            A,
        ),
        (high >> 4 != 0).then(|| "ISO/IEC 14443-3 keeps b16 to b13 at 0".to_string()),
    );
    let mut f = field(
        Span::bytes(0, 2),
        "ATQA",
        "Answer to request, as the card sends it: the least significant byte first",
        A,
    );
    f.children = vec![first, second];
    f
}

/// A type A card's SAK: whether its UID is complete, and whether it follows ISO/IEC 14443-4.
pub fn sak(sak: u8) -> Field {
    let complete = sak & 0x04 == 0;
    let mut meaning = if !complete {
        "Select acknowledge: the UID isn't complete (b3 set): another cascade level follows"
            .to_string()
    } else if sak & 0x20 != 0 {
        "Select acknowledge: the UID is complete (b3 clear); the card follows ISO/IEC 14443-4 \
         (b6 set)"
            .to_string()
    } else {
        "Select acknowledge: the UID is complete (b3 clear); the card doesn't follow ISO/IEC \
         14443-4 (b6 clear)"
            .to_string()
    };
    let others = set_bits(sak, &[8, 7, 5, 4, 2, 1]);
    if !others.is_empty() {
        let verb = if others.len() == 1 { "is" } else { "are" };
        meaning.push_str(&format!(
            "; {} {verb} set, which ISO/IEC 14443-3 doesn't define",
            and(&others)
        ));
    }
    field(Span::bytes(0, 1), "SAK", meaning, A)
}

/// A type A card's UID, as complete as the card gave it over its cascade levels; `atqa`, when
/// known, gives the size it should have.
pub fn uid(uid: &[u8], atqa: Option<[u8; 2]>) -> Field {
    let n = uid.len();
    let mut meaning = match n {
        4 => "4 bytes (single size)".to_string(),
        7 => "7 bytes (double size)".to_string(),
        10 => "10 bytes (triple size)".to_string(),
        n => format!("{n} bytes"),
    };
    match (n, uid.first()) {
        (4, Some(0x08)) => meaning.push_str(": UID0 08, the rest drawn at random by the card"),
        (7 | 10, Some(_)) => meaning.push_str(": UID0 is the maker's code, by ISO/IEC 7816-6"),
        _ => {}
    }
    let problem = match (n, atqa.and_then(uid_size)) {
        (4 | 7 | 10, Some((said, _))) if said != n => Some(format!("the ATQA says {said} bytes")),
        (4 | 7 | 10, _) => None,
        _ => Some("ISO/IEC 14443-3 has UIDs of 4, 7 or 10 bytes".into()),
    };
    breaking(field(Span::bytes(0, n), "UID", meaning, A), problem)
}

/// A type B card's PUPI, from its ATQB.
pub fn pupi(pupi: &[u8]) -> Field {
    let n = pupi.len();
    breaking(
        field(
            Span::bytes(0, n),
            "PUPI",
            "Pseudo-unique PICC identifier, which the card may draw at random",
            B,
        ),
        (n != 4).then(|| format!("{n} bytes, where the ATQB has 4")),
    )
}

/// A type B card's application data, from its ATQB, as the protocol information's ADC says it
/// is coded (`protocol_info`'s third byte).
pub fn application_data(data: [u8; 4], protocol_info: &[u8]) -> Field {
    let adc = protocol_info.get(2).map(|b| (b >> 2) & 0x03);
    let mut f = field(
        Span::bytes(0, 4),
        "Application data",
        match adc {
            Some(1) => "Coded as ISO/IEC 14443-3 says (ADC 01)",
            Some(0) => "The card's own coding (ADC 00, proprietary)",
            Some(_) => "Coded in a way ISO/IEC 14443-3 doesn't define (ADC 1x)",
            None => "Its coding unknown: no ADC",
        },
        B,
    );
    if adc == Some(1) {
        f.children = vec![
            field(Span::bytes(0, 1), "AFI", "Application family identifier", B),
            field(
                Span::bytes(1, 2),
                "CRC_B(AID)",
                "The CRC_B of an application's identifier",
                B,
            ),
            field(
                Span::bytes(3, 1),
                "Number of applications",
                format!("{:02X}, as the card codes it", data[3]),
                B,
            ),
        ];
    }
    f
}

/// A time of `periods` periods of the carrier, in words: "302 µs", "38.7 ms", "4.95 s".
fn time(periods: f64) -> String {
    let us = periods / FC * 1e6;
    if us < 1000.0 {
        format!("{us:.0} µs")
    } else if us < 1e6 {
        format!("{:.1} ms", us / 1000.0)
    } else {
        format!("{:.2} s", us / 1e6)
    }
}

/// The bit rates a type B card takes, beyond 106 kbit/s, by its ATQB's first byte of protocol
/// information.
fn bit_rates(b: u8) -> (String, Option<String>) {
    let rates = |bits: [u8; 3]| -> String {
        let mut r = vec!["106".to_string()];
        for (bit, rate) in bits.iter().zip(["212", "424", "847"]) {
            if b & bit != 0 {
                r.push(rate.into());
            }
        }
        format!("{} kbit/s", and(&r))
    };
    let mut s = if b == 0 {
        "106 kbit/s only, both ways".to_string()
    } else {
        format!(
            "Card to reader {}; reader to card {}; {}",
            rates([0x10, 0x20, 0x40]),
            rates([0x01, 0x02, 0x04]),
            if b & 0x80 != 0 {
                "the same both ways (b8 set)"
            } else {
                "each way its own (b8 clear)"
            }
        )
    };
    let problem = (b & 0x08 != 0).then(|| {
        s.push_str("; b4 set");
        "ISO/IEC 14443-3 keeps b4 at 0".to_string()
    });
    (s, problem)
}

/// A type B card's protocol information, from its ATQB: 3 bytes, a fourth in an extended ATQB.
pub fn protocol_info(info: &[u8]) -> Field {
    let mut children = Vec::new();
    if let Some(&b) = info.first() {
        let (meaning, problem) = bit_rates(b);
        children.push(breaking(
            field(Span::bytes(0, 1), "Bit rates", meaning, B),
            problem,
        ));
    }
    if let Some(&b) = info.get(1) {
        let size = FRAME_SIZES.get(usize::from(b >> 4));
        let mut meaning = match size {
            Some(n) => format!("The largest frame it takes: {n} bytes"),
            None => format!("Frame size code {:X}", b >> 4),
        };
        meaning.push_str(if b & 0x01 != 0 {
            "; it follows ISO/IEC 14443-4 (b1 set)"
        } else {
            "; it doesn't follow ISO/IEC 14443-4 (b1 clear)"
        });
        if b & 0x0E != 0 {
            meaning.push_str(&format!(
                "; protocol type b4 to b2 {:03b}, not decoded here",
                (b >> 1) & 0x07
            ));
        }
        children.push(breaking(
            field(Span::bytes(1, 1), "Frame size, protocol type", meaning, B),
            size.is_none()
                .then(|| "a frame size code ISO/IEC 14443-3 doesn't define".to_string()),
        ));
    }
    if let Some(&b) = info.get(2) {
        let fwi = b >> 4;
        let mut parts = vec![if fwi == 15 {
            "FWI 15".to_string()
        } else {
            format!(
                "Frame waiting time {} (FWI {fwi})",
                time(256.0 * 16.0 * f64::from(1u32 << fwi))
            )
        }];
        parts.push(
            match (b >> 2) & 0x03 {
                0 => "application data proprietary (ADC 00)",
                1 => "application data as ISO/IEC 14443-3 codes it (ADC 01)",
                _ => "application data coded in a way not defined (ADC 1x)",
            }
            .into(),
        );
        parts.push(
            match b & 0x03 {
                0 => "it takes neither NAD nor CID",
                1 => "it takes CID, not NAD",
                2 => "it takes NAD, not CID",
                _ => "it takes NAD and CID",
            }
            .into(),
        );
        children.push(breaking(
            field(Span::bytes(2, 1), "FWI, ADC, FO", parts.join("; "), B),
            (fwi == 15).then(|| "FWI 15 isn't defined (RFU)".to_string()),
        ));
    }
    if let Some(&b) = info.get(3) {
        let sfgi = b >> 4;
        let mut meaning = match sfgi {
            0 => "No start-up frame guard time (SFGI 0)".to_string(),
            15 => "SFGI 15".to_string(),
            n => format!(
                "Start-up frame guard time {} (SFGI {n})",
                time(256.0 * 16.0 * f64::from(1u32 << n))
            ),
        };
        if b & 0x0F != 0 {
            meaning.push_str(&format!("; b4 to b1 {:04b}, not decoded here", b & 0x0F));
        }
        children.push(breaking(
            field(Span::bytes(3, 1), "SFGI", meaning, B),
            (sfgi == 15).then(|| "SFGI 15 isn't defined (RFU)".to_string()),
        ));
    }
    if info.len() > 4 {
        children.push(field(
            Span::bytes(4, info.len() - 4),
            "More",
            "Not decoded here",
            B,
        ));
    }
    let mut f = breaking(
        field(
            Span::bytes(0, info.len()),
            "Protocol information",
            "From the card's answer to request (ATQB)",
            B,
        ),
        (info.len() < 3).then(|| format!("{} bytes, where the ATQB has 3 at least", info.len())),
    );
    f.children = children;
    f
}

#[cfg(test)]
mod tests {
    use super::super::to_text;
    use super::*;

    fn shown(f: &Field) -> Vec<String> {
        std::iter::once(f.shown())
            .chain(f.children.iter().map(Field::shown))
            .collect()
    }

    #[test]
    fn an_atqa_says_the_uid_s_size_and_the_bit_frame() {
        let f = atqa([0x04, 0x00]);
        assert_eq!(
            shown(&f),
            [
                "Answer to request, as the card sends it: the least significant byte first",
                "A UID of 4 bytes (single size); bit frame anticollision: b3 set",
                "b12 to b9 0000: the card's own coding (proprietary); b16 to b13 0000 (RFU)",
            ]
        );
        assert!(f.children.iter().all(|c| c.problem.is_none()));
        assert!(shown(&atqa([0x44, 0x00]))[1].starts_with("A UID of 7 bytes (double size)"));
        assert!(shown(&atqa([0x81, 0x0F]))[1].starts_with("A UID of 10 bytes (triple size)"));
        // What ISO/IEC 14443-3 doesn't allow is said.
        let odd = atqa([0xE0, 0x30]);
        assert_eq!(
            odd.children[0].problem.as_deref(),
            Some(
                "b8 b7 11: a UID size ISO/IEC 14443-3 doesn't define; ISO/IEC 14443-3 asks for \
                 one of b5 to b1 set; b6 set, which ISO/IEC 14443-3 keeps at 0 (RFU)"
            )
        );
        assert_eq!(
            odd.children[1].problem.as_deref(),
            Some("ISO/IEC 14443-3 keeps b16 to b13 at 0")
        );
        assert!(atqa([0x06, 0x00]).children[0]
            .shown()
            .contains("b3 and b2 set (ISO/IEC 14443-3 asks for one only"));
    }

    #[test]
    fn a_sak_says_whether_the_uid_is_complete_and_iso_14443_4() {
        assert!(sak(0x20)
            .meaning
            .ends_with("the card follows ISO/IEC 14443-4 (b6 set)"));
        assert!(sak(0x00)
            .meaning
            .ends_with("the card doesn't follow ISO/IEC 14443-4 (b6 clear)"));
        assert!(sak(0x04).meaning.contains("another cascade level follows"));
        assert!(sak(0x28)
            .meaning
            .ends_with("; b4 is set, which ISO/IEC 14443-3 doesn't define"));
        assert!(sak(0x63)
            .meaning
            .ends_with("; b7, b2 and b1 are set, which ISO/IEC 14443-3 doesn't define"));
    }

    #[test]
    fn a_uid_says_its_size_and_a_random_one() {
        assert_eq!(
            uid(&[0x08, 0xA1, 0x23, 0x45], Some([0x04, 0x00])).shown(),
            "4 bytes (single size): UID0 08, the rest drawn at random by the card"
        );
        assert_eq!(
            uid(
                &[0xA1, 0x23, 0x45, 0x67, 0x89, 0x01, 0x02],
                Some([0x04, 0x00])
            )
            .shown(),
            "7 bytes (double size): UID0 is the maker's code, by ISO/IEC 7816-6 (the ATQA \
             says 4 bytes)"
        );
        assert!(uid(&[1, 2, 3], None).problem.is_some());
    }

    /// The phone link's example (§8.3): protocol information 00 81 71.
    #[test]
    fn protocol_information_says_frames_times_rates_and_options() {
        let f = protocol_info(&[0x00, 0x81, 0x71]);
        assert_eq!(
            shown(&f),
            [
                "From the card's answer to request (ATQB)",
                "106 kbit/s only, both ways",
                "The largest frame it takes: 256 bytes; it follows ISO/IEC 14443-4 (b1 set)",
                "Frame waiting time 38.7 ms (FWI 7); application data proprietary (ADC 00); it \
                 takes CID, not NAD",
            ]
        );
        let f = protocol_info(&[0xB3, 0x50, 0xE6, 0x21]);
        assert_eq!(
            shown(&f)[1..],
            [
                "Card to reader 106, 212 and 424 kbit/s; reader to card 106, 212 and 424 \
                 kbit/s; the same both ways (b8 set)",
                "The largest frame it takes: 64 bytes; it doesn't follow ISO/IEC 14443-4 (b1 \
                 clear)",
                "Frame waiting time 4.95 s (FWI 14); application data as ISO/IEC 14443-3 codes \
                 it (ADC 01); it takes NAD, not CID",
                "Start-up frame guard time 1.2 ms (SFGI 2); b4 to b1 0001, not decoded here",
            ]
        );
        assert!(protocol_info(&[0x08, 0xD1, 0xF0]).children[0]
            .problem
            .is_some());
        assert!(protocol_info(&[0x00, 0xD1, 0xF0]).children[1]
            .problem
            .is_some());
        assert!(protocol_info(&[0x00, 0xD1, 0xF0]).children[2]
            .problem
            .is_some());
        assert!(protocol_info(&[0x00, 0x81]).problem.is_some());
    }

    #[test]
    fn application_data_is_named_when_iso_codes_it() {
        let data = [0xA1, 0x23, 0x45, 0x67];
        let coded = application_data(data, &[0x00, 0x81, 0x75]);
        let names: Vec<&str> = coded.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["AFI", "CRC_B(AID)", "Number of applications"]);
        assert!(application_data(data, &[0x00, 0x81, 0x71])
            .children
            .is_empty());
        let text = to_text(&[coded], &data);
        assert!(text.starts_with("A1 23 45 67  Application data"), "{text}");
        assert!(text.contains("23 45          CRC_B(AID)"), "{text}");
    }
}
