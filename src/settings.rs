// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The person's settings, kept between runs in a small text file (`ApduStudio.toml`) in the
//! system's settings folder: the theme, and whether 61xx and 6Cxx are followed.
//!
//! The file has a `version`. A file from a newer ApduStudio is read for what this version
//! knows, and never written over, so a newer version's settings are not lost.

use std::io;
use std::path::{Path, PathBuf};

use egui::ThemePreference;

/// The version this ApduStudio reads and writes.
pub const VERSION: u32 = 1;

const FILE_NAME: &str = "ApduStudio.toml";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: ThemePreference,
    /// Send GET RESPONSE after 61xx and the command again after 6Cxx (off by default).
    pub follow_up: bool,
    /// The folders JavaScript scripts import libraries from, in order.
    pub libraries: Vec<PathBuf>,
    /// The program JavaScript scripts open in (**Open in ...**); None: the default one.
    pub editor: Option<PathBuf>,
    /// The registered decoders: JavaScript modules, files or paths in the library folders,
    /// that decode every exchange.
    pub decoders: Vec<String>,
    /// The readers chosen for JavaScript scripts' aliases (`meta.readers`): script, alias,
    /// reader; the scripts run last first.
    pub script_readers: Vec<(PathBuf, String, String)>,
    /// The version the file was written with (`VERSION` for new settings).
    pub version: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            follow_up: false,
            libraries: Vec::new(),
            editor: None,
            decoders: Vec::new(),
            script_readers: Vec::new(),
            version: VERSION,
        }
    }
}

/// The most scripts whose readers are remembered.
pub const MAX_SCRIPT_READERS: usize = 50;

impl Settings {
    /// Remembers the readers chosen for `script`'s aliases (alias, reader), before those of
    /// the other scripts; the oldest scripts are forgotten past `MAX_SCRIPT_READERS`.
    pub fn remember_readers(&mut self, script: &Path, chosen: &[(String, String)]) {
        let rest = std::mem::take(&mut self.script_readers);
        self.script_readers = chosen
            .iter()
            .map(|(a, r)| (script.to_path_buf(), a.clone(), r.clone()))
            .chain(rest.into_iter().filter(|(p, _, _)| p != script))
            .collect();
        let mut seen: Vec<PathBuf> = Vec::new();
        self.script_readers.retain(|(p, _, _)| {
            if seen.contains(p) {
                return true;
            }
            if seen.len() == MAX_SCRIPT_READERS {
                return false;
            }
            seen.push(p.clone());
            true
        });
    }
}

impl Settings {
    /// Written by a newer ApduStudio: read, but never written over.
    pub fn is_newer(&self) -> bool {
        self.version > VERSION
    }
}

/// `ApduStudio.toml` in the system's settings folder: `%APPDATA%\ApduStudio` on Windows,
/// `~/Library/Application Support/ApduStudio` on macOS, `$XDG_CONFIG_HOME/apdu-studio` (or
/// `~/.config/apdu-studio`) elsewhere. None when the system names no such folder.
pub fn default_path() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let folder = if cfg!(windows) {
        var("APPDATA")?.join("ApduStudio")
    } else if cfg!(target_os = "macos") {
        var("HOME")?
            .join("Library")
            .join("Application Support")
            .join("ApduStudio")
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".config")))?
            .join("apdu-studio")
    };
    Some(folder.join(FILE_NAME))
}

fn theme_name(t: ThemePreference) -> &'static str {
    match t {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

fn theme_of(name: &str) -> Option<ThemePreference> {
    match name {
        "system" => Some(ThemePreference::System),
        "light" => Some(ThemePreference::Light),
        "dark" => Some(ThemePreference::Dark),
        _ => None,
    }
}

/// Reads the settings from the file's text. Lines are `key = value`; `#` starts a comment.
/// Unknown keys and values that can't be read are left out: their setting keeps its default.
pub fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            continue;
        }
        if section == "readers" {
            // 'C:\cards\sam.js' = ['sam=Reader B', 'pin=Reader C']
            let mut quoted = strings(line).into_iter();
            if let Some(script) = quoted.next() {
                for entry in quoted {
                    if let Some((alias, reader)) = entry.split_once('=') {
                        s.script_readers.push((
                            PathBuf::from(&script),
                            alias.to_string(),
                            reader.to_string(),
                        ));
                    }
                }
            }
            continue;
        }
        if !section.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let raw = value.trim();
        let value = raw.trim_matches('"');
        match key.trim() {
            "version" => {
                if let Ok(v) = value.parse() {
                    s.version = v;
                }
            }
            "theme" => {
                if let Some(t) = theme_of(value) {
                    s.theme = t;
                }
            }
            "follow_up" => match value {
                "true" => s.follow_up = true,
                "false" => s.follow_up = false,
                _ => {}
            },
            "libraries" => s.libraries = strings(raw).into_iter().map(PathBuf::from).collect(),
            "editor" => s.editor = strings(raw).into_iter().next().map(PathBuf::from),
            "decoders" => s.decoders = strings(raw),
            _ => {}
        }
    }
    s
}

pub fn to_text(s: &Settings) -> String {
    let mut text = format!(
        "# ApduStudio settings\nversion = {}\n# system, light or dark\ntheme = \"{}\"\n\
         # send GET RESPONSE after 61xx and the command again after 6Cxx: true or false\n\
         follow_up = {}\n",
        VERSION,
        theme_name(s.theme),
        s.follow_up
    );
    if !s.libraries.is_empty() {
        let list: Vec<String> = s.libraries.iter().map(|l| quoted(l)).collect();
        text.push_str(&format!(
            "# the folders JavaScript scripts import libraries from\nlibraries = [{}]\n",
            list.join(", ")
        ));
    }
    if let Some(e) = &s.editor {
        text.push_str(&format!(
            "# the program JavaScript scripts open in\neditor = {}\n",
            quoted(e)
        ));
    }
    if !s.decoders.is_empty() {
        let list: Vec<String> = s.decoders.iter().map(|d| quoted(Path::new(d))).collect();
        text.push_str(&format!(
            "# the JavaScript modules that decode every exchange\ndecoders = [{}]\n",
            list.join(", ")
        ));
    }
    // A table, last: the keys that follow its header are its own.
    if !s.script_readers.is_empty() {
        text.push_str("# the readers chosen for each JavaScript script's aliases\n[readers]\n");
        let mut scripts: Vec<&PathBuf> = Vec::new();
        for (p, _, _) in &s.script_readers {
            if !scripts.contains(&p) {
                scripts.push(p);
            }
        }
        for p in scripts {
            let entries: Vec<String> = s
                .script_readers
                .iter()
                .filter(|(q, _, _)| q == p)
                .map(|(_, a, r)| quoted(Path::new(&format!("{a}={r}"))))
                .collect();
            text.push_str(&format!("{} = [{}]\n", quoted(p), entries.join(", ")));
        }
    }
    text
}

/// A path as a TOML string: literal ('...') so that a Windows path's backslashes stay as they
/// are, or basic ("...", escaped) when it holds a quote, as in C:\Users\O'Brien.
fn quoted(p: &Path) -> String {
    let s = p.display().to_string();
    if s.contains('\'') {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("'{s}'")
    }
}

/// The strings of a TOML array written on one line, in single or double quotes: `['a', "b"]`.
/// In double quotes, `\\` and `\"` stand for `\` and `"`; another backslash stays as it is, so
/// a hand-written "C:\cards" keeps its path.
fn strings(array: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut quote: Option<char> = None;
    let mut current = String::new();
    let mut chars = array.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' && matches!(chars.peek(), Some('\\' | '"')) => {
                current.extend(chars.next());
            }
            Some(q) if c == q => {
                out.push(std::mem::take(&mut current));
                quote = None;
            }
            Some(_) => current.push(c),
            None if c == '\'' || c == '"' => quote = Some(c),
            None => {}
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

/// The settings in `path`; the defaults when there is no file. A file that can't be read gives
/// the defaults too, with the reason.
pub fn load(path: &Path) -> (Settings, Option<io::Error>) {
    match std::fs::read(path) {
        Ok(bytes) => (parse(&String::from_utf8_lossy(&bytes)), None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Settings::default(), None),
        Err(e) => (Settings::default(), Some(e)),
    }
}

/// Writes the settings to `path`, creating its folder: to a temporary file first, then renamed,
/// so a failed write never leaves half a file.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, to_text(s))?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A file path of its own in the system's temporary folder, for one test.
    pub fn temp_file(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdu-studio-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("settings").join(FILE_NAME)
    }

    #[test]
    fn every_theme_is_read_back_as_written() {
        for theme in [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ] {
            for follow_up in [false, true] {
                let s = Settings {
                    theme,
                    follow_up,
                    libraries: vec![PathBuf::from(r"C:\cards\lib"), PathBuf::from("/opt/cards")],
                    editor: Some(PathBuf::from(r"C:\Program Files\Notepad++\notepad++.exe")),
                    decoders: vec![r"C:\cards\calypso.js".into(), "calypso/decoder.js".into()],
                    script_readers: vec![
                        (
                            PathBuf::from(r"C:\cards\sam.js"),
                            "sam".into(),
                            "Reader B 0".into(),
                        ),
                        (
                            PathBuf::from(r"C:\cards\sam.js"),
                            "pin".into(),
                            "Pad 1".into(),
                        ),
                        (PathBuf::from("/opt/x.js"), "sam".into(), "Reader C".into()),
                    ],
                    version: VERSION,
                };
                assert_eq!(parse(&to_text(&s)), s);
            }
        }
    }

    #[test]
    fn what_cannot_be_read_keeps_its_default() {
        assert_eq!(parse(""), Settings::default());
        assert_eq!(
            parse("theme = \"purple\"\nnonsense\n= 3\n"),
            Settings::default()
        );
        assert_eq!(parse("theme = dark # comment").theme, ThemePreference::Dark);
        assert_eq!(parse("  theme=light  ").theme, ThemePreference::Light);
        assert!(parse("follow_up = true").follow_up);
        assert!(!parse("follow_up = yes").follow_up, "only true or false");
    }

    #[test]
    fn paths_with_quotes_are_read_back_as_written() {
        let s = Settings {
            libraries: vec![
                PathBuf::from(r"C:\Users\O'Brien\lib"),
                PathBuf::from("/opt/a\"b"),
            ],
            editor: Some(PathBuf::from(r"C:\Users\O'Brien\editor.exe")),
            ..Settings::default()
        };
        assert_eq!(parse(&to_text(&s)), s);
        // Written by hand, backslashes unescaped: the path stays as it is.
        let s = parse(r#"editor = "C:\tools\ed.exe""#);
        assert_eq!(s.editor, Some(PathBuf::from(r"C:\tools\ed.exe")));
        assert_eq!(parse("").editor, None);
    }

    #[test]
    fn the_readers_chosen_last_come_first_and_the_oldest_go() {
        let mut s = Settings::default();
        let a = Path::new("a.js");
        s.remember_readers(a, &[("sam".into(), "R1".into())]);
        s.remember_readers(Path::new("b.js"), &[("sam".into(), "R2".into())]);
        s.remember_readers(a, &[("sam".into(), "R3".into())]);
        assert_eq!(
            s.script_readers,
            vec![
                (PathBuf::from("a.js"), "sam".to_string(), "R3".to_string()),
                (PathBuf::from("b.js"), "sam".to_string(), "R2".to_string()),
            ]
        );
        for i in 0..MAX_SCRIPT_READERS + 5 {
            s.remember_readers(Path::new(&format!("s{i}.js")), &[("x".into(), "R".into())]);
        }
        assert_eq!(s.script_readers.len(), MAX_SCRIPT_READERS);
        assert!(!s.script_readers.iter().any(|(p, _, _)| p == a));
        // Keys after the table are its own, as in TOML: not settings.
        let t = parse("[readers]\n'x.js' = ['sam=R']\ntheme = 'dark'\n");
        assert_eq!(t.theme, ThemePreference::System);
        assert_eq!(t.script_readers.len(), 1);
    }

    #[test]
    fn a_newer_file_is_read_but_flagged() {
        let s = parse("version = 7\ntheme = \"dark\"\nzoom = 2\n");
        assert_eq!(s.theme, ThemePreference::Dark);
        assert!(s.is_newer());
        assert!(!Settings::default().is_newer());
    }

    #[test]
    fn saving_creates_the_folder_and_loading_reads_it_back() {
        let path = temp_file("save-load");
        assert_eq!(load(&path).0, Settings::default(), "no file: the defaults");
        assert!(load(&path).1.is_none(), "no file is not an error");
        let s = Settings {
            theme: ThemePreference::Light,
            follow_up: true,
            libraries: Vec::new(),
            editor: None,
            decoders: Vec::new(),
            script_readers: Vec::new(),
            version: VERSION,
        };
        save(&path, &s).expect("save");
        assert_eq!(load(&path).0, s);
        let dark = Settings {
            theme: ThemePreference::Dark,
            ..s.clone()
        };
        save(&path, &dark).expect("save over");
        assert_eq!(load(&path).0, dark);
        assert!(!path.with_extension("toml.tmp").exists());
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_an_error_not_a_panic() {
        let path = temp_file("blocked");
        let parent = path.parent().and_then(Path::parent).map(PathBuf::from);
        let parent = parent.expect("a parent");
        std::fs::create_dir_all(&parent).expect("dir");
        // A file where the settings folder should be.
        std::fs::write(parent.join("settings"), b"x").expect("file");
        assert!(save(&path, &Settings::default()).is_err());
        let _ = std::fs::remove_dir_all(&parent);
    }
}
