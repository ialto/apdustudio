// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Which commands an agent sends without the person's approval: those that only read. The
//! reading commands of ISO/IEC 7816-4 in the interindustry class, PC/SC's in class FF, and
//! those the libraries declare in their `apdustudio.json`:
//!
//! ```json
//! { "reading": [ { "command": "94 B2", "name": "READ RECORD (Calypso, revision 1)" } ] }
//! ```
//!
//! `command` is the header's first bytes, CLA and INS, then P1 and P2 if they matter; `?`
//! stands for any hex digit of CLA, P1 or P2, never of INS.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::iso;
use crate::scenario::Target;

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
}

impl Declared {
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
    /// What can't be read in the libraries' declarations: a file and why.
    pub problems: Vec<String>,
}

/// Whether `cla` is an interindustry class (ISO/IEC 7816-4, 5.4.1): 0x00 to 0x1F (the first
/// values: chaining, secure messaging, channels 0 to 3) and 0x40 to 0x7F (the further ones).
pub fn interindustry(cla: u8) -> bool {
    cla < 0x20 || (0x40..0x80).contains(&cla)
}

/// A command's name for a person: "VERIFY (00 20)", "a command 80 50", "a CCID escape
/// command".
pub fn name(target: Target, apdu: &[u8]) -> String {
    if target == Target::Reader {
        return "a CCID escape command".into();
    }
    match apdu {
        [cla, ins, ..] => match iso::instruction_name(*cla, *ins) {
            Some(n) if interindustry(*cla) => format!("{n} ({cla:02X} {ins:02X})"),
            _ => format!("a command {cla:02X} {ins:02X}"),
        },
        _ => "a command too short to read".into(),
    }
}

impl Guard {
    /// The declarations of the libraries in `libs`: each folder's `apdustudio.json`, and
    /// those of the folders inside it (a library such as `calypso/`).
    pub fn load(libs: &[PathBuf]) -> Guard {
        let mut g = Guard::default();
        for lib in libs {
            let mut files = vec![lib.join(FILE_NAME)];
            if let Ok(dir) = std::fs::read_dir(lib) {
                let mut subs: Vec<PathBuf> = dir
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .map(|p| p.join(FILE_NAME))
                    .collect();
                subs.sort();
                files.extend(subs);
            }
            for f in files.into_iter().filter(|f| f.is_file()) {
                match read(&f) {
                    Ok(d) => g.declared.extend(d),
                    Err(e) => g.problems.push(format!("{}: {e}", f.display())),
                }
            }
        }
        g
    }

    /// Some(its name) when the command only reads.
    pub fn reading(&self, target: Target, apdu: &[u8]) -> Option<String> {
        if target != Target::Card || apdu.len() < 4 {
            return None;
        }
        let (cla, ins) = (apdu[0], apdu[1]);
        if interindustry(cla) && READING.contains(&ins) {
            return Some(name(target, apdu));
        }
        if cla == 0xFF && PCSC_READING.contains(&ins) {
            return Some(format!(
                "PC/SC {} (FF {ins:02X})",
                if ins == 0xCA {
                    "GET DATA"
                } else {
                    "READ BINARY"
                }
            ));
        }
        self.declared
            .iter()
            .find(|d| d.matches(apdu))
            .map(|d| d.name.clone())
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
            })
        })
        .collect()
}

/// "94 B2" or "9? B2 ?? 04": two to four bytes, `?` for any hex digit but in INS.
fn pattern(text: &str) -> Result<Vec<(u8, u8)>, String> {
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
            reads("00 A4 04 00 07 A0000000041010 00").as_deref(),
            Some("SELECT (00 A4)")
        );
        assert!(reads("00 B2 01 0C 00").is_some());
        assert!(reads("00 CA 9F 17 00").is_some());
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
            "80 CA 9F 7F 00",
            "94 B2 01 04 1D",
            "FF 82 00 00 06 FFFFFFFFFFFF",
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
            name(Target::Card, &cmd("80 50 00 00 08")),
            "a command 80 50"
        );
        assert_eq!(name(Target::Reader, &[1, 2]), "a CCID escape command");
    }

    #[test]
    fn libraries_declare_their_reading_commands() {
        let dir = std::env::temp_dir().join(format!("apdustudio-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("calypso")).unwrap();
        std::fs::create_dir_all(dir.join("broken")).unwrap();
        std::fs::write(
            dir.join("calypso").join(FILE_NAME),
            r#"{ "reading": [
                { "command": "94 B2", "name": "READ RECORD (Calypso, revision 1)" },
                { "command": "9? CA 01 ??" }
            ] }"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("broken").join(FILE_NAME),
            r#"{ "reading": [ { "command": "94 ?? 00 00" } ] }"#,
        )
        .unwrap();
        let g = Guard::load(std::slice::from_ref(&dir));
        assert_eq!(g.declared.len(), 2);
        assert_eq!(g.problems.len(), 1, "{:?}", g.problems);
        assert!(
            g.problems[0].contains("INS must be given"),
            "{:?}",
            g.problems
        );
        let reads = |h: &str| g.reading(Target::Card, &cmd(h));
        assert_eq!(
            reads("94 B2 01 04 1D").as_deref(),
            Some("READ RECORD (Calypso, revision 1)")
        );
        assert_eq!(
            reads("90 CA 01 5F 00").as_deref(),
            Some("9? CA 01 ?? (declared by calypso)")
        );
        assert_eq!(reads("90 CA 02 5F 00"), None);
        assert_eq!(reads("94 DC 01 04 1D"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patterns_say_what_is_wrong() {
        assert!(pattern("94").unwrap_err().contains("two to four bytes"));
        assert!(pattern("94 B2 00 00 00")
            .unwrap_err()
            .contains("two to four bytes"));
        assert!(pattern("9G B2")
            .unwrap_err()
            .contains("G isn't a hex digit"));
        assert!(pattern("94 B?").unwrap_err().contains("INS must be given"));
        assert_eq!(pattern("9?B2").unwrap(), vec![(0xF0, 0x90), (0xFF, 0xB2)]);
    }
}
