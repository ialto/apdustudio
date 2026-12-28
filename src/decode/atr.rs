// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The ATR: ISO/IEC 7816-3 §8, the historical bytes of ISO/IEC 7816-4 §8, and the ATR a
//! contactless reader builds per PC/SC part 3.

use super::*;

/// Fi and the matching maximum clock in MHz, by TA1's high nibble (None: reserved).
const FI: [Option<(u16, &str)>; 16] = [
    Some((372, "4")),
    Some((372, "5")),
    Some((558, "6")),
    Some((744, "8")),
    Some((1116, "12")),
    Some((1488, "16")),
    Some((1860, "20")),
    None,
    None,
    Some((512, "5")),
    Some((768, "7.5")),
    Some((1024, "10")),
    Some((1536, "15")),
    Some((2048, "20")),
    None,
    None,
];

/// Di by TA1's low nibble (None: reserved).
const DI: [Option<u8>; 16] = [
    None,
    Some(1),
    Some(2),
    Some(4),
    Some(8),
    Some(16),
    Some(32),
    Some(64),
    Some(12),
    Some(20),
    None,
    None,
    None,
    None,
    None,
    None,
];

fn ta1(b: u8) -> String {
    let f = FI.get(usize::from(b >> 4)).copied().flatten();
    let d = DI.get(usize::from(b & 0x0F)).copied().flatten();
    match (f, d) {
        (Some((fi, fmax)), Some(di)) => format!(
            "Fi = {fi} (f max {fmax} MHz), Di = {di}: {} clock cycles per bit",
            u32::from(fi) / u32::from(di)
        ),
        _ => "Fi or Di reserved for future use".into(),
    }
}

fn protocol_name(t: u8) -> String {
    match t {
        0 => "T=0 (character protocol)".into(),
        1 => "T=1 (block protocol)".into(),
        15 => "T=15 (global interface bytes follow)".into(),
        14 => "T=14 (not standardized by ISO)".into(),
        _ => format!("T={t} (reserved for future use)"),
    }
}

/// The meaning of an interface byte: which one (A..D), its group i, and the protocol T the
/// group belongs to (the T given by TD(i-1); group 1 is global).
fn interface_meaning(letter: char, i: usize, t: u8, b: u8) -> (String, &'static str) {
    match (letter, i, t) {
        ('A', 1, _) => (ta1(b), ISO3_GLOBAL),
        ('B', 1, _) => (
            if b == 0 {
                "No programming voltage (deprecated parameter)".into()
            } else {
                "Programming voltage and current (deprecated: should be absent or 00)".into()
            },
            ISO3_GLOBAL,
        ),
        ('C', 1, _) => (
            if b == 0xFF {
                "N = 255: minimum guard time (12 etu with T=0, 11 etu with T=1)".into()
            } else {
                format!("N = {b}: {b} etu of extra guard time")
            },
            ISO3_GLOBAL,
        ),
        ('A', 2, _) => {
            let can_change = b & 0x80 == 0;
            let implicit = b & 0x10 != 0;
            (
                format!(
                    "Specific mode, protocol T={}; {}; {}",
                    b & 0x0F,
                    if can_change {
                        "the card can change to negotiable mode"
                    } else {
                        "the card cannot change mode"
                    },
                    if implicit {
                        "parameters defined implicitly"
                    } else {
                        "parameters from the interface bytes"
                    }
                ),
                ISO3_GLOBAL,
            )
        }
        ('B', 2, _) => (
            "Programming voltage (deprecated: should be absent)".into(),
            ISO3_GLOBAL,
        ),
        ('C', 2, 0) => (
            format!("WI = {b}: work waiting time of T=0 (960 × {b} × Fi/f)"),
            "ISO/IEC 7816-3 §10.2",
        ),
        ('A', _, 1) => (
            format!("IFSC = {b}: the card's information field size"),
            ISO3_T1,
        ),
        ('B', _, 1) => (
            format!(
                "BWI = {}, CWI = {}: block and character waiting times",
                b >> 4,
                b & 0x0F
            ),
            ISO3_T1,
        ),
        ('C', _, 1) => (
            if b & 1 == 0 {
                "Error detection code: LRC".into()
            } else {
                "Error detection code: CRC".into()
            },
            ISO3_T1,
        ),
        ('A', _, 15) => {
            let clock = match b >> 6 {
                0 => "clock stop not supported",
                1 => "clock stop in state L",
                2 => "clock stop in state H",
                _ => "clock stop with no preference",
            };
            let mut classes = Vec::new();
            for (bit, name) in [(1, "A (5 V)"), (2, "B (3 V)"), (4, "C (1.8 V)")] {
                if b & bit != 0 {
                    classes.push(name);
                }
            }
            let classes = if classes.is_empty() {
                "no class indicated".to_string()
            } else {
                format!("classes {}", classes.join(", "))
            };
            (format!("{clock}; {classes}"), ISO3_T15)
        }
        ('B', _, 15) => (
            if b == 0 {
                "No standard or proprietary use of contact C6".into()
            } else {
                format!("Use of contact C6 (SPU): 0x{b:02X}")
            },
            ISO3_T15,
        ),
        _ => (format!("Specific to T={t}"), ISO3_GLOBAL),
    }
}

/// Decodes an ATR.
pub fn atr(atr: &[u8]) -> Vec<Field> {
    let mut out = Vec::new();
    // Where the bytes left start.
    let here = |rest: &[u8]| atr.len() - rest.len();
    let Some((&ts, rest)) = atr.split_first() else {
        return out;
    };
    out.push(field(
        at(0, 1),
        "TS",
        match ts {
            0x3B => "Direct convention",
            0x3F => "Inverse convention",
            _ => "Not a valid initial character",
        },
        ISO3_ATR,
    ));
    let Some((&t0, mut rest)) = rest.split_first() else {
        return out;
    };
    let k = usize::from(t0 & 0x0F);
    out.push(field(
        at(1, 1),
        "T0",
        format!("{} historical bytes; {}", k, present_list(t0, 1)),
        ISO3_ATR,
    ));
    // Interface bytes.
    let mut y = t0 >> 4;
    let mut i = 1usize;
    let mut t_of_group = 0u8; // group 1 is global
    let mut protocols = Vec::new();
    loop {
        let mut td = None;
        for (bit, letter) in [(1u8, 'A'), (2, 'B'), (4, 'C'), (8, 'D')] {
            if y & bit == 0 {
                continue;
            }
            let p = here(rest);
            let Some((&b, r)) = rest.split_first() else {
                out.push(problem(
                    Span::None,
                    "Malformed",
                    "The ATR ends inside its interface bytes",
                    ISO3_ATR,
                ));
                return out;
            };
            rest = r;
            let name = format!("T{letter}{i}");
            if letter == 'D' {
                let t = b & 0x0F;
                protocols.push(t);
                out.push(field(
                    at(p, 1),
                    name,
                    format!("{}; {}", protocol_name(t), present_list(b, i + 1)),
                    ISO3_ATR,
                ));
                td = Some(b);
            } else {
                let (meaning, reference) = interface_meaning(letter, i, t_of_group, b);
                out.push(field(at(p, 1), name, meaning, reference));
            }
        }
        match td {
            Some(b) => {
                y = b >> 4;
                t_of_group = b & 0x0F;
                i += 1;
            }
            None => break,
        }
        if i > 32 {
            break;
        }
    }
    // Historical bytes.
    let cl = contactless(atr);
    let h_at = here(rest);
    let hist = rest.get(..k.min(rest.len())).unwrap_or_default();
    rest = rest.get(hist.len()..).unwrap_or_default();
    if !hist.is_empty() {
        let mut h = field(
            at(h_at, hist.len()),
            "Historical bytes",
            count_bytes(hist.len()),
            ISO4_HIST,
        );
        match &cl {
            Some(c) if !c.iso_historical => {
                h.meaning = format!(
                    "{}, built by the reader: see Contactless card",
                    count_bytes(hist.len())
                );
                h.reference = PCSC3.into();
            }
            _ => h.children = shift(historical(hist), h_at),
        }
        out.push(h);
    }
    if hist.len() < k {
        out.push(problem(
            Span::None,
            "Malformed",
            format!("{} historical bytes missing", k - hist.len()),
            ISO3_ATR,
        ));
    }
    // TCK: present unless only T=0 is indicated.
    let needs_tck = protocols.iter().any(|t| *t != 0);
    let p = here(rest);
    match (rest.split_first(), needs_tck) {
        (Some((_, extra)), true) => {
            let sum = atr
                .get(1..)
                .unwrap_or_default()
                .iter()
                .fold(0u8, |a, b| a ^ b);
            let mut f = field(
                at(p, 1),
                "TCK",
                if sum == 0 {
                    "Check byte: correct (the XOR from T0 to TCK is 0)".to_string()
                } else {
                    format!("Check byte: wrong (the XOR from T0 to TCK is {sum:02X}, not 00)")
                },
                ISO3_ATR,
            );
            if sum != 0 {
                f.problem = Some(f.meaning.clone());
            }
            out.push(f);
            if !extra.is_empty() {
                out.push(problem(
                    at(p + 1, extra.len()),
                    "Malformed",
                    "Bytes after the end of the ATR",
                    ISO3_ATR,
                ));
            }
        }
        (None, true) => out.push(problem(
            Span::None,
            "TCK",
            "Missing (required when a protocol other than T=0 is indicated)",
            ISO3_ATR,
        )),
        (Some(_), false) => out.push(problem(
            at(p, rest.len()),
            "Malformed",
            "Bytes after the end of the ATR (no TCK with T=0 only)",
            ISO3_ATR,
        )),
        (None, false) => {}
    }
    if let Some(c) = cl {
        out.push(c.field);
    }
    out
}

/// "TA1, TD1 present" for the presence bits of a T0 or TD byte, group `i`.
fn present_list(b: u8, i: usize) -> String {
    let names: Vec<String> = [(0x10, 'A'), (0x20, 'B'), (0x40, 'C'), (0x80, 'D')]
        .into_iter()
        .filter(|(bit, _)| b & bit != 0)
        .map(|(_, l)| format!("T{l}{i}"))
        .collect();
    if names.is_empty() {
        "no further interface bytes".into()
    } else {
        format!("{} present", names.join(", "))
    }
}

/// The COMPACT-TLV objects of ISO/IEC 7816-4, by tag (high nibble).
fn compact_tlv_name(tag: u8) -> &'static str {
    match tag {
        0x1 => "Country code",
        0x2 => "Issuer identification number",
        0x3 => "Card service data",
        0x4 => "Initial access data",
        0x5 => "Card issuer's data",
        0x6 => "Pre-issuing data",
        0x7 => "Card capabilities",
        0x8 => "Status indicator",
        0xF => "Application identifier",
        _ => "Reserved tag",
    }
}

fn historical(h: &[u8]) -> Vec<Field> {
    let Some((&cat, body)) = h.split_first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match cat {
        0x80 => {
            out.push(field(
                at(0, 1),
                "Category indicator",
                "COMPACT-TLV data objects follow",
                ISO4_HIST,
            ));
            out.extend(shift(compact_tlv(body), 1));
        }
        0x00 => {
            out.push(field(
                at(0, 1),
                "Category indicator",
                "COMPACT-TLV data objects, then a 3-byte status indicator",
                ISO4_HIST,
            ));
            let n = body.len().saturating_sub(3);
            out.extend(shift(compact_tlv(body.get(..n).unwrap_or_default()), 1));
            if let Some(st) = body.get(n..).filter(|s| s.len() == 3) {
                out.push(status_indicator(st).shifted(1 + n));
            }
        }
        0x10 => {
            out.push(field(
                at(0, 1),
                "Category indicator",
                "A DIR data reference follows",
                ISO4_HIST,
            ));
            if !body.is_empty() {
                out.push(field(
                    at(1, body.len()),
                    "DIR data reference",
                    "Reference of the card's DIR data",
                    ISO4_HIST,
                ));
            }
        }
        0x81..=0x8F => out.push(field(
            at(0, h.len()),
            "Category indicator",
            "Reserved for future use",
            ISO4_HIST,
        )),
        _ => out.push(field(
            at(0, h.len()),
            "Proprietary",
            "Category indicator outside ISO/IEC 7816-4: the content is the issuer's",
            ISO4_HIST,
        )),
    }
    out
}

fn compact_tlv(data: &[u8]) -> Vec<Field> {
    let mut out = Vec::new();
    let mut b = data;
    while let Some((&tl, rest)) = b.split_first() {
        let off = data.len() - b.len();
        let tag = tl >> 4;
        let len = usize::from(tl & 0x0F);
        let Some(value) = rest.get(..len) else {
            out.push(problem(
                at(off, b.len()),
                "Malformed",
                "A COMPACT-TLV object runs past the historical bytes",
                ISO4_HIST,
            ));
            break;
        };
        let all = at(off, len + 1);
        let name = compact_tlv_name(tag);
        let mut f = match tag {
            0x7 => {
                let mut f = field(all, name, hex(value), ISO4_HIST);
                f.children = shift(card_capabilities(value), off + 1);
                f
            }
            0x8 => {
                let mut f = field(all, name, "", ISO4_HIST);
                f.meaning = status_indicator(value).meaning;
                f
            }
            _ => field(all, name, hex(value), ISO4_HIST),
        };
        if f.meaning.is_empty() {
            f.meaning = hex(value);
        }
        out.push(f);
        b = rest.get(len..).unwrap_or_default();
    }
    out
}

fn status_indicator(v: &[u8]) -> Field {
    let meaning = match v {
        [lcs] => format!("Life cycle status 0x{lcs:02X}"),
        [a, b] => format!("SW {a:02X}{b:02X}"),
        [lcs, a, b] => format!("Life cycle status 0x{lcs:02X}, SW {a:02X}{b:02X}"),
        _ => hex(v),
    };
    field(at(0, v.len()), "Status indicator", meaning, ISO4_HIST)
}

fn card_capabilities(v: &[u8]) -> Vec<Field> {
    let mut out = Vec::new();
    if let Some(&b) = v.first() {
        let flags = [
            (0x80, "DF selection by full DF name"),
            (0x40, "by partial DF name"),
            (0x20, "by path"),
            (0x10, "by file identifier"),
            (0x08, "implicit DF selection"),
            (0x04, "short EF identifier supported"),
            (0x02, "record number supported"),
            (0x01, "record identifier supported"),
        ];
        out.push(field(
            at(0, 1),
            "Selection methods",
            bits(b, &flags),
            ISO4_HIST,
        ));
    }
    if let Some(&b) = v.get(1) {
        out.push(field(
            at(1, 1),
            "Data coding byte",
            format!("0x{b:02X}"),
            ISO4_HIST,
        ));
    }
    if let Some(&b) = v.get(2) {
        let mut parts = Vec::new();
        if b & 0x80 != 0 {
            parts.push("command chaining".to_string());
        }
        if b & 0x40 != 0 {
            parts.push("extended Lc and Le".to_string());
        }
        let channels = match (b >> 3) & 0x03 {
            0 => "no logical channel",
            1 => "logical channels assigned by the interface device",
            2 => "logical channels assigned by the card",
            _ => "logical channels assigned by the card or the interface device",
        };
        parts.push(channels.into());
        parts.push(format!("up to {} logical channels", (b & 0x07) + 1));
        out.push(field(at(2, 1), "Third byte", parts.join(", "), ISO4_HIST));
    }
    out
}

fn bits(b: u8, flags: &[(u8, &str)]) -> String {
    let on: Vec<&str> = flags
        .iter()
        .filter(|(m, _)| b & m != 0)
        .map(|(_, n)| *n)
        .collect();
    if on.is_empty() {
        "none".into()
    } else {
        on.join(", ")
    }
}

/// The standard a contactless storage card works under, by its SS byte (PC/SC part 3's
/// supplemental document, table 2).
fn storage_standard(ss: u8) -> &'static str {
    match ss {
        0x00 => "No information given",
        0x01 => "ISO/IEC 14443 A, part 1",
        0x02 => "ISO/IEC 14443 A, part 2",
        0x03 => "ISO/IEC 14443 A, part 3",
        0x05 => "ISO/IEC 14443 B, part 1",
        0x06 => "ISO/IEC 14443 B, part 2",
        0x07 => "ISO/IEC 14443 B, part 3",
        0x09 => "ISO/IEC 15693, part 1",
        0x0A => "ISO/IEC 15693, part 2",
        0x0B => "ISO/IEC 15693, part 3",
        0x0C => "ISO/IEC 15693, part 4",
        0x0D..=0x10 => "A synchronous contact card, of a kind ISO/IEC 7816-10 defines",
        0x11 => "FeliCa",
        0x40 => "A low-frequency contactless card",
        _ => "Not in the supplemental document's table 2",
    }
}

/// A contactless storage card's name, by its NN NN bytes (PC/SC part 3's supplemental
/// document, table 3, revision 2.01.09: `00 01` to `00 3D`). The common ones are named; a
/// number past the list isn't PC/SC's, whatever a reader means by it.
fn storage_card(nn: u16) -> &'static str {
    match nn {
        0x0000 => "No name given",
        0x0001 => "MIFARE Classic 1K",
        0x0002 => "MIFARE Classic 4K",
        0x0003 => "MIFARE Ultralight",
        0x0026 => "MIFARE Mini",
        0x002F => "Jewel",
        0x0030 => "Topaz",
        0x003A => "MIFARE Ultralight C",
        0x003B => "FeliCa",
        0x0004..=0x003D => {
            "A name of the supplemental document's table 3 that ApduStudio doesn't give"
        }
        _ => "Not in the supplemental document's table 3 (revision 2.01.09)",
    }
}

fn any_problem(fs: &[Field]) -> bool {
    fs.iter()
        .any(|f| f.problem.is_some() || any_problem(&f.children))
}

/// A contactless card's ATR, as its reader builds it per PC/SC part 3.
struct Contactless {
    field: Field,
    /// The historical bytes follow ISO/IEC 7816-4: those of a type A card's ATS. The reader
    /// builds the others, a storage card's and a type B card's, in PC/SC part 3's own layout,
    /// where ISO/IEC 7816-4 would read nonsense and see problems.
    iso_historical: bool,
}

/// The ATR a contactless reader builds per PC/SC part 3: 3B 8n 80 01, then n historical bytes.
fn contactless(atr: &[u8]) -> Option<Contactless> {
    let [0x3B, t0, 0x80, 0x01, hist @ ..] = atr else {
        return None;
    };
    if t0 >> 4 != 0x8 {
        return None;
    }
    let n = usize::from(t0 & 0x0F);
    let h = hist.get(..n)?;
    let mut f = field(at(0, 4), "Contactless card", "", PCSC3);
    let mut iso_historical = false;
    if let [0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, ss, n1, n2, rest @ ..] = h {
        let nn = u16::from_be_bytes([*n1, *n2]);
        let (standard, name) = (storage_standard(*ss), storage_card(nn));
        // FeliCa is both a standard (SS) and a card's name (NN): said once.
        f.meaning = if name == standard {
            format!("Storage card (PC/SC RID A0 00 00 03 06): {standard}")
        } else {
            format!("Storage card (PC/SC RID A0 00 00 03 06): {standard}; {name}")
        };
        let mut reserved = field(
            at(15, rest.len()),
            "Reserved",
            "Zero, as PC/SC part 3 asks",
            PCSC3,
        );
        if rest != [0, 0, 0, 0] {
            reserved.meaning = "Four bytes of zero, which PC/SC part 3 reserves".into();
            reserved.problem = Some("Not four bytes of zero".into());
        }
        f.children = vec![
            field(
                at(12, 1),
                "Standard (SS)",
                storage_standard(*ss),
                PCSC3_SUP_SS,
            ),
            field(at(13, 2), "Card name (NN)", storage_card(nn), PCSC3_SUP_NN),
            reserved,
        ];
    } else if let Some(&[_, _, _, _, p0, p1, p2, mbli]) =
        // A type B card's 8 bytes end with the MBLI and a reserved nibble, 0: with another
        // value there, they are a type A card's.
        <&[u8; 8]>::try_from(h).ok().filter(|b| b[7] & 0x0F == 0)
    {
        f.meaning = "ISO/IEC 14443-4 card, probably type B: the reader copied the ATQB".into();
        f.children = vec![
            field(at(4, 4), "Application data", "From the ATQB", PCSC3),
            field(
                at(8, 3),
                "Protocol info",
                format!(
                    "Bit rates 0x{p0:02X}; frame size index {}, protocol type {}; FWI {}",
                    p1 >> 4,
                    p1 & 0x0F,
                    p2 >> 4
                ),
                PCSC3,
            ),
            field(
                at(11, 1),
                "MBLI",
                format!(
                    "MBLI {}: the card's buffer, from its answer to ATTRIB (0: not given); \
                     the low nibble is reserved, 0",
                    mbli >> 4
                ),
                PCSC3,
            ),
        ];
        // A type A card's ATS can have 8 historical bytes too: ISO/IEC 7816-4's reading stays
        // when it finds no problem in them.
        iso_historical = !any_problem(&historical(h));
    } else {
        f.meaning =
            "ISO/IEC 14443-4 card, type A: the historical bytes are those of its ATS".into();
        iso_historical = true;
    }
    Some(Contactless {
        field: f,
        iso_historical,
    })
}
