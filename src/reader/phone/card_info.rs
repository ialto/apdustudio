// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Card info (phone link §6.1, `card`): what a phone tells of the card it activated, beyond what
//! PC/SC passes on. A type A or B card's facts are decoded by ISO/IEC 14443-3
//! (`decode::iso14443`); an NFC-F card's PMm and system code, and an NFC-V card's DSFID and
//! response flags, are shown as bytes, their meaning being their families' (JIS X 6319-4,
//! ISO/IEC 15693-3). Nothing is sent to the card: the phone told it all as it found it.

use super::codec::{StorageClass, Tech};
use super::link::{Activation, Facts, Kind};
use crate::decode::{self, field, iso14443, Field, Span};
use crate::reader::Info;

const F: &str = "JIS X 6319-4";
const V: &str = "ISO/IEC 15693-3";
const B: &str = "ISO/IEC 14443-3, type B";

/// The fields of Card info, each placed in the bytes they were decoded from, one after another.
struct Shown {
    fields: Vec<Field>,
    source: Vec<u8>,
}

impl Shown {
    /// `f`, decoded from `part`, placed after the bytes so far.
    fn add(&mut self, part: &[u8], f: Field) {
        self.fields.push(f.shifted(self.source.len()));
        self.source.extend_from_slice(part);
    }

    /// A field of no bytes of its own: what the phone says in words.
    fn say(&mut self, name: &str, meaning: String) {
        self.fields.push(field(Span::None, name, meaning, ""));
    }
}

/// What the phone told of a card as it found it (§6.1, `card`), decoded, each field placed in
/// the bytes returned, one after another: the identifier, the technology's fields, the
/// historical bytes or the higher-layer response, the classes Android offers. `uid` stands for
/// it all from a phone that tells none of it (a test's). Card info shows them; the card-facts
/// study's `decode.contactless` is to give scripts the same tree.
pub fn facts(facts: Option<&Facts>, uid: &[u8]) -> (Vec<Field>, Vec<u8>) {
    let mut s = Shown {
        fields: Vec::new(),
        source: Vec::new(),
    };
    match facts {
        Some(facts) => {
            let uid = facts.tag.uid.as_slice();
            match &facts.tag.tech {
                Tech::A { atqa, sak } => {
                    s.add(uid, iso14443::uid(uid, Some(*atqa)));
                    s.add(atqa, iso14443::atqa(*atqa));
                    s.add(&[*sak], iso14443::sak(*sak));
                }
                Tech::B {
                    application_data,
                    protocol_info,
                } => {
                    s.add(uid, iso14443::pupi(uid));
                    s.add(
                        application_data,
                        iso14443::application_data(*application_data, protocol_info),
                    );
                    s.add(protocol_info, iso14443::protocol_info(protocol_info));
                }
                Tech::F { pmm, system_code } => {
                    let n = uid.len();
                    s.add(uid, field(Span::bytes(0, n), "IDm", "Its identifier", F));
                    s.add(
                        pmm,
                        field(Span::bytes(0, 8), "PMm", "Shown as it is: the family's", F),
                    );
                    s.add(
                        system_code,
                        field(
                            Span::bytes(0, 2),
                            "System code",
                            "Shown as it is: the family's",
                            F,
                        ),
                    );
                }
                Tech::V {
                    dsfid,
                    response_flags,
                } => {
                    let n = uid.len();
                    s.add(
                        uid,
                        field(
                            Span::bytes(0, n),
                            "UID",
                            "As the card sends it: the least significant byte first",
                            V,
                        ),
                    );
                    s.add(
                        &[*dsfid],
                        field(
                            Span::bytes(0, 1),
                            "DSFID",
                            "Data storage format identifier, shown as it is",
                            V,
                        ),
                    );
                    s.add(
                        &[*response_flags],
                        field(Span::bytes(0, 1), "Response flags", "Shown as they are", V),
                    );
                }
            }
            if let Some(h) = &facts.historical {
                let mut meaning = format!(
                    "{}, from its answer to select (ATS)",
                    decode::count_bytes(h.len())
                );
                if h.len() > 15 {
                    meaning.push_str("; the ATR holds the first 15");
                }
                s.add(
                    h,
                    field(
                        Span::bytes(0, h.len()),
                        "Historical bytes",
                        meaning,
                        "ISO/IEC 14443-4",
                    ),
                );
            }
            if let Some(r) = &facts.hi_layer_response {
                s.add(
                    r,
                    field(
                        Span::bytes(0, r.len()),
                        "Higher-layer response",
                        "What the card added to its answer to ATTRIB, which PC/SC doesn't pass on",
                        B,
                    ),
                );
            }
        }
        // A phone that tells none of it (a test's): its identifier only.
        None => {
            let n = uid.len();
            s.add(
                uid,
                field(Span::bytes(0, n), "UID", "As the phone gives it", ""),
            );
        }
    }
    let classes: Vec<&str> = facts
        .iter()
        .flat_map(|f| &f.tag.storage_classes)
        .map(|c| match c {
            StorageClass::MifareClassic => "MifareClassic",
            StorageClass::MifareUltralight => "MifareUltralight",
        })
        .collect();
    if !classes.is_empty() {
        s.say(
            "Android's classes",
            format!(
                "{}: what the phone can reach of its memory, not what the card is",
                classes.join(", ")
            ),
        );
    }
    (s.fields, s.source)
}

/// Card info for the card `a` that the phone whose reader is `reader` activated: a line that
/// says what it is, then its facts decoded (`facts`), the ATR the phone built and the longest
/// command it takes.
pub fn info(reader: &str, a: &Activation) -> Info {
    let tech = a.facts.as_ref().map(|f| &f.tag.tech);
    let (what, tail) = match (&a.kind, tech) {
        (Kind::Apdu { .. }, Some(Tech::A { .. })) => ("a type A card that takes APDUs".into(), ""),
        (Kind::Apdu { .. }, Some(Tech::B { .. })) => ("a type B card that takes APDUs".into(), ""),
        (Kind::Apdu { .. }, _) => ("a card that takes APDUs".into(), ""),
        (Kind::Other { tech }, _) => (
            format!("an {tech} card that takes no APDUs"),
            ": no command reaches it through a phone",
        ),
    };
    // Its identifier in the line, so that Find and the saved exchanges hold it.
    let (id_name, id) = match &a.facts {
        Some(f) => match f.tag.tech {
            Tech::B { .. } => ("PUPI", f.tag.uid.as_slice()),
            Tech::F { .. } => ("IDm", f.tag.uid.as_slice()),
            _ => ("UID", f.tag.uid.as_slice()),
        },
        None => ("UID", a.uid.as_slice()),
    };
    let id = if id.is_empty() {
        String::new()
    } else {
        format!(", {id_name} {}", crate::scenario::hex_spaced(id))
    };
    let (fields, source) = facts(a.facts.as_deref(), &a.uid);
    let mut s = Shown { fields, source };
    if let Kind::Apdu { atr, limits } = &a.kind {
        s.add(
            atr,
            field(
                Span::bytes(0, atr.len()),
                "ATR",
                "As the phone built it, as PC/SC part 3 does: decoded on its own below",
                "PC/SC part 3",
            ),
        );
        s.say(
            "Longest command",
            format!(
                "{} through this phone; extended length {}",
                decode::count_bytes(limits.max_command),
                if limits.extended { "too" } else { "not sent" }
            ),
        );
    }
    // Android gives the SAK of the last cascade level only.
    let sak = match tech {
        Some(Tech::A { .. }) => " (the SAK of the last cascade level)",
        _ => "",
    };
    Info {
        // Not the activation's number: a count the phone link keeps, from a random start, which
        // tells the person nothing.
        line: format!("Card info, {reader}: {what}{id}{tail}."),
        title: format!("As the phone gives it{sak}"),
        fields: s.fields,
        source: s.source,
        atr: a.kind.atr().map(<[u8]>::to_vec),
    }
}

/// Card info as the log keeps it (`Info::text`).
#[cfg(test)]
fn text(reader: &str, a: &Activation) -> String {
    info(reader, a).text()
}

#[cfg(test)]
mod tests {
    use super::super::codec::Tag;
    use super::super::link::{Facts, Limits};
    use super::*;

    fn activation(kind: Kind, tag: Option<Tag>, historical: Option<Vec<u8>>) -> Activation {
        Activation {
            number: 1041,
            kind,
            uid: tag.as_ref().map(|t| t.uid.clone()).unwrap_or_default(),
            facts: tag.map(|tag| {
                Box::new(Facts {
                    tag,
                    historical,
                    hi_layer_response: None,
                })
            }),
        }
    }

    fn apdu(atr: &[u8]) -> Kind {
        Kind::Apdu {
            atr: atr.to_vec(),
            limits: Limits {
                max_command: 261,
                extended: false,
            },
        }
    }

    /// The text's lines with their columns' padding made one space.
    fn flat(text: &str) -> Vec<String> {
        text.lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }

    /// Card info is a line, the fields under a title, each placed in the bytes returned, and
    /// the ATR, which has a decoding of its own: the detail lays them out in columns.
    #[test]
    fn card_info_is_a_line_and_the_facts_decoded() {
        let tag = Tag {
            uid: vec![0x08, 0xA1, 0x23, 0x45],
            tech: Tech::A {
                atqa: [0x04, 0x00],
                sak: 0x20,
            },
            storage_classes: Vec::new(),
        };
        let atr = [0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05];
        let a = activation(
            apdu(&atr),
            Some(tag.clone()),
            Some(vec![0x41, 0x50, 0x44, 0x55]),
        );
        let i = info("Phone Pixel 6 (NFC)", &a);
        assert_eq!(
            i.line,
            "Card info, Phone Pixel 6 (NFC): a type A card that takes APDUs, UID 08 A1 23 45."
        );
        assert_eq!(
            i.title,
            "As the phone gives it (the SAK of the last cascade level)"
        );
        let names: Vec<&str> = i.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "UID",
                "ATQA",
                "SAK",
                "Historical bytes",
                "ATR",
                "Longest command"
            ]
        );
        let shown: Vec<String> = i.fields.iter().map(|f| f.at.text(&i.source)).collect();
        assert_eq!(
            shown,
            [
                "08 A1 23 45",
                "04 00",
                "20",
                "41 50 44 55",
                "3B 84 80 01 41 50 44 55 05",
                ""
            ]
        );
        // The ATQA's two bytes, each decoded under it.
        assert_eq!(i.fields[1].children.len(), 2);
        assert_eq!(i.atr.as_deref(), Some(&atr[..]));
        // What the phone told alone, without the ATR the phone built: what a script is to get.
        let (fields, source) = facts(a.facts.as_deref(), &a.uid);
        assert_eq!(fields[..], i.fields[..4]);
        assert_eq!(source, i.source[..source.len()]);
        // A card that takes no APDUs has no ATR.
        let b = activation(Kind::Other { tech: "NFC-A" }, Some(tag), None);
        assert_eq!(info("Phone Pixel 6 (NFC)", &b).atr, None);
    }

    /// The phone link's type A example (§8.3): historical bytes 41 50 44 55.
    #[test]
    fn a_type_a_card_s_facts_are_decoded() {
        let tag = Tag {
            uid: vec![0x08, 0xA1, 0x23, 0x45],
            tech: Tech::A {
                atqa: [0x04, 0x00],
                sak: 0x20,
            },
            storage_classes: Vec::new(),
        };
        let atr = [0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05];
        let a = activation(apdu(&atr), Some(tag), Some(vec![0x41, 0x50, 0x44, 0x55]));
        let text = text("Phone Pixel 6 (NFC)", &a);
        let lines = flat(&text);
        assert_eq!(
            lines[..10],
            [
                "Card info, Phone Pixel 6 (NFC): a type A card that takes APDUs, UID 08 A1 23 45. \
                 As the phone gives it (the SAK of the last cascade level):",
                "08 A1 23 45 UID 4 bytes (single size): UID0 08, the rest drawn at random by the \
                 card [ISO/IEC 14443-3, type A]",
                "04 00 ATQA Answer to request, as the card sends it: the least significant byte \
                 first [ISO/IEC 14443-3, type A]",
                "04 b8 to b1 A UID of 4 bytes (single size); bit frame anticollision: b3 set \
                 [ISO/IEC 14443-3, type A]",
                "00 b16 to b9 b12 to b9 0000: the card's own coding (proprietary); b16 to b13 \
                 0000 (RFU) [ISO/IEC 14443-3, type A]",
                "20 SAK Select acknowledge: the UID is complete (b3 clear); the card follows \
                 ISO/IEC 14443-4 (b6 set) [ISO/IEC 14443-3, type A]",
                "41 50 44 55 Historical bytes 4 bytes, from its answer to select (ATS) [ISO/IEC \
                 14443-4]",
                // Longer than the bytes column: a line of its own.
                "3B 84 80 01 41 50 44 55 05",
                "ATR As the phone built it, as PC/SC part 3 does: decoded on its own below \
                 [PC/SC part 3]",
                "Longest command 261 bytes through this phone; extended length not sent",
            ]
        );
        // Then the ATR, decoded as the Connected note's is.
        assert_eq!(lines[10], "ATR 3B 84 80 01 41 50 44 55 05");
        assert_eq!(
            lines[11..],
            flat(&decode::to_text(&decode::atr(&atr), &atr))[..]
        );
    }

    /// The phone link's type B example (§8.3): application data A1 23 45 67, protocol
    /// information 00 81 71; and what the card added to its answer to ATTRIB.
    #[test]
    fn a_type_b_card_s_facts_are_decoded() {
        let tag = Tag {
            uid: vec![0xA1, 0x23, 0x45, 0x67],
            tech: Tech::B {
                application_data: [0xA1, 0x23, 0x45, 0x67],
                protocol_info: vec![0x00, 0x81, 0x71],
            },
            storage_classes: Vec::new(),
        };
        let atr = [
            0x3B, 0x88, 0x80, 0x01, 0xA1, 0x23, 0x45, 0x67, 0x00, 0x81, 0x71, 0x00, 0x59,
        ];
        let mut a = activation(apdu(&atr), Some(tag), None);
        a.facts.as_mut().unwrap().hi_layer_response = Some(vec![0x90]);
        let lines = flat(&text("Phone Pixel 6 (NFC)", &a));
        assert!(
            lines[0].contains("a type B card that takes APDUs"),
            "{lines:?}"
        );
        assert!(lines[1].starts_with("A1 23 45 67 PUPI Pseudo-unique PICC identifier"));
        assert!(lines[2].starts_with(
            "A1 23 45 67 Application data The card's own coding (ADC 00, proprietary)"
        ));
        assert!(lines[3].starts_with("00 81 71 Protocol information From the card's answer"));
        assert!(lines[4].starts_with("00 Bit rates 106 kbit/s only, both ways"));
        assert!(lines[5].starts_with(
            "81 Frame size, protocol type The largest frame it takes: 256 bytes; it follows \
             ISO/IEC 14443-4 (b1 set)"
        ));
        assert!(lines[6].starts_with(
            "71 FWI, ADC, FO Frame waiting time 38.7 ms (FWI 7); application data proprietary \
             (ADC 00); it takes CID, not NAD"
        ));
        assert!(lines[7]
            .starts_with("90 Higher-layer response What the card added to its answer to ATTRIB"));
        assert_eq!(lines[8], "3B 88 80 01 A1 23 45 67 00 81 71 00 59");
        assert!(lines[9].starts_with("ATR As the phone built it"));
    }

    /// A card that takes no APDUs: its family's fields, as bytes; Android's classes.
    #[test]
    fn an_nfc_f_or_nfc_v_card_s_facts_show_as_bytes() {
        let tag = Tag {
            uid: vec![0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF],
            tech: Tech::F {
                pmm: [0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x02, 0x03],
                system_code: [0xA1, 0x23],
            },
            storage_classes: Vec::new(),
        };
        let a = activation(Kind::Other { tech: "NFC-F" }, Some(tag), None);
        assert_eq!(
            flat(&text("Phone Pixel 6 (NFC)", &a)),
            [
                "Card info, Phone Pixel 6 (NFC): an NFC-F card that takes no APDUs, IDm 01 23 45 \
                 67 89 AB CD EF: no command reaches it through a phone. As the phone gives it:",
                "01 23 45 67 89 AB CD EF IDm Its identifier [JIS X 6319-4]",
                "F0 41 50 44 55 01 02 03 PMm Shown as it is: the family's [JIS X 6319-4]",
                "A1 23 System code Shown as it is: the family's [JIS X 6319-4]",
            ]
        );
        let tag = Tag {
            uid: vec![0x45, 0x23, 0xA1, 0x08, 0x01, 0x02, 0x03, 0xE0],
            tech: Tech::V {
                dsfid: 0x00,
                response_flags: 0x00,
            },
            storage_classes: vec![StorageClass::MifareUltralight],
        };
        let a = activation(Kind::Other { tech: "NFC-V" }, Some(tag), None);
        assert_eq!(
            flat(&text("Phone Pixel 6 (NFC)", &a))[1..],
            [
                "45 23 A1 08 01 02 03 E0 UID As the card sends it: the least significant byte \
                 first [ISO/IEC 15693-3]",
                "00 DSFID Data storage format identifier, shown as it is [ISO/IEC 15693-3]",
                "00 Response flags Shown as they are [ISO/IEC 15693-3]",
                "Android's classes MifareUltralight: what the phone can reach of its memory, not \
                 what the card is",
            ]
        );
    }
}
