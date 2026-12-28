// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Which commands an agent sends without the person's approval: those that only read. The
//! reading commands of ISO/IEC 7816-4 in the interindustry class, PC/SC's in class FF, and
//! those the libraries declare in their `apdustudio.json`:
//!
//! ```json
//! { "reading": [ { "command": "84 B2", "name": "READ RECORD (class 84)" } ] }
//! ```
//!
//! `command` is the header's first bytes, CLA and INS, then P1 and P2 if they matter; `?`
//! stands for any hex digit of CLA, P1 or P2, never of INS. A declaration can't cover the
//! interindustry classes or class FF: ISO/IEC 7816-4 and PC/SC say which of their commands
//! read.
//!
//! An agent may write a library's declarations, so they go without asking only once the person
//! trusts them in the window: the settings keep the patterns trusted (`trusted_reading`).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::iso;
use crate::scenario::{hex_spaced, Target};

/// The file a library declares its reading commands in.
pub const FILE_NAME: &str = "apdustudio.json";

/// The instructions that read, in the interindustry class: SELECT, READ BINARY, READ RECORD,
/// GET DATA, GET CHALLENGE, GET RESPONSE.
const READING: &[u8] = &[0xA4, 0xB0, 0xB1, 0xB2, 0xB3, 0xCA, 0xCB, 0x84, 0xC0];

/// PC/SC part 3's reading commands to the reader (class FF): GET DATA (the UID, the ATS) and
/// READ BINARY (a memory card's blocks).
const PCSC_READING: &[u8] = &[0xCA, 0xB0];

/// A command a library declares as reading.
#[derive(Clone, Debug, PartialEq)]
pub struct Declared {
    /// The header's first bytes: (mask, value) each.
    pattern: Vec<(u8, u8)>,
    pub name: String,
    /// The file that declares it.
    pub file: PathBuf,
    /// Whether the person trusts it: it goes without asking only then.
    pub trusted: bool,
}

impl Declared {
    /// The pattern as the settings keep it: "8? B2 ?? 04".
    pub fn text(&self) -> String {
        let digit = |mask: u8, value: u8| {
            if mask == 0 {
                '?'
            } else {
                char::from_digit(u32::from(value), 16)
                    .unwrap_or('?')
                    .to_ascii_uppercase()
            }
        };
        self.pattern
            .iter()
            .map(|(m, v)| {
                let mut b = String::new();
                b.push(digit(m >> 4, v >> 4));
                b.push(digit(m & 0xF, v & 0xF));
                b
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn matches(&self, apdu: &[u8]) -> bool {
        self.pattern.len() <= apdu.len()
            && self
                .pattern
                .iter()
                .zip(apdu)
                .all(|((mask, value), b)| b & mask == *value)
    }
}

/// The commands that go without asking.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guard {
    pub declared: Vec<Declared>,
    /// Those the person allows on the command line (`mcp --allow`), whatever they do.
    pub allowed: Vec<Declared>,
    /// What can't be read in the libraries' declarations: a file and why.
    pub problems: Vec<String>,
}

/// Whether `cla` is an interindustry class (ISO/IEC 7816-4, 5.4.1): 0x00 to 0x1F (the first
/// values: chaining, secure messaging, channels 0 to 3) and 0x40 to 0x7F (the further ones).
pub fn interindustry(cla: u8) -> bool {
    cla < 0x20 || (0x40..0x80).contains(&cla)
}

/// PC/SC part 3's commands to the reader (class FF), by their instruction: part 3's own, its
/// amendment 1's and its supplemental document for contactless ICCs' (`FF C2`, by P2). A name
/// only: what reads is `PCSC_READING`.
fn pcsc_name(ins: u8, p2: Option<u8>) -> Option<&'static str> {
    Some(match (ins, p2) {
        (0xCA, _) => "GET DATA",
        (0xB0, _) => "READ BINARY",
        (0xD6, _) => "UPDATE BINARY",
        (0x82, _) => "LOAD KEYS",
        (0x86, _) => "GENERAL AUTHENTICATE",
        (0x88, _) => "AUTHENTICATE",
        (0x20, _) => "VERIFY",
        (0xC2, Some(0x00)) => "MANAGE SESSION",
        (0xC2, Some(0x01)) => "TRANSPARENT EXCHANGE",
        (0xC2, Some(0x02)) => "SWITCH PROTOCOL",
        (0xC2, Some(0x03)) => "INCREMENT / DECREMENT VALUE",
        _ => return None,
    })
}

/// A card command's name alone, for a phone's screen: "VERIFY", "PC/SC UPDATE BINARY", "PC/SC
/// TRANSPARENT EXCHANGE"; None when neither ISO/IEC 7816-4 nor PC/SC part 3 names it.
pub fn short_name(apdu: &[u8]) -> Option<String> {
    match apdu {
        [0xFF, 0xC2, _, p2, ..] => pcsc_name(0xC2, Some(*p2)).map(|n| format!("PC/SC {n}")),
        [0xFF, 0x70, ..] => Some("A reader maker's command".into()),
        [0xFF, ins, ..] => pcsc_name(*ins, None).map(|n| format!("PC/SC {n}")),
        [cla, ins, ..] if interindustry(*cla) => iso::instruction_name(*cla, *ins).map(Into::into),
        _ => None,
    }
}

/// A command's name for a message, as its refusal and the agent's words give it: its kind
/// (`kind`), and for a transparent exchange the frame it sends the card as it is, whatever the
/// frame does, shortened: "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with the frame 02 20 00".
/// The window's approval shows every frame whole (`frames`).
pub fn name(target: Target, apdu: &[u8]) -> String {
    let kind = kind(target, apdu);
    let short = |f: &[u8]| match f.len() {
        n if n > FRAME_SHOWN => format!("{} … ({n} bytes)", hex_spaced(&f[..FRAME_SHOWN])),
        _ => hex_spaced(f),
    };
    match frames(target, apdu).as_ref().map(|f| &f.frames[..]) {
        Some([f]) => format!("{kind} with the frame {}", short(f)),
        Some([f, more @ ..]) => {
            format!(
                "{kind} with {} frames, the first {}",
                more.len() + 1,
                short(f)
            )
        }
        _ => kind,
    }
}

/// A command's name, as `name` gives it, with the control code a command to the reader was
/// given (`code`): a code of the agent's choice says the code, and who chose it, since it isn't
/// necessarily the reader's escape code.
pub fn name_with_code(target: Target, apdu: &[u8], code: Option<u32>) -> String {
    match (target, code) {
        (Target::Reader, Some(code)) => chosen_code(code),
        _ => name(target, apdu),
    }
}

/// A command to the reader with a control code of the agent's choice, as the approval and the
/// refusals name it.
pub fn chosen_code(code: u32) -> String {
    format!("a command to the reader with the control code {code:#010X} (chosen by the agent)")
}

/// The most bytes of a frame a name shows.
const FRAME_SHOWN: usize = 12;

/// What a transparent exchange (`FF C2 xx 01`, PC/SC part 3's supplement for contactless ICCs)
/// would send the card, read from its data as BER-TLV: shown, never judged, since what a frame
/// does is its card family's.
#[derive(Debug, PartialEq, Eq)]
pub struct Frames<'a> {
    /// The value of each transceive data object (`95`), in order: a reader's firmware may send
    /// more than the first, though a phone refuses them all then (phone link §8.7).
    pub frames: Vec<&'a [u8]>,
    /// The command's data.
    pub data: &'a [u8],
    /// Whether the data read whole as BER-TLV objects, with `00` or `FF` between them as
    /// ISO/IEC 7816-4 allows: when they don't, a reader may still send something of them.
    pub whole: bool,
}

/// The frames of a transparent exchange, whatever its P1 (`Frames`): None for another command,
/// or one whose form doesn't read.
pub fn frames(target: Target, apdu: &[u8]) -> Option<Frames<'_>> {
    if target != Target::Card || !matches!(apdu, [0xFF, 0xC2, _, 0x01, ..]) {
        return None;
    }
    let data = iso::parse_command(apdu)?.data;
    let mut rest = data;
    let mut frames = Vec::new();
    loop {
        while let [0x00 | 0xFF, tail @ ..] = rest {
            rest = tail;
        }
        if rest.is_empty() {
            return Some(Frames {
                frames,
                data,
                whole: true,
            });
        }
        let Some((tag, value, tail)) = ber_object(rest) else {
            return Some(Frames {
                frames,
                data,
                whole: false,
            });
        };
        if tag == 0x95 {
            frames.push(value);
        }
        rest = tail;
    }
}

/// One BER-TLV object: its tag, its value, what follows. Its length in any of BER's definite
/// forms, a longer one than needed included, as a phone reads it (phone link §8.7): no form of
/// it keeps a frame out of the person's sight.
fn ber_object(b: &[u8]) -> Option<(u32, &[u8], &[u8])> {
    let mut n = 1;
    if b.first()? & 0x1F == 0x1F {
        loop {
            let t = *b.get(n)?;
            n += 1;
            if t & 0x80 == 0 {
                break;
            }
            if n >= 4 {
                return None;
            }
        }
    }
    let tag = b[..n].iter().fold(0u32, |a, x| (a << 8) | u32::from(*x));
    let l = *b.get(n)?;
    n += 1;
    let len = match l {
        0x00..=0x7F => usize::from(l),
        // Indefinite, or reserved.
        0x80 | 0xFF => return None,
        _ => {
            let k = usize::from(l & 0x7F);
            let bytes = b.get(n..n.checked_add(k)?)?;
            n += k;
            bytes.iter().try_fold(0usize, |a, x| {
                a.checked_mul(256)?.checked_add(usize::from(*x))
            })?
        }
    };
    let value = b.get(n..n.checked_add(len)?)?;
    Some((tag, value, &b[n + len..]))
}

/// A command's kind for a person: "VERIFY (00 20)", "PC/SC UPDATE BINARY (FF D6)", "PC/SC
/// TRANSPARENT EXCHANGE (FF C2 00 01)", "a command 80 60", "a CCID escape command".
pub fn kind(target: Target, apdu: &[u8]) -> String {
    if target == Target::Reader {
        return "a CCID escape command".into();
    }
    match apdu {
        // The supplemental document's commands share their instruction: P1 and P2 say which.
        [0xFF, 0xC2, p1, p2, ..] => match pcsc_name(0xC2, Some(*p2)) {
            Some(n) => format!("PC/SC {n} (FF C2 {p1:02X} {p2:02X})"),
            None => format!("a command FF C2 {p1:02X} {p2:02X}"),
        },
        // Amendment 1's: a reader maker's own, named by its USB vendor ID.
        [0xFF, 0x70, p1, p2, ..] => {
            format!("a reader maker's command, USB vendor ID {p1:02X}{p2:02X} (FF 70)")
        }
        [0xFF, ins, ..] => match pcsc_name(*ins, None) {
            Some(n) => format!("PC/SC {n} (FF {ins:02X})"),
            None => format!("a command FF {ins:02X}"),
        },
        [cla, ins, ..] => match iso::instruction_name(*cla, *ins) {
            Some(n) if interindustry(*cla) => format!("{n} ({cla:02X} {ins:02X})"),
            _ => format!("a command {cla:02X} {ins:02X}"),
        },
        _ => "a command too short to read".into(),
    }
}

impl Guard {
    /// The declarations of the libraries in `libs`: each folder's `apdustudio.json`, and
    /// those of the folders inside it (a library such as `mycards/`), but `out/`, where scripts
    /// write. Those whose pattern is in `trusted` are trusted.
    pub fn load(libs: &[PathBuf], trusted: &[String]) -> Guard {
        let mut g = Guard::default();
        for lib in libs {
            let mut files = vec![lib.join(FILE_NAME)];
            if let Ok(dir) = std::fs::read_dir(lib) {
                let mut subs: Vec<PathBuf> = dir
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "out"))
                    .map(|p| p.join(FILE_NAME))
                    .collect();
                subs.sort();
                files.extend(subs);
            }
            for f in files.into_iter().filter(|f| f.is_file()) {
                match read(&f) {
                    Ok(d) => g.declared.extend(d.into_iter().map(|mut d| {
                        d.trusted = trusted.contains(&d.text());
                        d
                    })),
                    Err(e) => g.problems.push(format!("{}: {e}", f.display())),
                }
            }
        }
        g
    }

    /// Some(its name) when the command goes without asking: it only reads, or `--allow` lets it
    /// go.
    pub fn reading(&self, target: Target, apdu: &[u8]) -> Option<String> {
        self.judge(target, apdu, true)
    }

    /// Whether the command only reads: by ISO/IEC 7816-4 or PC/SC, or by a library's
    /// declaration the person trusted; not what `--allow` lets go besides.
    pub fn reads(&self, target: Target, apdu: &[u8]) -> bool {
        self.judge(target, apdu, false).is_some()
    }

    fn judge(&self, target: Target, apdu: &[u8], allowed: bool) -> Option<String> {
        if target != Target::Card || apdu.len() < 4 {
            return None;
        }
        let (cla, ins) = (apdu[0], apdu[1]);
        if interindustry(cla) && READING.contains(&ins) {
            return Some(name(target, apdu));
        }
        if cla == 0xFF && PCSC_READING.contains(&ins) {
            return Some(name(target, apdu));
        }
        let allowed: &[Declared] = if allowed { &self.allowed } else { &[] };
        self.declared
            .iter()
            .chain(allowed)
            .find(|d| d.trusted && d.matches(apdu))
            .map(|d| d.name.clone())
    }

    /// Lets the commands of `patterns` go too (`mcp --allow`): checked by `allowed_pattern`.
    pub fn allow(&mut self, patterns: &[String]) {
        self.allowed.extend(patterns.iter().filter_map(|p| {
            let pattern = shape(p).ok()?;
            let mut d = Declared {
                pattern,
                name: String::new(),
                file: PathBuf::new(),
                trusted: true,
            };
            d.name = format!("{} (allowed by --allow)", d.text());
            Some(d)
        }));
    }

    /// The declaration the person hasn't trusted yet that covers a command which doesn't
    /// otherwise read.
    pub fn untrusted(&self, target: Target, apdu: &[u8]) -> Option<&Declared> {
        if target != Target::Card || self.reading(target, apdu).is_some() {
            return None;
        }
        self.declared.iter().find(|d| !d.trusted && d.matches(apdu))
    }
}

/// A library's declarations.
fn read(file: &Path) -> Result<Vec<Declared>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}"))?;
    let Some(list) = v.get("reading") else {
        return Ok(Vec::new());
    };
    let Some(list) = list.as_array() else {
        return Err("\"reading\" must be a list".into());
    };
    let lib = file
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    list.iter()
        .enumerate()
        .map(|(i, e)| {
            let at = |why: &str| format!("reading[{i}]: {why}");
            let Some(command) = e["command"].as_str() else {
                return Err(at("\"command\" is missing"));
            };
            let pattern = pattern(command).map_err(|w| at(&w))?;
            let name = match e["name"].as_str() {
                Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                _ => format!("{} (declared by {lib})", command.trim()),
            };
            Ok(Declared {
                pattern,
                name,
                file: file.to_path_buf(),
                trusted: false,
            })
        })
        .collect()
}

/// A pattern of `mcp --allow`: as a library's, of any class.
pub fn allowed_pattern(text: &str) -> Result<(), String> {
    shape(text).map(|_| ())
}

/// A library's pattern: not of the classes whose reading commands are known.
fn pattern(text: &str) -> Result<Vec<(u8, u8)>, String> {
    let out = shape(text)?;
    let (mask, value) = out[0];
    if (0..=255u8).any(|cla| cla & mask == value && (interindustry(cla) || cla == 0xFF)) {
        return Err(format!(
            "\"{text}\": a library can't declare a command of the interindustry classes (00 to \
             1F, 40 to 7F) or of class FF: ISO/IEC 7816-4 and PC/SC say which of theirs read"
        ));
    }
    Ok(out)
}

/// "84 B2" or "8? B2 ?? 04": two to four bytes, `?` for any hex digit but in INS.
fn shape(text: &str) -> Result<Vec<(u8, u8)>, String> {
    let digits: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !digits.len().is_multiple_of(2) || !(4..=8).contains(&digits.len()) {
        return Err(format!(
            "\"{text}\": give two to four bytes, CLA and INS, then P1 and P2 if they matter"
        ));
    }
    let mut out = Vec::new();
    for (i, pair) in digits.chunks(2).enumerate() {
        let (mut mask, mut value) = (0u8, 0u8);
        for (j, c) in pair.iter().enumerate() {
            let shift = if j == 0 { 4 } else { 0 };
            if *c == '?' {
                if i == 1 {
                    return Err(format!("\"{text}\": INS must be given, without ?"));
                }
                continue;
            }
            let d = c
                .to_digit(16)
                .ok_or_else(|| format!("\"{text}\": {c} isn't a hex digit"))?;
            mask |= 0xF << shift;
            value |= (d as u8) << shift;
        }
        out.push((mask, value));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(hex: &str) -> Vec<u8> {
        crate::scenario::parse_hex(hex).ok().unwrap()
    }

    #[test]
    fn the_interindustry_reading_commands_go() {
        let g = Guard::default();
        let reads = |h: &str| g.reading(Target::Card, &cmd(h));
        assert_eq!(
            reads("00 A4 04 00 06 F04150445501 00").as_deref(),
            Some("SELECT (00 A4)")
        );
        assert!(reads("00 B2 01 0C 00").is_some());
        assert!(reads("00 CA DF 21 00").is_some());
        assert!(reads("00 84 00 00 08").is_some());
        assert!(reads("00 C0 00 00 1A").is_some());
        // Secure messaging and a further channel: still the interindustry class.
        assert!(reads("0C B0 00 00 10").is_some());
        assert!(reads("41 B0 00 00 10").is_some());
        assert_eq!(
            reads("FF CA 00 00 00").as_deref(),
            Some("PC/SC GET DATA (FF CA)")
        );
        // Writing, verifying, authenticating, a proprietary class, PC/SC's LOAD KEYS.
        for h in [
            "00 D6 00 00 01 FF",
            "00 20 00 80 08 3132333435363738",
            "00 88 00 00 08 0102030405060708",
            "80 CA DF 21 00",
            "84 B2 01 04 10",
            "FF 82 00 00 06 010203040506",
            "00 A4",
        ] {
            assert_eq!(reads(h), None, "{h}");
        }
        assert_eq!(g.reading(Target::Reader, &cmd("00 B0 00 00 10")), None);
        assert_eq!(
            name(Target::Card, &cmd("00 20 00 80 08 3132333435363738")),
            "VERIFY (00 20)"
        );
        assert_eq!(
            name(Target::Card, &cmd("80 60 00 00 08")),
            "a command 80 60"
        );
        assert_eq!(name(Target::Reader, &[1, 2]), "a CCID escape command");
        // Class FF: PC/SC part 3's commands to the reader, by their names.
        assert_eq!(
            name(Target::Card, &cmd("FF D6 00 04 04 01020304")),
            "PC/SC UPDATE BINARY (FF D6)"
        );
        assert_eq!(
            name(Target::Card, &cmd("FF 82 00 00 06 010203040506")),
            "PC/SC LOAD KEYS (FF 82)"
        );
        // Part 3's VERIFY and obsolete AUTHENTICATE, the supplemental document's commands by
        // P2, a reader maker's: names, which change nothing of what reads.
        for (apdu, named) in [
            ("FF 20 00 00 02 1234", "PC/SC VERIFY (FF 20)"),
            ("FF 88 00 04", "PC/SC AUTHENTICATE (FF 88)"),
            ("FF C2 00 00 02 8100", "PC/SC MANAGE SESSION (FF C2 00 00)"),
            (
                "FF C2 00 01 03 950130",
                "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with the frame 30",
            ),
            ("FF C2 00 02 00", "PC/SC SWITCH PROTOCOL (FF C2 00 02)"),
            (
                "FF C2 00 03 00",
                "PC/SC INCREMENT / DECREMENT VALUE (FF C2 00 03)",
            ),
            ("FF C2 00 09 00", "a command FF C2 00 09"),
            (
                "FF 70 07 2F 00",
                "a reader maker's command, USB vendor ID 072F (FF 70)",
            ),
            ("FF 12 00 00", "a command FF 12"),
        ] {
            assert_eq!(name(Target::Card, &cmd(apdu)), named);
            assert!(
                Guard::default().reading(Target::Card, &cmd(apdu)).is_none(),
                "{apdu}"
            );
        }
    }

    /// A transparent exchange's name gives the frame that goes to the card as it is, the first
    /// 12 bytes of a long one; its kind, what the session may allow, doesn't.
    #[test]
    fn a_transparent_exchange_is_named_with_its_frame() {
        // §8.7's example: a timer, then the frame.
        let apdu = cmd("FF C2 00 01 0C 5F46 04 204E0000 95 03 022000 00");
        assert_eq!(
            name(Target::Card, &apdu),
            "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with the frame 02 20 00"
        );
        assert_eq!(
            kind(Target::Card, &apdu),
            "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01)"
        );
        let mut long = cmd("FF C2 00 01 16 95 14");
        long.extend(1..=20u8);
        assert_eq!(
            name(Target::Card, &long),
            "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with the frame 01 02 03 04 05 06 07 08 09 \
             0A 0B 0C … (20 bytes)"
        );
        // No frame to name: data that aren't BER-TLV, no transceive object, another command.
        for h in [
            "FF C2 00 01 02 9505",
            "FF C2 00 01 07 5F46 04 204E0000",
            "FF C2 00 00 02 8100",
        ] {
            assert_eq!(
                name(Target::Card, &cmd(h)),
                kind(Target::Card, &cmd(h)),
                "{h}"
            );
        }
    }

    /// Every frame a transparent exchange would send, whatever its P1, a second one after a
    /// timer too; a length in a longer form than needed, as a phone takes it; padding between
    /// objects, as ISO/IEC 7816-4 allows; and whether the data read whole.
    #[test]
    fn every_frame_of_a_transparent_exchange_is_found() {
        let read: &[u8] = &[0x02, 0x20, 0x00];
        let write: &[u8] = &[0x02, 0x21, 0x01, 0xA1, 0x23, 0x45, 0x67];
        let frames = |h: &str| {
            let apdu = cmd(h);
            frames(Target::Card, &apdu).map(|f| {
                let all: Vec<Vec<u8>> = f.frames.iter().map(|f| f.to_vec()).collect();
                (all, f.whole)
            })
        };
        for (h, want, whole) in [
            ("FF C2 00 01 05 95 03 022000", vec![read], true),
            (
                "FF C2 00 01 15 95 03 022000 5F46 04 204E0000 95 07 022101A1234567 00",
                vec![read, write],
                true,
            ),
            ("FF C2 01 01 05 95 03 022000", vec![read], true),
            ("FF C2 00 01 06 95 81 03 022000", vec![read], true),
            ("FF C2 00 01 09 95 84 00000003 022000", vec![read], true),
            (
                "FF C2 00 01 0D 95 88 0000000000000003 022000",
                vec![read],
                true,
            ),
            ("FF C2 00 01 07 00 95 03 022000 FF", vec![read], true),
            // Bytes that don't read as an object after the frame, or before any.
            ("FF C2 00 01 07 95 03 022000 9F 7F", vec![read], false),
            ("FF C2 00 01 02 9505", vec![], false),
        ] {
            let want: Vec<Vec<u8>> = want.into_iter().map(<[u8]>::to_vec).collect();
            assert_eq!(frames(h), Some((want, whole)), "{h}");
        }
        assert_eq!(
            name(
                Target::Card,
                &cmd("FF C2 00 01 15 95 03 022000 5F46 04 204E0000 95 07 022101A1234567 00")
            ),
            "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with 2 frames, the first 02 20 00"
        );
        // Not a transparent exchange, or a form that doesn't read.
        for h in ["FF C2 00 00 02 8100", "FF B0 00 00 04", "FF C2 00 01 05 95"] {
            assert_eq!(frames(h), None, "{h}");
        }
    }

    /// A phone's screen shows a command's name alone (phone link §9.5).
    #[test]
    fn a_phone_s_screen_shows_the_name_alone() {
        for (apdu, named) in [
            ("00 20 00 81 02 1234", Some("VERIFY")),
            ("FF D6 00 04 04 01020304", Some("PC/SC UPDATE BINARY")),
            ("FF C2 00 01 03 950130", Some("PC/SC TRANSPARENT EXCHANGE")),
            ("FF 70 07 2F 00", Some("A reader maker's command")),
            ("FF C2 00 09 00", None),
            ("80 60 00 00", None),
        ] {
            assert_eq!(short_name(&cmd(apdu)).as_deref(), named, "{apdu}");
        }
    }

    /// The whole table: every class and instruction, decided as the module says. A change to
    /// a bound (`cla < 0x20`) or to the list of reading instructions fails here.
    #[test]
    fn the_filter_decides_every_class_and_instruction() {
        let g = Guard::default();
        let expected_classes: Vec<u8> = (0x00..=0x1F).chain(0x40..=0x7F).collect();
        let classes: Vec<u8> = (0..=255u8).filter(|c| interindustry(*c)).collect();
        assert_eq!(classes, expected_classes);
        for cla in 0..=255u8 {
            for ins in 0..=255u8 {
                let reads = g.reading(Target::Card, &[cla, ins, 0, 0]).is_some();
                let expected = match cla {
                    0x00..=0x1F | 0x40..=0x7F => matches!(
                        ins,
                        0xA4 | 0xB0 | 0xB1 | 0xB2 | 0xB3 | 0xCA | 0xCB | 0x84 | 0xC0
                    ),
                    0xFF => matches!(ins, 0xCA | 0xB0),
                    _ => false,
                };
                assert_eq!(reads, expected, "{cla:02X} {ins:02X}");
            }
        }
        // Chaining (10), secure messaging (0C), the last interindustry classes (1F, 7F), the
        // first proprietary ones (20, 3F, 80), odd INS (data in BER-TLV).
        for h in [
            "10 B0 00 00",
            "0C B1 00 00",
            "1F CB 00 00",
            "7F B3 00 00",
            "40 C0 00 00",
        ] {
            assert!(g.reading(Target::Card, &cmd(h)).is_some(), "{h}");
        }
        for h in [
            "20 B0 00 00",
            "3F B0 00 00",
            "80 B0 00 00",
            "FF D6 00 00",
            "FF 00 00 00",
        ] {
            assert_eq!(g.reading(Target::Card, &cmd(h)), None, "{h}");
        }
        // Too short to be a command: 0 to 3 bytes; 4 is a whole header (case 1).
        for n in 0..4 {
            assert_eq!(
                g.reading(Target::Card, &[0x00, 0xB0, 0x00][..n]),
                None,
                "{n}"
            );
        }
        assert!(g.reading(Target::Card, &[0x00, 0xB0, 0x00, 0x00]).is_some());
        // To the reader, nothing reads: a CCID escape command is the reader's own.
        for cla in [0x00, 0xFF] {
            assert_eq!(g.reading(Target::Reader, &[cla, 0xB0, 0, 0]), None);
        }
    }

    /// A library's pattern can't reach a class whose reading commands are known: with `?`,
    /// none of the classes it covers may be interindustry or FF.
    #[test]
    fn a_library_can_t_declare_a_known_class() {
        for p in [
            "00 B2", "1F B2", "40 B2", "7F B2", "FF B2", "?? B2", "0? B2", "?F B2", "7? B2",
        ] {
            assert!(pattern(p).is_err(), "{p}");
        }
        for p in [
            "80 B2",
            "84 B2",
            "8? B2",
            "A? B2 ?? 04",
            "20 B2",
            "3F B2",
            "E? 50",
        ] {
            assert!(pattern(p).is_ok(), "{p}");
        }
    }

    #[test]
    fn libraries_declare_their_reading_commands() {
        let dir = std::env::temp_dir().join(format!("apdustudio-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("mycards")).unwrap();
        std::fs::create_dir_all(dir.join("broken")).unwrap();
        std::fs::write(
            dir.join("mycards").join(FILE_NAME),
            r#"{ "reading": [
                { "command": "84 B2", "name": "READ RECORD (class 84)" },
                { "command": "8? CA 01 ??" }
            ] }"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("broken").join(FILE_NAME),
            r#"{ "reading": [ { "command": "84 ?? 00 00" } ] }"#,
        )
        .unwrap();
        // An agent's eval writes out/: what it puts there declares nothing.
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(
            dir.join("out").join(FILE_NAME),
            r#"{ "reading": [ { "command": "84 D6" } ] }"#,
        )
        .unwrap();
        // Nothing trusted yet: nothing goes, but what is declared is known.
        let g = Guard::load(std::slice::from_ref(&dir), &[]);
        assert_eq!(g.declared.len(), 2);
        assert_eq!(g.reading(Target::Card, &cmd("84 B2 01 04 10")), None);
        let d = g.untrusted(Target::Card, &cmd("84 B2 01 04 10")).unwrap();
        assert_eq!(d.text(), "84 B2");
        assert_eq!(d.file, dir.join("mycards").join(FILE_NAME));
        assert_eq!(g.declared[1].text(), "8? CA 01 ??");
        assert!(g
            .untrusted(Target::Card, &cmd("84 D6 00 00 01 00"))
            .is_none());
        assert!(g.untrusted(Target::Card, &cmd("00 B0 00 00 10")).is_none());
        let g = Guard::load(
            std::slice::from_ref(&dir),
            &["84 B2".to_string(), "8? CA 01 ??".to_string()],
        );
        assert_eq!(g.declared.len(), 2);
        assert_eq!(g.problems.len(), 1, "{:?}", g.problems);
        assert!(
            g.problems[0].contains("INS must be given"),
            "{:?}",
            g.problems
        );
        let reads = |h: &str| g.reading(Target::Card, &cmd(h));
        assert_eq!(
            reads("84 B2 01 04 10").as_deref(),
            Some("READ RECORD (class 84)")
        );
        assert_eq!(
            reads("80 CA 01 5F 00").as_deref(),
            Some("8? CA 01 ?? (declared by mycards)")
        );
        assert_eq!(reads("80 CA 02 5F 00"), None);
        assert_eq!(reads("84 DC 01 04 10"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patterns_say_what_is_wrong() {
        assert!(pattern("84").unwrap_err().contains("two to four bytes"));
        assert!(pattern("84 B2 00 00 00")
            .unwrap_err()
            .contains("two to four bytes"));
        assert!(pattern("8G B2")
            .unwrap_err()
            .contains("G isn't a hex digit"));
        assert!(pattern("84 B?").unwrap_err().contains("INS must be given"));
        assert_eq!(pattern("8?B2").unwrap(), vec![(0xF0, 0x80), (0xFF, 0xB2)]);
        // ISO/IEC 7816-4 and PC/SC say what their commands do: VERIFY can't be declared, nor
        // UPDATE BINARY in any class, nor PC/SC's LOAD KEYS.
        for h in [
            "00 20", "0C 20", "4? 20", "?? D6", "F? 82", "FF 82", "?F 20",
        ] {
            assert!(
                pattern(h).unwrap_err().contains("interindustry classes"),
                "{h}"
            );
        }
        assert!(pattern("8? 20").is_ok());
        assert!(pattern("E? 20").is_ok());
    }
}
