// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Card info (phone link §6.1, `card`): what a phone tells of the card it activated, beyond what
//! PC/SC passes on. A type A or B card's facts are decoded by ISO/IEC 14443-3
//! (`decode::iso14443`); an NFC-F card's PMm and system code, and an NFC-V card's DSFID and
//! response flags, are shown as bytes, their meaning being their families' (JIS X 6319-4,
//! ISO/IEC 15693-3). Nothing is sent to the card: the phone told it all as it found it.

use super::codec::Tech;
use super::link::{Activation, Facts};
use crate::decode::{self, field, iso14443, Field, Span};
use crate::reader::{Contactless, Info};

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
        .map(|c| c.name())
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

/// What a card is, in Card info's words: "a type A card that takes APDUs", "an NFC-V storage
/// card". `tech` None: a phone that told none of it (a test's).
pub fn what(storage: bool, tech: Option<&Tech>) -> &'static str {
    match (storage, tech) {
        (false, Some(Tech::A { .. })) => "a type A card that takes APDUs",
        (false, Some(Tech::B { .. })) => "a type B card that takes APDUs",
        (false, _) => "a card that takes APDUs",
        (true, Some(Tech::A { .. })) => "a type A storage card",
        (true, Some(Tech::B { .. })) => "a type B storage card",
        (true, Some(Tech::F { .. })) => "an NFC-F storage card",
        (true, Some(Tech::V { .. })) => "an NFC-V storage card",
        (true, None) => "a storage card",
    }
}

/// The name of a card's identifier: a type B card's PUPI, an NFC-F card's IDm, another's UID.
pub fn id_name(tech: Option<&Tech>) -> &'static str {
    match tech {
        Some(Tech::B { .. }) => "PUPI",
        Some(Tech::F { .. }) => "IDm",
        _ => "UID",
    }
}

/// Android gives a type A card's SAK of the last cascade level only.
const LAST_SAK: &str = " (the SAK of the last cascade level)";

/// What a reader told of a card, in a few words: "a type A card that takes APDUs, UID 08 A1 23
/// 45".
pub fn line(c: &Contactless) -> String {
    let tech = Some(&c.facts.tag.tech);
    let uid = &c.facts.tag.uid;
    let mut s = what(c.storage, tech).to_string();
    if !uid.is_empty() {
        s.push_str(&format!(
            ", {} {}",
            id_name(tech),
            crate::scenario::hex_spaced(uid)
        ));
    }
    s
}

/// What a reader told of a card, decoded as Card info shows it (`facts`), under one field: its
/// value holds the bytes the fields lie in, one after another.
pub fn tree(c: &Contactless) -> Field {
    let tech = &c.facts.tag.tech;
    let (fields, source) = facts(Some(&c.facts), &c.facts.tag.uid);
    let what = what(c.storage, Some(tech));
    let sak = if matches!(tech, Tech::A { .. }) {
        LAST_SAK
    } else {
        ""
    };
    let mut root = field(
        Span::bytes(0, source.len()),
        "Contactless card",
        format!(
            "{}{}, as the phone gives it{sak}",
            what[..1].to_uppercase(),
            &what[1..]
        ),
        "",
    );
    root.value = Some(decode::Value::Bytes(source));
    root.children = fields;
    root
}

/// Card info for the card `a` that the phone whose reader is `reader` activated: a line that
/// says what it is, then its facts decoded (`facts`), the ATR the phone built, the longest
/// command it takes and, for a storage card, the longest frame it sends the card.
pub fn info(reader: &str, a: &Activation) -> Info {
    let tech = a.facts.as_ref().map(|f| &f.tag.tech);
    let what = what(a.max_frame.is_some(), tech);
    // Its identifier in the line, so that Find and the saved exchanges hold it.
    let id = match &a.facts {
        Some(f) => f.tag.uid.as_slice(),
        None => a.uid.as_slice(),
    };
    let id_name = id_name(tech);
    let id = if id.is_empty() {
        String::new()
    } else {
        format!(", {id_name} {}", crate::scenario::hex_spaced(id))
    };
    let (fields, source) = facts(a.facts.as_deref(), &a.uid);
    let mut s = Shown { fields, source };
    s.add(
        &a.atr,
        field(
            Span::bytes(0, a.atr.len()),
            "ATR",
            "As the phone built it, as PC/SC part 3 does: decoded on its own below",
            "PC/SC part 3",
        ),
    );
    let limits = a.limits;
    let extended = if limits.extended { "too" } else { "not sent" };
    match a.max_frame {
        None => s.say(
            "Longest command",
            format!(
                "{} through this phone; extended length {extended}",
                decode::count_bytes(limits.max_command)
            ),
        ),
        Some(frame) => {
            s.say(
                "Longest command",
                format!(
                    "{} that the phone takes for this card and carries out itself; extended \
                     length {extended}",
                    decode::count_bytes(limits.max_command)
                ),
            );
            s.say(
                "Longest frame",
                format!(
                    "{} that the phone sends the card at once, in a transparent exchange's \
                     data object 95",
                    decode::count_bytes(frame)
                ),
            );
        }
    }
    let sak = match tech {
        Some(Tech::A { .. }) => LAST_SAK,
        _ => "",
    };
    Info {
        // Not the activation's number: a count the phone link keeps, from a random start, which
        // tells the person nothing.
        line: format!("Card info, {reader}: {what}{id}."),
        title: format!("As the phone gives it{sak}"),
        fields: s.fields,
        source: s.source,
        atr: Some(a.atr.clone()),
    }
}

/// Card info as the log keeps it (`Info::text`).
#[cfg(test)]
fn text(reader: &str, a: &Activation) -> String {
    info(reader, a).text()
}

#[cfg(test)]
mod tests {
    use super::super::codec::{StorageClass, Tag};
    use super::super::link::{Facts, Limits};
    use super::*;

    /// An activation with this ATR: an ISO-DEP card's, taking commands of 261 bytes, or a
    /// storage card's, with its longest frame.
    fn activation(
        atr: &[u8],
        max_frame: Option<usize>,
        tag: Option<Tag>,
        historical: Option<Vec<u8>>,
    ) -> Activation {
        Activation {
            number: 1041,
            atr: atr.to_vec(),
            limits: match max_frame {
                None => Limits {
                    max_command: 261,
                    extended: false,
                },
                Some(frame) => Limits {
                    max_command: frame + 30,
                    extended: true,
                },
            },
            max_frame,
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

    /// A storage card's ATR (phone link §8.3): standard `ss`, name `nn`.
    fn storage_atr(ss: u8, nn: [u8; 2]) -> Vec<u8> {
        let mut atr = vec![
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03,
        ];
        atr.extend([0x06, ss, nn[0], nn[1], 0x00, 0x00, 0x00, 0x00]);
        let tck = atr[1..].iter().fold(0, |x, b| x ^ b);
        atr.push(tck);
        atr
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
            &atr,
            None,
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
        // A storage card has the ATR the phone built for it too.
        let atr = storage_atr(0x03, [0x00, 0x03]);
        let b = activation(&atr, Some(253), Some(tag), None);
        assert_eq!(info("Phone Pixel 6 (NFC)", &b).atr, Some(atr));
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
        let a = activation(&atr, None, Some(tag), Some(vec![0x41, 0x50, 0x44, 0x55]));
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
        let mut a = activation(&atr, None, Some(tag), None);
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

    /// A storage card: its facts, the ATR the phone built, the longest command it takes for the
    /// card and the longest frame it sends it; an NFC-F or NFC-V card's family's fields, as
    /// bytes; Android's classes.
    #[test]
    fn a_storage_card_s_facts_are_shown() {
        let tag = Tag {
            uid: vec![0x04, 0xA1, 0x23, 0x45, 0x67, 0x89, 0x80],
            tech: Tech::A {
                atqa: [0x44, 0x00],
                sak: 0x00,
            },
            storage_classes: vec![StorageClass::MifareUltralight],
        };
        let atr = storage_atr(0x03, [0x00, 0x03]);
        let a = activation(&atr, Some(253), Some(tag), None);
        let lines = flat(&text("Phone Pixel 6 (NFC)", &a));
        assert_eq!(
            lines[0],
            "Card info, Phone Pixel 6 (NFC): a type A storage card, UID 04 A1 23 45 67 89 80. As \
             the phone gives it (the SAK of the last cascade level):"
        );
        assert!(
            lines.contains(
                &"Android's classes MifareUltralight: what the phone can reach of its memory, \
                  not what the card is"
                    .to_string()
            ),
            "{lines:?}"
        );
        let at = lines
            .iter()
            .position(|l| l.starts_with("ATR As the phone built it"));
        assert_eq!(
            lines[at.expect("the ATR") + 1..at.unwrap() + 3],
            [
                "Longest command 283 bytes that the phone takes for this card and carries out \
                 itself; extended length too",
                "Longest frame 253 bytes that the phone sends the card at once, in a transparent \
                 exchange's data object 95",
            ]
        );
    }

    /// An NFC-F or NFC-V card: its family's fields, as bytes.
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
        let a = activation(&storage_atr(0x11, [0x00, 0x3B]), Some(255), Some(tag), None);
        assert_eq!(
            flat(&text("Phone Pixel 6 (NFC)", &a))[..4],
            [
                "Card info, Phone Pixel 6 (NFC): an NFC-F storage card, IDm 01 23 45 67 89 AB CD \
                 EF. As the phone gives it:",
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
        let a = activation(&storage_atr(0x0B, [0x00, 0x00]), Some(253), Some(tag), None);
        let lines = flat(&text("Phone Pixel 6 (NFC)", &a));
        assert!(
            lines[0].contains("an NFC-V storage card, UID 45 23"),
            "{lines:?}"
        );
        let at = lines
            .iter()
            .position(|l| l.starts_with("Android's classes"));
        assert_eq!(
            [&lines[1..4], &lines[at.expect("the classes")..=at.unwrap()]].concat(),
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
