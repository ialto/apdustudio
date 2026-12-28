// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What the bytes mean, by the standards that define them: the ATR (ISO/IEC 7816-3 §8, the
//! historical bytes of ISO/IEC 7816-4 §8, and the ATR a contactless reader builds per PC/SC
//! part 3), the command APDU (ISO/IEC 7816-4 §5), the status word (ISO/IEC 7816-4 §5.6), and
//! what a contactless card tells as it is activated (ISO/IEC 14443-3).
//!
//! Each field says which bytes it covers, what they mean and where the standard defines them.
//! Values outside what the standards define are said to be so, never guessed. The texts are
//! written here, in our own words, from the standards' values; names follow their terms.

use std::borrow::Cow;

use crate::iso;

/// Where a field lies in the bytes it was decoded from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    /// Nowhere: a field that groups others, or stands for missing bytes.
    #[default]
    None,
    /// `len` bytes from byte `first`.
    Bytes { first: usize, len: usize },
    /// `len` bits from bit `first`, counted from the first byte's most significant bit.
    Bits { first: usize, len: usize },
}

impl Span {
    pub fn bytes(first: usize, len: usize) -> Span {
        Span::Bytes { first, len }
    }

    /// The same place in bytes that start `by` bytes earlier.
    pub fn shifted(self, by: usize) -> Span {
        match self {
            Span::None => Span::None,
            Span::Bytes { first, len } => Span::Bytes {
                first: first.saturating_add(by),
                len,
            },
            Span::Bits { first, len } => Span::Bits {
                first: first.saturating_add(by.saturating_mul(8)),
                len,
            },
        }
    }

    /// The bytes it covers in `source` (for bits, every byte they touch), as far as `source`
    /// goes.
    pub fn slice(self, source: &[u8]) -> &[u8] {
        let (from, to) = match self {
            Span::None => return &[],
            Span::Bytes { first, len } => (first, first.saturating_add(len)),
            Span::Bits { first, len: 0 } => (first / 8, first / 8),
            Span::Bits { first, len } => (first / 8, (first.saturating_add(len) - 1) / 8 + 1),
        };
        let to = to.min(source.len());
        source.get(from.min(to)..to).unwrap_or_default()
    }

    /// A bit field's bits in `source`, in binary, grouped by four from the first one
    /// ("0110 1001 01"), and their value when it fits in 64 bits. None for bytes.
    pub fn bits(self, source: &[u8]) -> Option<(String, Option<u64>)> {
        let Span::Bits { first, len } = self else {
            return None;
        };
        let mut digits = String::new();
        let mut value = Some(0u64);
        for (k, i) in (first..first.saturating_add(len)).enumerate() {
            let byte = *source.get(i / 8)?;
            let bit = (byte >> (7 - i % 8)) & 1;
            if k > 0 && k % 4 == 0 {
                digits.push(' ');
            }
            digits.push(if bit == 1 { '1' } else { '0' });
            value = value
                .and_then(|v| v.checked_mul(2))
                .map(|v| v | u64::from(bit));
        }
        Some((digits, if len <= 64 { value } else { None }))
    }

    /// As the detail's first column shows it: the bytes in hex, or "bits 12 to 25".
    pub fn text(self, source: &[u8]) -> String {
        match self {
            Span::Bits { first, len: 1 } => format!("bit {first}"),
            Span::Bits { first, len } => {
                format!("bits {first} to {}", first.saturating_add(len.max(1)) - 1)
            }
            _ => hex(self.slice(source)),
        }
    }
}

/// The raw value of a field, as a library's decoder gives it (`Field.value` in JavaScript).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    /// A BigInt, in decimal.
    Integer(String),
    Text(String),
    Bool(bool),
    Bytes(Vec<u8>),
}

impl Value {
    /// As the detail shows it: a whole number without decimals, bytes in hex.
    pub fn text(&self) -> String {
        match self {
            Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
            Value::Number(n) => n.to_string(),
            Value::Integer(i) => i.clone(),
            Value::Text(t) => t.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Bytes(b) => hex(b),
        }
    }
}

/// One decoded field, possibly with sub-fields: the tree the detail shows, the same for the
/// decoders built in here and for the JavaScript libraries' (`Field` in `apdustudio.d.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    /// The raw value, when the decoder gives it.
    pub value: Option<Value>,
    /// What it means, as shown.
    pub meaning: String,
    /// Where it lies in the bytes decoded.
    pub at: Span,
    /// Where the standard defines it ("ISO/IEC 7816-3 §8.3").
    pub reference: Cow<'static, str>,
    /// Why the bytes break the standard (a wrong TCK, a missing byte, bytes past the end).
    pub problem: Option<String>,
    pub children: Vec<Field>,
}

impl Field {
    /// What the detail's third column shows: the meaning, else the value; and why the bytes
    /// break the standard, when the meaning doesn't say it.
    pub fn shown(&self) -> String {
        let base = match &self.value {
            Some(v) if self.meaning.is_empty() => v.text(),
            _ => self.meaning.replace('\n', " "),
        };
        match &self.problem {
            Some(p) if *p != self.meaning && base.is_empty() => p.clone(),
            Some(p) if *p != self.meaning => format!("{base} ({p})"),
            _ => base,
        }
    }

    /// The same field and its children in bytes that start `by` bytes earlier.
    pub fn shifted(mut self, by: usize) -> Field {
        self.at = self.at.shifted(by);
        self.children = shift(self.children, by);
        self
    }
}

/// Fields decoded from a part of some bytes, placed in the whole: the part starts at `by`.
pub fn shift(fields: Vec<Field>, by: usize) -> Vec<Field> {
    fields.into_iter().map(|f| f.shifted(by)).collect()
}

/// The name of a response's status word field.
pub const SW: &str = "SW1 SW2";
/// The name of a response's data field.
pub const DATA: &str = "Data";

/// Widest bytes column in `to_text` (8 bytes); longer bytes have a line of their own, above
/// their row.
const TEXT_BYTES: usize = 3 * 8 - 1;

/// Fields decoded from `source`, as plain text, one per line, in the detail's columns: the
/// bytes (in full, or the bits), the name (indented two spaces a level), the meaning, then the
/// standard's clause in brackets. Each column is padded to its widest entry, the bytes column
/// to 8 bytes at most: longer bytes (a 13-byte ATR) are on a line of their own, whole, and
/// their row under them keeps the names' column.
pub fn to_text(fields: &[Field], source: &[u8]) -> String {
    fn rows(fs: &[Field], depth: usize, source: &[u8], out: &mut Vec<[String; 4]>) {
        for f in fs {
            out.push([
                f.at.text(source),
                format!("{}{}", "  ".repeat(depth), f.name),
                f.shown(),
                f.reference.to_string(),
            ]);
            // As deep as the detail shows them.
            if depth < MAX_DEPTH {
                rows(&f.children, depth + 1, source, out);
            }
        }
    }
    let mut all = Vec::new();
    rows(fields, 0, source, &mut all);
    let bytes_w = all
        .iter()
        .map(|r| r[0].chars().count())
        .max()
        .unwrap_or(0)
        .min(TEXT_BYTES);
    let name_w = all.iter().map(|r| r[1].chars().count()).max().unwrap_or(0);
    let mut s = String::new();
    for [bytes, name, meaning, reference] in all {
        let bytes = if bytes.chars().count() > bytes_w {
            s.push_str(&bytes);
            s.push('\n');
            String::new()
        } else {
            bytes
        };
        let mut line = format!("{bytes:bytes_w$}  {name:name_w$}  {meaning}");
        if !reference.is_empty() {
            line.push_str(&format!("  [{reference}]"));
        }
        s.push_str(line.trim_end());
        s.push('\n');
    }
    s
}

/// How deep the detail, its text and the log show a tree: a library's decoder may nest more.
pub const MAX_DEPTH: usize = 8;

/// "1 byte", "2 bytes".
pub fn count_bytes(n: usize) -> String {
    if n == 1 {
        "1 byte".into()
    } else {
        format!("{n} bytes")
    }
}

use crate::scenario::hex_spaced as hex;

/// A field of the bytes at `at`.
pub(crate) fn field(
    at: Span,
    name: impl Into<String>,
    meaning: impl Into<String>,
    reference: &'static str,
) -> Field {
    Field {
        name: name.into(),
        value: None,
        meaning: meaning.into(),
        at,
        reference: Cow::Borrowed(reference),
        problem: None,
        children: Vec::new(),
    }
}

/// A field whose bytes break the standard: its meaning says why.
fn problem(
    at: Span,
    name: impl Into<String>,
    meaning: impl Into<String>,
    reference: &'static str,
) -> Field {
    let mut f = field(at, name, meaning, reference);
    f.problem = Some(f.meaning.clone());
    f
}

/// `n` bytes from `first`.
fn at(first: usize, n: usize) -> Span {
    Span::bytes(first, n)
}

/// Where `part`, a slice of `whole`, starts in it.
pub(crate) fn offset_in(whole: &[u8], part: &[u8]) -> usize {
    (part.as_ptr() as usize)
        .saturating_sub(whole.as_ptr() as usize)
        .min(whole.len())
}

const ISO3_ATR: &str = "ISO/IEC 7816-3 §8.2";
const ISO3_GLOBAL: &str = "ISO/IEC 7816-3 §8.3";
const ISO3_T1: &str = "ISO/IEC 7816-3 §11.4";
const ISO3_T15: &str = "ISO/IEC 7816-3 §8.3 (T=15)";
const ISO4_HIST: &str = "ISO/IEC 7816-4 §8.1.1";
const ISO4_CLA: &str = "ISO/IEC 7816-4 §5.4.1";
const ISO4_CMD: &str = "ISO/IEC 7816-4 §5.1";
const ISO4_SW: &str = "ISO/IEC 7816-4 §5.6";
const PCSC3: &str = "PC/SC part 3, §3.1.3.2.3";
/// The contactless storage cards' standards and names.
const PCSC3_SUP_SS: &str = "PC/SC part 3, supplemental document, table 2";
const PCSC3_SUP_NN: &str = "PC/SC part 3, supplemental document, table 3";
/// The commands for storage cards.
const PCSC3_CMD: &str = "PC/SC part 3, §3.2.2.1";
const PCSC3_AMD1: &str = "PC/SC part 3, amendment 1, §3.2.2.1";
/// MANAGE SESSION, TRANSPARENT EXCHANGE and SWITCH PROTOCOL.
const PCSC3_SUP2: &str = "PC/SC part 3, supplemental document for contactless ICCs";
/// GET DATA's values of P1 that a phone answers, beyond part 3's.
const PHONE_GET_DATA: &str = "ApduStudio's phone link, §8.4";

mod apdu;
mod atr;
pub mod iso14443;
mod supplement;

pub use apdu::{command, response, response_to};
pub use atr::atr;

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(fs: &'a [Field], name: &str) -> &'a Field {
        fs.iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no {name} in {fs:#?}"))
    }

    /// A decoder's place far past any answer says nothing, and ends nothing.
    #[test]
    fn places_far_away_show_nothing() {
        let far = Span::Bits {
            first: usize::MAX - 1,
            len: usize::MAX,
        };
        assert_eq!(far.slice(&[1, 2]), &[] as &[u8]);
        assert!(far.text(&[1, 2]).starts_with("bits "));
        assert_eq!(far.shifted(usize::MAX).slice(&[1]), &[] as &[u8]);
        let bytes = Span::Bytes {
            first: usize::MAX,
            len: 3,
        };
        assert_eq!(bytes.shifted(5).slice(&[1]), &[] as &[u8]);
    }

    #[test]
    fn an_atr_with_compact_tlv() {
        // Made up: TA1 96, TB1 00, 15 historical bytes in COMPACT-TLV (the card issuer's data,
        // 01 to 0A, then a status indicator), no TCK (T=0 only).
        let a = [
            0x3B, 0x3F, 0x96, 0x00, 0x80, 0x5A, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
            0x09, 0x0A, 0x82, 0x90, 0x00,
        ];
        let f = atr(&a);
        assert_eq!(find(&f, "TS").meaning, "Direct convention");
        assert!(find(&f, "T0")
            .meaning
            .starts_with("15 historical bytes; TA1, TB1 present"));
        assert!(
            find(&f, "TA1")
                .meaning
                .contains("Fi = 512 (f max 5 MHz), Di = 32"),
            "{f:#?}"
        );
        let h = &find(&f, "Historical bytes").children;
        assert_eq!(
            find(h, "Category indicator").meaning,
            "COMPACT-TLV data objects follow"
        );
        // Its bytes, placed in the whole ATR.
        assert_eq!(
            find(h, "Card issuer's data").at.text(&a),
            "5A 01 02 03 04 05 06 07 08 09 0A"
        );
        assert_eq!(find(h, "Status indicator").meaning, "SW 9000");
        assert_eq!(find(h, "Status indicator").at.text(&a), "82 90 00");
        assert!(
            f.iter().all(|x| x.name != "TCK" && x.problem.is_none()),
            "{f:#?}"
        );
    }

    #[test]
    fn a_t1_atr_checks_its_tck_and_reads_t1_bytes() {
        // The demo card's: TD1 80 (TD2 follows, T=0), TD2 01 (T=1), 8 historical bytes, TCK.
        let ok = crate::demo::ATR.to_vec();
        let f = atr(&ok);
        assert_eq!(
            find(&f, "Historical bytes").at.text(&ok),
            "00 00 00 00 77 81 80 00"
        );
        assert!(find(&f, "TD2").meaning.starts_with("T=1"), "{f:#?}");
        assert!(find(&f, "TCK").meaning.contains("correct"));
        let mut bad = ok.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(find(&atr(&bad), "TCK").problem.is_some());
        assert!(find(&f, "TCK").problem.is_none());
        assert_eq!(find(&f, "TCK").at, Span::bytes(ok.len() - 1, 1));
        // T=1 interface bytes: TA3 IFSC, TB3 BWI/CWI, TC3 LRC.
        let t1 = [0x3B, 0x80, 0x81, 0x31, 0xFE, 0x45, 0x00];
        let f = atr(&t1);
        assert_eq!(
            find(&f, "TA3").meaning,
            "IFSC = 254: the card's information field size"
        );
        assert!(find(&f, "TB3").meaning.starts_with("BWI = 4, CWI = 5"));
    }

    #[test]
    fn contactless_atrs_from_pc_sc_part_3() {
        // Type A (ATS historical bytes) and type B (ATQB), made up as a reader builds them.
        let a = [0x3B, 0x84, 0x80, 0x01, 0x80, 0x52, 0x01, 0x02, 0xD4];
        let f = atr(&a);
        assert!(
            find(&f, "Contactless card").meaning.contains("type A"),
            "{f:#?}"
        );
        assert!(find(&f, "TCK").meaning.contains("correct"));
        let b = [
            0x3B, 0x88, 0x80, 0x01, 0, 0, 0, 0, 0x00, 0x71, 0x71, 0x00, 0x09,
        ];
        let f = atr(&b);
        let cl = find(&f, "Contactless card");
        assert!(cl.meaning.contains("type B"), "{cl:#?}");
        assert!(find(&cl.children, "Protocol info")
            .meaning
            .contains("frame size index 7"));
        assert!(find(&cl.children, "MBLI").meaning.starts_with("MBLI 0:"));
        let mut b8 = b;
        (b8[11], b8[12]) = (0x80, b8[12] ^ 0x80);
        let f = atr(&b8);
        let cl = find(&f, "Contactless card");
        assert!(find(&cl.children, "MBLI").meaning.starts_with("MBLI 8:"));
        assert!(find(&f, "TCK").meaning.contains("correct"));
        // PC/SC part 3 reserves the last byte's low nibble for type B, 0: 8 bytes with another
        // value there are a type A card's, from its ATS.
        let mut a8 = b;
        (a8[11], a8[12]) = (0x81, a8[12] ^ 0x81);
        let f = atr(&a8);
        let cl = find(&f, "Contactless card");
        assert!(
            cl.meaning.contains("type A") && cl.children.is_empty(),
            "{cl:#?}"
        );
        assert!(!find(&f, "Historical bytes").children.is_empty());
        // A MIFARE Classic 1K: storage card with PC/SC's RID.
        let m = [
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x6A,
        ];
        let cl = atr(&m);
        assert!(
            find(&cl, "Contactless card")
                .meaning
                .contains("MIFARE Classic 1K"),
            "{cl:#?}"
        );
        let card = find(&cl, "Contactless card");
        assert_eq!(
            find(&card.children, "Standard (SS)").meaning,
            "ISO/IEC 14443 A, part 3"
        );
        assert!(find(&card.children, "Reserved").problem.is_none());
        // PC/SC's names, and what it gives none for: an ATR with SS, NN NN and its TCK.
        let storage = |ss: u8, nn: u16, reserved: u8| {
            let mut a = m;
            a[12] = ss;
            [a[13], a[14]] = nn.to_be_bytes();
            a[18] = reserved;
            a[19] = a[1..19].iter().fold(0, |x, b| x ^ b);
            atr(&a)
        };
        let named = |ss, nn| {
            let f = storage(ss, nn, 0);
            let c = find(&f, "Contactless card");
            (
                find(&c.children, "Standard (SS)").meaning.clone(),
                find(&c.children, "Card name (NN)").meaning.clone(),
            )
        };
        assert_eq!(named(0x11, 0x003B), ("FeliCa".into(), "FeliCa".into()));
        // The line gives FeliCa once, the standard and the card's name being one word.
        let line = |ss, nn| {
            find(&storage(ss, nn, 0), "Contactless card")
                .meaning
                .clone()
        };
        assert_eq!(
            line(0x11, 0x003B),
            "Storage card (PC/SC RID A0 00 00 03 06): FeliCa"
        );
        assert_eq!(
            line(0x03, 0x002F),
            "Storage card (PC/SC RID A0 00 00 03 06): ISO/IEC 14443 A, part 3; Jewel"
        );
        assert_eq!(named(0x03, 0x002F).1, "Jewel");
        assert_eq!(named(0x03, 0x0030).1, "Topaz");
        assert_eq!(named(0x03, 0x0003).1, "MIFARE Ultralight");
        assert_eq!(
            named(0x00, 0x0000),
            ("No information given".into(), "No name given".into())
        );
        assert!(named(0x0D, 0x0000).0.contains("ISO/IEC 7816-10"));
        assert!(named(0x40, 0x0000).0.contains("low-frequency"));
        assert!(named(0x04, 0x0000).0.starts_with("Not in"));
        // A name in PC/SC's list that ApduStudio doesn't give, and numbers that aren't in it:
        // no reader's own number is taken for PC/SC's.
        assert!(named(0x03, 0x0010).1.contains("table 3"));
        for nn in [0x003E, 0xF004, 0xF011, 0xF012] {
            assert!(named(0x03, nn).1.starts_with("Not in"), "{nn:04X}");
        }
        // The four reserved bytes are zero.
        let f = storage(0x03, 0x0001, 0x01);
        let c = find(&f, "Contactless card");
        assert!(find(&c.children, "Reserved").problem.is_some(), "{c:#?}");
        // The reader builds a storage card's historical bytes: no ISO/IEC 7816-4 reading.
        let h = find(&cl, "Historical bytes");
        assert!(h.meaning.contains("see Contactless card"), "{h:#?}");
        assert!(h.children.is_empty() && !any_problem(&cl), "{cl:#?}");
        // A type A card's: they come from its ATS, and ISO/IEC 7816-4 reads them.
        assert!(!find(&atr(&a), "Historical bytes").children.is_empty());
        // 8 bytes, which ISO/IEC 7816-4 reads without a problem: type A or B, both readings.
        assert!(!find(&atr(&b), "Historical bytes").children.is_empty());
    }

    fn any_problem(fs: &[Field]) -> bool {
        fs.iter()
            .any(|f| f.problem.is_some() || any_problem(&f.children))
    }

    /// The demo card's ATR is a type B card's, which ISO/IEC 7816-4 reads as broken.
    #[test]
    fn the_demo_card_atr_is_read_as_an_atqb_without_problems() {
        let f = atr(&crate::demo::ATR);
        assert!(!any_problem(&f), "{f:#?}");
        let h = find(&f, "Historical bytes");
        assert_eq!(
            h.meaning,
            "8 bytes, built by the reader: see Contactless card"
        );
        assert!(h.children.is_empty(), "{h:#?}");
        let cl = find(&f, "Contactless card");
        assert!(cl.meaning.contains("type B"), "{cl:#?}");
        assert_eq!(
            find(&cl.children, "Application data")
                .at
                .text(&crate::demo::ATR),
            "00 00 00 00"
        );
    }

    #[test]
    fn short_or_odd_atrs_say_so_and_never_panic() {
        assert!(atr(&[]).is_empty());
        assert_eq!(atr(&[0x3B]).len(), 1);
        // T0 announces TA1 and 5 historical bytes that aren't there.
        let f = atr(&[0x3B, 0x15]);
        assert!(f
            .iter()
            .any(|x| x.meaning.contains("ends inside its interface bytes")));
        let f = atr(&[0x3B, 0x05, 0x01]);
        assert!(f
            .iter()
            .any(|x| x.meaning.contains("historical bytes missing")));
        // Every TD present: the loop is bounded.
        let mut long = vec![0x3B, 0x80];
        long.extend(std::iter::repeat_n(0x81, 100));
        let _ = atr(&long);
    }

    #[test]
    fn odd_instructions_name_a_file_in_p1_p2() {
        let f = command(&[0x00, 0xB1, 0x00, 0x05, 0x04, 0x54, 0x02, 0x00, 0x10]);
        assert_eq!(
            find(&f, "INS").meaning,
            "READ BINARY (odd INS: data in BER-TLV)"
        );
        assert_eq!(find(&f, "P1").meaning, "With P2: short EF identifier 5");
        let f = command(&[0x00, 0xCB, 0x3F, 0xFF, 0x02, 0x5C, 0x00]);
        assert_eq!(find(&f, "P1").meaning, "With P2: the current DF");
        let f = command(&[0x00, 0xCB, 0x2F, 0x00, 0x02, 0x5C, 0x00]);
        assert_eq!(find(&f, "P1").meaning, "With P2: file identifier 2F00");
        // GET DATA with an even INS: P1-P2 is a tag.
        let f = command(&[0x00, 0xCA, 0xDF, 0x21, 0x00]);
        assert!(find(&f, "P1").meaning.starts_with("Tag DF21"));
        let f = command(&[0x00, 0x0C, 0x03, 0x0D]);
        assert_eq!(find(&f, "INS").meaning, "ERASE RECORD(S)");
        assert_eq!(
            find(&f, "P2").meaning,
            "short EF identifier 1; records from P1 to the last"
        );
    }

    #[test]
    fn command_headers_decode_by_iso_7816_4() {
        let select = [
            0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
        ];
        let f = command(&select);
        assert!(find(&f, "CLA").meaning.contains("logical channel 0"));
        assert_eq!(find(&f, "INS").meaning, "SELECT");
        assert_eq!(find(&f, "P1").meaning, "Select by DF name");
        assert_eq!(
            find(&f, "P2").meaning,
            "first or only occurrence; return the FCI"
        );
        assert_eq!(find(&f, "Body").meaning, "Case 3, short lengths");
        let body = &find(&f, "Body").children;
        assert_eq!(find(body, "Lc").at.text(&select), "06");
        assert_eq!(find(body, "Data").at.text(&select), "F0 41 50 44 55 01");
        assert_eq!(find(&f, "Body").at, Span::None);
        // Case 4 extended: Lc 00 00 02, data, Le 01 00.
        let ext = [0x00, 0x88, 0, 0, 0x00, 0x00, 0x02, 0xAB, 0xCD, 0x01, 0x00];
        let f = command(&ext);
        let body = &find(&f, "Body").children;
        assert_eq!(find(&f, "Body").meaning, "Case 4, extended lengths");
        assert_eq!(find(body, "Lc").at.text(&ext), "00 00 02");
        assert_eq!(find(body, "Le").at.text(&ext), "01 00");
        let f = command(&[0x00, 0xB2, 0x01, 0x0C, 0x00]);
        assert_eq!(
            find(&f, "P2").meaning,
            "short EF identifier 1; record number P1"
        );
        assert!(find(&f, "Body")
            .children
            .iter()
            .any(|c| c.meaning.contains("256")));
        let f = command(&[0xFF, 0xCA, 0x00, 0x00, 0x00]);
        assert!(find(&f, "CLA").meaning.contains("PC/SC part 3"));
        assert_eq!(find(&f, "INS").meaning, "GET DATA: the card's UID");
        assert_eq!(find(&f, "INS").reference, "PC/SC part 3, §3.2.2.1");
        // Class FF: each command by the document that defines it.
        let ins = |apdu: &[u8]| {
            let f = command(apdu);
            let i = find(&f, "INS");
            (i.meaning.clone(), i.reference.to_string())
        };
        for (apdu, name, reference) in [
            (
                &[0xFF, 0x20, 0x00, 0x00, 0x02, 0x12, 0x34][..],
                "VERIFY",
                "§3.2.2.1",
            ),
            (&[0xFF, 0x88, 0x00, 0x04][..], "AUTHENTICATE", "§3.2.2.1"),
            (
                &[0xFF, 0xC2, 0x00, 0x00, 0x02, 0x81, 0x00][..],
                "MANAGE SESSION",
                "contactless",
            ),
            (
                &[0xFF, 0xC2, 0x00, 0x01, 0x03, 0x95, 0x01, 0x30][..],
                "TRANSPARENT EXCHANGE",
                "contactless",
            ),
            (
                &[0xFF, 0xC2, 0x00, 0x02, 0x00][..],
                "SWITCH PROTOCOL",
                "contactless",
            ),
            (
                &[0xFF, 0xC2, 0x00, 0x03, 0x00][..],
                "INCREMENT / DECREMENT VALUE",
                "amendment 1",
            ),
            (
                &[0xFF, 0x70, 0x07, 0x2F, 0x00][..],
                "USB vendor ID 0x072F",
                "amendment 1",
            ),
        ] {
            let (meaning, at) = ins(apdu);
            assert!(meaning.contains(name), "{apdu:02X?}: {meaning}");
            assert!(at.contains(reference), "{apdu:02X?}: {at}");
        }
        // AUTHENTICATE is obsolete; an FF C2 that no document defines isn't named.
        assert!(ins(&[0xFF, 0x88, 0x00, 0x04]).0.contains("obsolete"));
        assert_eq!(
            ins(&[0xFF, 0xC2, 0x00, 0x09, 0x00]).0,
            "Not a PC/SC part 3 command"
        );
        assert_eq!(
            ins(&[0xFF, 0x12, 0x00, 0x00]).0,
            "Not a PC/SC part 3 command"
        );
        let f = command(&[0x80, 0xCA, 0xDF, 0x20, 0x00]);
        assert!(find(&f, "CLA").meaning.starts_with("Proprietary"));
        let f = command(&[0x00, 0x20, 0x00, 0x81, 0x02, 0x12, 0x34]);
        assert_eq!(find(&f, "P2").meaning, "Specific reference 1");
        assert!(command(&[0x00, 0xA4, 0x04])
            .first()
            .unwrap()
            .meaning
            .contains("no ISO/IEC 7816-4 case"));
    }

    /// GET DATA's values that a phone answers, beyond part 3's, are named as ApduStudio's own.
    #[test]
    fn get_data_p1_f0_to_f8_are_apdustudio_s_own() {
        let ins = |p1: u8| {
            let f = command(&[0xFF, 0xCA, p1, 0x00, 0x00]);
            let i = find(&f, "INS");
            (i.meaning.clone(), i.reference.to_string())
        };
        assert_eq!(
            ins(0xF0),
            (
                "GET DATA: the ATQA (type A), through a phone (P1 F0: ApduStudio's own, not part \
                 3's)"
                    .to_string(),
                "ApduStudio's phone link, §8.4".to_string()
            )
        );
        for (p1, what) in [
            (0xF1, "the SAK"),
            (0xF2, "the application data"),
            (0xF3, "the protocol information"),
            (0xF4, "the PMm"),
            (0xF5, "the system code"),
            (0xF6, "the DSFID"),
            (0xF7, "the response flags"),
            (0xF8, "the higher-layer response"),
        ] {
            assert!(ins(p1).0.contains(what), "{p1:02X}: {:?}", ins(p1));
        }
        assert_eq!(ins(0xF9), ("GET DATA, P1 0xF9".into(), PCSC3_CMD.into()));
        assert_eq!(ins(0x01).1, PCSC3_CMD);
    }

    /// FF C2's data and its answer are the supplement's BER-TLV data objects, each named; the
    /// frame and the card's answer are shown as they are.
    #[test]
    fn ff_c2_s_data_objects_are_named() {
        // §8.7's example: a frame 02 20 00, a timer of 20 ms.
        let apdu = [
            0xFF, 0xC2, 0x00, 0x01, 0x0C, 0x5F, 0x46, 0x04, 0x20, 0x4E, 0x00, 0x00, 0x95, 0x03,
            0x02, 0x20, 0x00, 0x00,
        ];
        let f = command(&apdu);
        let body = &find(&f, "Body").children;
        let data = find(body, "Data");
        assert_eq!(data.meaning, "12 bytes, read as BER-TLV");
        let timer = find(&data.children, "Timer");
        assert_eq!(timer.at.text(&apdu), "5F 46 04 20 4E 00 00");
        assert_eq!(
            timer.meaning,
            "20 ms allowed for the answer (20,000 µs, the least significant byte first)"
        );
        let frame = find(&data.children, "Transceive");
        assert_eq!(frame.at.text(&apdu), "95 03 02 20 00");
        assert_eq!(
            frame.meaning,
            "3 bytes: the frame sent to the card as it is, its answer awaited"
        );
        assert_eq!(frame.reference, PCSC3_SUP2);
        let answer = [
            0xC0, 0x03, 0x00, 0x90, 0x00, 0x97, 0x05, 0x00, 0x41, 0x50, 0x44, 0x55, 0x90, 0x00,
        ];
        let r = response_to(Some(&apdu), &answer);
        let d = find(&r, "Data");
        assert_eq!(d.meaning, "12 bytes, read as BER-TLV");
        let status = find(&d.children, "Generic error status");
        assert_eq!(status.meaning, "No error");
        assert_eq!(status.at.text(&answer), "C0 03 00 90 00");
        assert_eq!(status.children[1].at.text(&answer), "90 00");
        let card = find(&d.children, "Card's answer");
        assert_eq!(card.at.text(&answer), "97 05 00 41 50 44 55");
        assert_eq!(card.meaning, "5 bytes, as the card sent it");
        // A call that failed with the card there: the transceive object, number 1.
        let r = response_to(Some(&apdu), &[0xC0, 0x03, 0x02, 0x64, 0x01, 0x90, 0x00]);
        let status = find(&find(&r, "Data").children, "Generic error status");
        assert_eq!(
            status.meaning,
            "No answer from the card: its data object number 2"
        );
        assert_eq!(
            status.children[0].meaning,
            "The command's data object number 2, counted from 1"
        );
        // MANAGE SESSION: the start, the version and what the reader answers.
        let manage = [
            0xFF, 0xC2, 0x00, 0x00, 0x07, 0x80, 0x03, 0x01, 0x00, 0x00, 0x81, 0x00, 0x00,
        ];
        let f = command(&manage);
        let data = find(&find(&f, "Body").children, "Data");
        let names: Vec<&str> = data.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Version", "Start transparent session"]);
        let r = response_to(
            Some(&manage),
            &[
                0xC0, 0x03, 0x00, 0x90, 0x00, 0x80, 0x03, 0x01, 0x00, 0x00, 0x90, 0x00,
            ],
        );
        let version = find(&find(&r, "Data").children, "Version");
        assert_eq!(
            version.meaning,
            "The reader's version of the supplement: 1.0"
        );
        // A PC/SC reader's response status and bit framing; an object no one names here.
        let r = response_to(
            Some(&apdu),
            &[
                0xC0, 0x03, 0x00, 0x90, 0x00, 0x92, 0x01, 0x00, 0x96, 0x02, 0x00, 0x00, 0x97, 0x01,
                0x0A, 0x9E, 0x01, 0x00, 0x90, 0x00,
            ],
        );
        let objects = &find(&r, "Data").children;
        let names: Vec<&str> = objects.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Generic error status",
                "Reception bit framing",
                "Response status",
                "Card's answer",
                "Tag 9E"
            ]
        );
        assert_eq!(objects[4].meaning, "1 byte, shown as it is");
        // Data that aren't BER-TLV are bytes.
        let f = command(&[0xFF, 0xC2, 0x00, 0x01, 0x02, 0x95, 0x05]);
        let data = find(&find(&f, "Body").children, "Data");
        assert!(
            data.children.is_empty() && data.meaning == "2 bytes",
            "{data:?}"
        );
    }

    #[test]
    fn the_object_get_data_asked_for_reads_as_ber_tlv() {
        // DF20, of the private class, has no interindustry name: alone, the answer is only bytes.
        let r = [0xDF, 0x20, 0x02, 0x10, 0x8A, 0x90, 0x00];
        assert_eq!(find(&response(&r), "Data").meaning, "5 bytes");
        let f = response_to(Some(&[0x80, 0xCA, 0xDF, 0x20, 0x00]), &r);
        let d = find(&f, "Data");
        assert_eq!(d.meaning, "5 bytes, read as BER-TLV");
        assert_eq!(d.children[0].at, Span::bytes(0, 5));
        // Another tag asked for, or a reader's GET DATA (class FF): not the object asked for.
        let other = response_to(Some(&[0x80, 0xCA, 0xDF, 0x21, 0x00]), &r);
        assert_eq!(find(&other, "Data").meaning, "5 bytes");
        let reader = response_to(Some(&[0xFF, 0xCA, 0xDF, 0x20, 0x00]), &r);
        assert_eq!(find(&reader, "Data").meaning, "5 bytes");
        // A class FF command's status word is the reader's (PC/SC part 3), not the card's.
        let refused = response_to(Some(&[0xFF, 0xB0, 0x00, 0x00, 0x10]), &[0x6A, 0x81]);
        let sw = find(&refused, SW);
        assert_eq!(
            sw.meaning,
            "The reader's, not the card's: the reader carries out a class FF command itself. \
             Function not supported"
        );
        assert_eq!(sw.reference, "PC/SC part 3, §3.2.2.1");
        let card = response_to(Some(&[0x00, 0xB0, 0x00, 0x00, 0x10]), &[0x6A, 0x81]);
        let sw = find(&card, SW);
        assert_eq!(sw.meaning, "Checking error. Function not supported");
        assert_eq!(sw.reference, "ISO/IEC 7816-4 §5.6");
        // A one-byte tag: P1 00.
        let one = [0x9A, 0x01, 0x07, 0x90, 0x00];
        assert_eq!(find(&response(&one), "Data").meaning, "3 bytes");
        let f = response_to(Some(&[0x00, 0xCA, 0x00, 0x9A, 0x00]), &one);
        assert_eq!(find(&f, "Data").meaning, "3 bytes, read as BER-TLV");
    }

    #[test]
    fn status_words_have_a_category_and_a_next_step() {
        let f = response(&[0x6F, 0x10, 0x90, 0x00]);
        assert_eq!(
            find(&f, "Data").meaning,
            "2 bytes",
            "6F 10: a length past the end"
        );
        let f = response(&[0x6F, 0x03, 0x84, 0x01, 0xA0, 0x90, 0x00]);
        let d = find(&f, "Data");
        assert_eq!(d.meaning, "5 bytes, read as BER-TLV");
        assert_eq!(d.children.len(), 1);
        assert!(find(&f, "SW1 SW2").meaning.starts_with("Normal processing"));
        assert_eq!(find(&f, "SW1 SW2").at, Span::bytes(5, 2));
        // The objects are placed in the whole answer.
        assert_eq!(
            d.children[0].children[0]
                .at
                .text(&[0x6F, 0x03, 0x84, 0x01, 0xA0, 0x90, 0x00]),
            "84 01 A0"
        );
        assert!(find(&response(&[0x61, 0x1C]), "SW1 SW2")
            .meaning
            .contains("GET RESPONSE with Le = 1C"));
        assert!(find(&response(&[0x6C, 0x08]), "SW1 SW2")
            .meaning
            .contains("again with Le = 08"));
        assert!(find(&response(&[0x63, 0xC2]), "SW1 SW2")
            .meaning
            .starts_with("Warning: the card's state has changed"));
        assert!(find(&response(&[0x91, 0x00]), "SW1 SW2")
            .meaning
            .contains("proprietary"));
        assert_eq!(response(&[0x90]).len(), 1);
    }

    #[test]
    fn fields_as_text_line_up_in_columns() {
        let mut source = vec![0x3B, 0x01];
        source.extend([0xAA; 10]);
        let mut parent = field(at(0, 1), "TS", "Direct convention", "ISO/IEC 7816-3 §8.1");
        parent.children = vec![field(at(1, 1), "Bit", "One", "")];
        let long = field(at(2, 10), "Data", "Ten bytes", "Ref");
        let text = to_text(&[parent, long], &source);
        let lines: Vec<&str> = text.lines().collect();
        // The bytes column is 8 bytes wide; longer bytes are on a line of their own, and the
        // names keep their column.
        assert_eq!(
            lines.first().copied(),
            Some("3B                       TS     Direct convention  [ISO/IEC 7816-3 §8.1]")
        );
        assert_eq!(
            lines.get(1).copied(),
            Some("01                         Bit  One")
        );
        assert_eq!(lines.get(2).copied(), Some(["AA"; 10].join(" ").as_str()));
        assert_eq!(
            lines.get(3).copied(),
            Some(format!("{}  Data   Ten bytes  [Ref]", " ".repeat(23)).as_str())
        );
        assert_eq!(lines.len(), 4);
        assert_eq!(to_text(&[], &[]), "");
    }

    #[test]
    fn bit_fields_say_their_bits_and_their_value() {
        // 0xA5 0x3C: 1010 0101 0011 1100.
        let source = [0xA5, 0x3C];
        let f = Span::Bits { first: 4, len: 6 };
        assert_eq!(f.text(&source), "bits 4 to 9");
        assert_eq!(f.slice(&source), &source[..]);
        assert_eq!(
            f.bits(&source),
            Some(("0101 00".to_string(), Some(0b010100)))
        );
        let one = Span::Bits { first: 15, len: 1 };
        assert_eq!(one.text(&source), "bit 15");
        assert_eq!(one.bits(&source), Some(("0".to_string(), Some(0))));
        assert_eq!(one.slice(&source), &[0x3C]);
        // Placed in bytes that start 3 bytes earlier: 24 bits further.
        assert_eq!(f.shifted(3), Span::Bits { first: 28, len: 6 });
        // Past the end: no bits, and the bytes as far as they go.
        assert_eq!(Span::Bits { first: 12, len: 8 }.bits(&source), None);
        assert_eq!(Span::bytes(1, 5).slice(&source), &[0x3C]);
        assert_eq!(Span::None.text(&source), "");
    }

    #[test]
    fn a_problem_that_the_meaning_does_not_say_is_added_to_it() {
        let mut f = field(at(0, 1), "X", "Ten", "");
        f.problem = Some("must be below 8".into());
        assert_eq!(to_text(&[f], &[0x0A]), "0A  X  Ten (must be below 8)\n");
    }
}
