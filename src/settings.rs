// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The person's settings, kept between runs in a small text file (`ApduStudio.toml`) in the
//! system's settings folder: the theme, and whether 61xx and 6Cxx are followed.
//!
//! The file has a `version`. A file from a newer ApduStudio is read for what this version
//! knows, and never written over, so a newer version's settings are not lost. A file says
//! version 2 only once it holds what version 1 doesn't know (the phones, their port, their
//! time): ApduStudio 1.4.0, which writes version 1, then leaves it alone, and a person going back
//! to it loses no phone; a file without them says version 1, which 1.4.0 reads whole and keeps
//! writing.

use std::io;
use std::path::{Path, PathBuf};

use egui::ThemePreference;

use crate::reader::phone::pairing::Paired;
use crate::reader::phone::tls::Fingerprint;

/// The version this ApduStudio reads and writes.
pub const VERSION: u32 = 2;

/// The version of a file with nothing of version 2's in it: 1.4.0 and before write it, and
/// read all of it.
const FIRST_VERSION: u32 = 1;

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
    /// The commands libraries declare as reading that the person trusts: an agent sends them
    /// without asking. Their patterns, as `Declared::text` writes them ("8? B2").
    pub trusted_reading: Vec<String>,
    /// The readers chosen for JavaScript scripts' aliases (`meta.readers`): script, alias,
    /// reader; the scripts run last first.
    pub script_readers: Vec<(PathBuf, String, String)>,
    /// The commands typed in the command line, the latest last (Up goes back through them).
    pub history: Vec<String>,
    /// The CCID escape commands sent, the latest first.
    pub escape_history: Vec<String>,
    /// The reader chosen when the window closed: chosen again at start, when it is there.
    pub last_reader: Option<String>,
    /// Where Start log writes, when the person chose it (else beside the program).
    pub log_file: Option<PathBuf>,
    /// The scripts opened or saved last, the latest first.
    pub recent: Vec<PathBuf>,
    /// The phones paired as readers (`reader::phone`), in the order they were paired.
    pub phones: Vec<Paired>,
    /// The port ApduStudio listens for phones on; None: `listener::DEFAULT_PORT`.
    pub phone_port: Option<u16>,
    /// The time a card has for each command through a phone, in ms (phone link §9.3); None:
    /// `phone::COMMAND_TIMEOUT`.
    pub phone_timeout: Option<u32>,
    /// The version of the file, when a newer ApduStudio wrote it (then it is never written
    /// over); `VERSION` otherwise: a file of this version or an earlier one is this version's
    /// to write, with the version `file_version` says.
    pub version: u32,
}

/// The longest time a card may have for a command through a phone, in ms: the link's
/// (phone link §9.3).
pub const PHONE_TIMEOUT_MAX: u32 = crate::reader::phone::codec::TIMEOUT_MAX;

impl Settings {
    /// The time a card has for each command through a phone, if the person chose it.
    pub fn phone_time(&self) -> Option<std::time::Duration> {
        self.phone_timeout
            .map(|ms| std::time::Duration::from_millis(ms.into()))
    }
}

/// The most commands of each history kept between runs.
pub const KEPT_HISTORY: usize = 50;

/// The most scripts the Recent list keeps.
pub const KEPT_RECENT: usize = 8;

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            follow_up: false,
            libraries: Vec::new(),
            editor: None,
            decoders: Vec::new(),
            trusted_reading: Vec::new(),
            script_readers: Vec::new(),
            history: Vec::new(),
            escape_history: Vec::new(),
            last_reader: None,
            log_file: None,
            recent: Vec::new(),
            phones: Vec::new(),
            phone_port: None,
            phone_timeout: None,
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

    /// The version the file says: 2 once it holds a phone, its port or its time, which version
    /// 1 doesn't know, so that 1.4.0 doesn't write over them; 1 otherwise.
    pub fn file_version(&self) -> u32 {
        if self.phones.is_empty() && self.phone_port.is_none() && self.phone_timeout.is_none() {
            FIRST_VERSION
        } else {
            VERSION
        }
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

/// The folder ApduStudio starts from for what has no folder of its own: the JavaScript consoles'
/// relative paths and imports. The current folder, as a terminal gives it, unless it is a root
/// (`/`, where macOS starts an application opened from Finder, and where some desktop launchers
/// start a program); then the home folder, which Finder and file managers show at once. A folder
/// that can't be written in stays: a console mostly reads there (a library, a share).
pub fn start_folder() -> PathBuf {
    from_start(console_folder_in)
}

/// The folder of the log outside Windows: `start_folder`, unless it can't be written in; then
/// the home folder. Not `~/Documents`: macOS asks the person before an application writes there.
pub fn log_folder() -> PathBuf {
    from_start(log_folder_in)
}

/// `start_folder`'s rule: no file is made to try the folder.
fn console_folder_in(cwd: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    start_folder_in(cwd, home, &|_| true)
}

/// `log_folder`'s rule: a file is made and removed to try the folder (`writable`).
fn log_folder_in(cwd: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    start_folder_in(cwd, home, &writable)
}

fn from_start(rule: fn(Option<&Path>, Option<&Path>) -> Option<PathBuf>) -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let cwd = std::env::current_dir().ok();
    rule(cwd.as_deref(), home.as_deref()).unwrap_or_else(|| PathBuf::from("."))
}

/// `start_folder`'s and `log_folder`'s rule: `cwd` unless it is a root or `writable` says no,
/// then `home`, then `cwd` all the same when there is no home folder.
pub fn start_folder_in(
    cwd: Option<&Path>,
    home: Option<&Path>,
    writable: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let fits = |d: &&Path| d.parent().is_some() && writable(d);
    cwd.filter(fits).or(home).or(cwd).map(Path::to_path_buf)
}

/// Whether a file can be made in `folder`: one is made and removed. The permission bits alone
/// don't say it (the owner, the mount, a sandbox).
fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".apdustudio-{}.tmp", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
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
        let line = uncommented(line).trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            continue;
        }
        if section == "phones" {
            // 'Pixel 6' = ['9F86D0...', '2026-12-19', '2026-12-20']: paired, last linked.
            // An empty name ('') is a phone whose name the cleaning emptied.
            let quoted = quoted_strings(line);
            if let [device, fingerprint, rest @ ..] = quoted.as_slice() {
                if let Some(fingerprint) = Fingerprint::parse(fingerprint) {
                    s.phones.push(Paired {
                        // Cleaned as a phone's name is: the file may have been edited.
                        device: crate::reader::phone::clean_name(device),
                        fingerprint,
                        paired: rest.first().cloned().unwrap_or_default(),
                        last_linked: rest.get(1).cloned().unwrap_or_default(),
                    });
                }
            }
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
                if let Ok(v) = value.parse::<u32>() {
                    s.version = v.max(VERSION);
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
            "trusted_reading" => s.trusted_reading = strings(raw),
            "history" => s.history = strings(raw),
            "escape_history" => s.escape_history = strings(raw),
            "last_reader" => s.last_reader = strings(raw).into_iter().next(),
            "log_file" => s.log_file = strings(raw).into_iter().next().map(PathBuf::from),
            "recent" => s.recent = strings(raw).into_iter().map(PathBuf::from).collect(),
            "phone_port" => s.phone_port = value.parse().ok().filter(|p: &u16| *p != 0),
            "phone_timeout" => {
                s.phone_timeout = value
                    .parse()
                    .ok()
                    .filter(|t| (1..=PHONE_TIMEOUT_MAX).contains(t))
            }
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
        s.file_version(),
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
    if !s.trusted_reading.is_empty() {
        let list: Vec<String> = s
            .trusted_reading
            .iter()
            .map(|t| quoted(Path::new(t)))
            .collect();
        text.push_str(&format!(
            "# the commands libraries declare as reading that an agent sends without asking\n\
             trusted_reading = [{}]\n",
            list.join(", ")
        ));
    }
    if !s.recent.is_empty() {
        let list: Vec<String> = s.recent.iter().map(|p| quoted(p)).collect();
        text.push_str(&format!(
            "# the scripts opened last\nrecent = [{}]\n",
            list.join(", ")
        ));
    }
    if let Some(l) = &s.log_file {
        text.push_str(&format!(
            "# where Start log writes\nlog_file = {}\n",
            quoted(l)
        ));
    }
    if let Some(r) = &s.last_reader {
        text.push_str(&format!(
            "# the reader chosen when the window closed\nlast_reader = {}\n",
            quoted(Path::new(r))
        ));
    }
    for (key, what, list) in [
        (
            "history",
            "the commands typed in the command line",
            &s.history,
        ),
        (
            "escape_history",
            "the CCID escape commands sent",
            &s.escape_history,
        ),
    ] {
        if !list.is_empty() {
            let list: Vec<String> = list.iter().map(|c| quoted(Path::new(c))).collect();
            text.push_str(&format!("# {what}\n{key} = [{}]\n", list.join(", ")));
        }
    }
    if let Some(p) = s.phone_port {
        text.push_str(&format!(
            "# the port ApduStudio listens for phones on\nphone_port = {p}\n"
        ));
    }
    if let Some(t) = s.phone_timeout {
        text.push_str(&format!(
            "# the time a card has for each command through a phone, in ms\nphone_timeout = {t}\n"
        ));
    }
    // Tables, last: the keys that follow a table's header are its own.
    if !s.phones.is_empty() {
        text.push_str(
            "# the phones paired as readers: name = [its key's fingerprint (SHA-256), the day paired, \
             the day it last linked]\n\
             [phones]\n",
        );
        for p in &s.phones {
            let last = match p.last_linked.as_str() {
                "" => String::new(),
                day => format!(", {}", quoted(Path::new(day))),
            };
            text.push_str(&format!(
                "{} = [{}, {}{last}]\n",
                quoted(Path::new(&p.device)),
                quoted(Path::new(&p.fingerprint.hex())),
                quoted(Path::new(&p.paired))
            ));
        }
    }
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

/// The line without its comment: from a `#` outside quotes (a path may hold one).
fn uncommented(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '#' => return &line[..i],
            None => {}
        }
    }
    line
}

/// The strings of a TOML array written on one line (`quoted_strings`), but the empty ones.
fn strings(array: &str) -> Vec<String> {
    let mut out = quoted_strings(array);
    out.retain(|s| !s.is_empty());
    out
}

/// The strings of a line, in single or double quotes, the empty ones too: `['a', "b", '']`, or
/// a table's key and its array. In double quotes, `\\` and `\"` stand for `\` and `"`; another
/// backslash stays as it is, so a hand-written "C:\cards" keeps its path.
fn quoted_strings(array: &str) -> Vec<String> {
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
    out
}

/// The settings in `path`; the defaults when there is no file (nor a folder where it could be:
/// a file in its place gives NotFound on Windows, NotADirectory on Unix). A file that can't be
/// read gives the defaults too, with the reason.
pub fn load(path: &Path) -> (Settings, Option<io::Error>) {
    match std::fs::read(path) {
        Ok(bytes) => (parse(&String::from_utf8_lossy(&bytes)), None),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            (Settings::default(), None)
        }
        Err(e) => (Settings::default(), Some(e)),
    }
}

/// Writes the settings to `path`, creating its folder: to a temporary file first, then renamed,
/// so a failed write never leaves half a file.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_atomic(path, to_text(s).as_bytes())
}

/// Writes a file through a temporary one beside it, then renamed: a failed write (a full disk,
/// a removed drive) leaves the file as it was, never half written.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The folder ApduStudio starts from: the current one from a terminal; the home folder when
    /// it is a root, as for an application opened from Finder, and for the log (`log_folder`)
    /// when it can't be written in, which a console (`start_folder`, every folder writable to
    /// its rule) keeps; the current one all the same without a home folder.
    #[test]
    fn the_start_folder_is_the_current_one_unless_it_is_a_root_or_read_only() {
        let (root, home) = if cfg!(windows) {
            (Path::new("C:\\"), Path::new("C:\\Users\\someone"))
        } else {
            (Path::new("/"), Path::new("/home/someone"))
        };
        let here = home.join("cards");
        let all = |_: &Path| true;
        let none = |_: &Path| false;
        let at = |cwd: Option<&Path>, home: Option<&Path>, w: &dyn Fn(&Path) -> bool| {
            start_folder_in(cwd, home, w)
        };
        assert_eq!(at(Some(&here), Some(home), &all), Some(here.clone()));
        assert_eq!(at(Some(root), Some(home), &all), Some(home.to_path_buf()));
        assert_eq!(at(Some(&here), Some(home), &none), Some(home.to_path_buf()));
        assert_eq!(at(None, Some(home), &all), Some(home.to_path_buf()));
        assert_eq!(at(Some(root), None, &all), Some(root.to_path_buf()));
        assert_eq!(at(None, None, &all), None);
        // Only the current folder is asked whether it can be written in.
        let asked = std::cell::RefCell::new(Vec::new());
        let note = |d: &Path| {
            asked.borrow_mut().push(d.to_path_buf());
            false
        };
        assert_eq!(at(Some(&here), Some(home), &note), Some(home.to_path_buf()));
        assert_eq!(*asked.borrow(), vec![here.clone()]);
        // The probe leaves nothing behind.
        let dir = std::env::temp_dir();
        assert!(writable(&dir));
        assert!(!dir
            .join(format!(".apdustudio-{}.tmp", std::process::id()))
            .exists());
        assert!(!writable(&dir.join("apdustudio-no-such-folder")));
    }

    /// A console started in a folder it can't write in keeps it, to read its scripts there, and
    /// makes no file to find out; the log, which must write, goes to the home folder. A folder
    /// that isn't there stands for one that can't be written in: no file can be made in it.
    #[test]
    fn a_console_keeps_a_folder_it_can_t_write_in_and_the_log_leaves_it() {
        let home = std::env::temp_dir();
        let locked = home.join(format!("apdustudio-locked-{}", std::process::id()));
        assert!(!locked.exists());
        assert!(!writable(&locked));
        assert_eq!(
            console_folder_in(Some(&locked), Some(&home)),
            Some(locked.clone())
        );
        assert_eq!(
            log_folder_in(Some(&locked), Some(&home)),
            Some(home.clone())
        );
        // A folder it can write in, for both; the log's try leaves nothing behind.
        let open = home.join(format!("apdustudio-open-{}", std::process::id()));
        std::fs::create_dir_all(&open).unwrap();
        assert_eq!(
            console_folder_in(Some(&open), Some(&home)),
            Some(open.clone())
        );
        assert_eq!(log_folder_in(Some(&open), Some(&home)), Some(open.clone()));
        assert_eq!(std::fs::read_dir(&open).unwrap().count(), 0, "no file left");
        std::fs::remove_dir(&open).unwrap();
    }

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
                    libraries: vec![
                        PathBuf::from(r"C:\cards\lib"),
                        PathBuf::from("/opt/cards"),
                        PathBuf::from(r"C:\dev\c#\lib"),
                        PathBuf::from(r"C:\it's\#1"),
                    ],
                    editor: Some(PathBuf::from(r"C:\Program Files\Notepad++\notepad++.exe")),
                    decoders: vec![r"C:\cards\mycards.js".into(), "mycards/decoder.js".into()],
                    trusted_reading: vec!["84 B2".into(), "8? CA 01 ??".into()],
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
                    history: vec!["00 A4 04 00 <AID>".into(), "00 B0 00 00 00".into()],
                    escape_history: vec!["01 02 03".into()],
                    last_reader: Some("O'Neil Reader 0".into()),
                    log_file: Some(PathBuf::from(r"D:\logs\card #2.log")),
                    recent: vec![
                        PathBuf::from(r"C:\cards\read.apdu"),
                        PathBuf::from("/opt/x.js"),
                    ],
                    phones: vec![
                        Paired {
                            device: "Pixel 6".into(),
                            fingerprint: Fingerprint([0xA1; 32]),
                            paired: "2026-12-19".into(),
                            last_linked: String::new(),
                        },
                        Paired {
                            device: "O'Neil's phone (2)".into(),
                            fingerprint: Fingerprint([0x07; 32]),
                            paired: "2026-12-20".into(),
                            last_linked: String::new(),
                        },
                    ],
                    phone_port: Some(47_401),
                    phone_timeout: None,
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
        assert_eq!(
            parse("libraries = ['C:\\dev\\c#\\lib'] # mine").libraries,
            [PathBuf::from(r"C:\dev\c#\lib")]
        );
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
    fn paired_phones_are_read_back_and_a_bad_record_is_left_out() {
        let (a, b) = ("A1".repeat(32), "07".repeat(32));
        let t = parse(&format!(
            "phone_port = 47401\nphone_timeout = 2500\n\
             [phones]\n'Pixel 6' = ['{a}', '2026-12-19', '2026-12-21']\n\
             'short' = ['A1A1', '2026-12-19']\n'no day' = ['{b}']\n'none' = []\n\
             '' = ['{b}', '2026-12-20']\n\
             [readers]\n'x.js' = ['sam=R']\n"
        ));
        assert_eq!(t.phone_port, Some(47_401));
        assert_eq!(t.phone_timeout, Some(2_500));
        assert_eq!(
            t.phone_time(),
            Some(std::time::Duration::from_millis(2_500))
        );
        assert_eq!(
            t.phones,
            [
                Paired {
                    device: "Pixel 6".into(),
                    fingerprint: Fingerprint([0xA1; 32]),
                    paired: "2026-12-19".into(),
                    last_linked: "2026-12-21".into(),
                },
                Paired {
                    device: "no day".into(),
                    fingerprint: Fingerprint([0x07; 32]),
                    paired: String::new(),
                    last_linked: String::new(),
                },
                Paired {
                    device: String::new(),
                    fingerprint: Fingerprint([0x07; 32]),
                    paired: "2026-12-20".into(),
                    last_linked: String::new(),
                }
            ]
        );
        assert_eq!(t.script_readers.len(), 1, "the readers' table after it");
        // Written and read again: the emptied name stays empty, and the second one "(2)".
        let mut w = t.clone();
        w.phones.push(Paired {
            device: "(2)".into(),
            ..t.phones[2].clone()
        });
        let again = parse(&to_text(&w));
        assert_eq!(again.phones, w.phones);
        assert_eq!(again.phone_timeout, Some(2_500));
        assert_eq!(parse("phone_port = 0").phone_port, None);
        assert_eq!(parse("phone_port = 70000").phone_port, None);
        // The link's own bounds (phone link §9.3).
        assert_eq!(parse("phone_timeout = 0").phone_timeout, None);
        assert_eq!(parse("phone_timeout = 600001").phone_timeout, None);
        assert_eq!(parse("phone_timeout = 600000").phone_timeout, Some(600_000));
        assert!(!to_text(&Settings::default()).contains("phone_timeout"));
    }

    /// A file ApduStudio 1.4.0 wrote, every key set (made-up paths and commands): 1.5.0 reads
    /// all of it, adds no phone, and writes it back as it was.
    #[test]
    fn a_file_1_4_0_wrote_is_read_whole_and_written_back_as_it_was() {
        let text = "# ApduStudio settings\nversion = 1\n# system, light or dark\n\
            theme = \"dark\"\n\
            # send GET RESPONSE after 61xx and the command again after 6Cxx: true or false\n\
            follow_up = true\n\
            # the folders JavaScript scripts import libraries from\n\
            libraries = ['C:\\cards\\libraries', \"D:\\\\O'Neill\\\\libs\"]\n\
            # the program JavaScript scripts open in\n\
            editor = 'C:\\Programs\\Editor\\editor.exe'\n\
            # the JavaScript modules that decode every exchange\n\
            decoders = ['demo-decoder.js']\n\
            # the commands libraries declare as reading that an agent sends without asking\n\
            trusted_reading = ['8? B2']\n\
            # the scripts opened last\n\
            recent = ['C:\\cards\\read.js', 'C:\\cards\\demo.apdu']\n\
            # where Start log writes\nlog_file = 'C:\\cards\\logs\\session.log'\n\
            # the reader chosen when the window closed\nlast_reader = 'Example Reader 0'\n\
            # the commands typed in the command line\n\
            history = ['00 A4 04 00 06 F0 41 50 44 55 01', '00 B0 00 00 02']\n\
            # the CCID escape commands sent\nescape_history = ['01 02 03']\n\
            # the readers chosen for each JavaScript script's aliases\n[readers]\n\
            'C:\\cards\\read.js' = ['sam=Example Reader 1', 'card=Example Reader 0']\n";
        let s = parse(text);
        assert_eq!(s.theme, ThemePreference::Dark);
        assert!(s.follow_up);
        assert_eq!(
            s.libraries,
            [
                PathBuf::from(r"C:\cards\libraries"),
                PathBuf::from(r"D:\O'Neill\libs")
            ]
        );
        assert_eq!(
            s.editor,
            Some(PathBuf::from(r"C:\Programs\Editor\editor.exe"))
        );
        assert_eq!(s.decoders, ["demo-decoder.js"]);
        assert_eq!(s.trusted_reading, ["8? B2"]);
        assert_eq!(s.recent.len(), 2);
        assert_eq!(
            s.log_file,
            Some(PathBuf::from(r"C:\cards\logs\session.log"))
        );
        assert_eq!(s.last_reader.as_deref(), Some("Example Reader 0"));
        assert_eq!(s.history.len(), 2);
        assert_eq!(s.escape_history, ["01 02 03"]);
        let read = PathBuf::from(r"C:\cards\read.js");
        assert_eq!(
            s.script_readers,
            [
                (
                    read.clone(),
                    "sam".to_string(),
                    "Example Reader 1".to_string()
                ),
                (read, "card".to_string(), "Example Reader 0".to_string()),
            ]
        );
        assert!(s.phones.is_empty());
        assert_eq!((s.phone_port, s.phone_timeout), (None, None));
        assert!(!s.is_newer());
        assert_eq!(to_text(&s), text, "written back as 1.4.0 wrote it");
    }

    /// A file says version 2 once it holds a phone, the phones' port or their time, each alone
    /// enough: 1.4.0 reads it then, but doesn't write over it. Without them it says version 1,
    /// as 1.4.0 writes it. This version reads both as its own.
    #[test]
    fn the_file_says_version_2_only_once_it_holds_what_1_4_0_doesn_t_know() {
        let plain = Settings {
            theme: ThemePreference::Light,
            history: vec!["00 B0 00 00 02".into()],
            ..Settings::default()
        };
        assert!(to_text(&plain).starts_with("# ApduStudio settings\nversion = 1\n"));
        let paired = Paired {
            device: "Example phone".into(),
            fingerprint: Fingerprint([0x5A; 32]),
            paired: "2026-12-24".into(),
            last_linked: String::new(),
        };
        for (what, s) in [
            (
                "a paired phone",
                Settings {
                    phones: vec![paired],
                    ..plain.clone()
                },
            ),
            (
                "the phones' port",
                Settings {
                    phone_port: Some(47_401),
                    ..plain.clone()
                },
            ),
            (
                "the phones' time",
                Settings {
                    phone_timeout: Some(2_500),
                    ..plain.clone()
                },
            ),
        ] {
            let text = to_text(&s);
            assert!(
                text.starts_with("# ApduStudio settings\nversion = 2\n"),
                "{what}: {text}"
            );
            let again = parse(&text);
            assert!(!again.is_newer(), "{what}: this version's own");
            assert_eq!(again, s, "{what}: read back whole");
            // Its phones forgotten, the file is one 1.4.0 writes again.
            let forgotten = Settings {
                phones: Vec::new(),
                phone_port: None,
                phone_timeout: None,
                ..again
            };
            assert!(to_text(&forgotten).contains("\nversion = 1\n"), "{what}");
        }
        assert_eq!(
            parse(&to_text(&plain)),
            plain,
            "a version 1 file is this version's too"
        );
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
            trusted_reading: Vec::new(),
            script_readers: Vec::new(),
            history: Vec::new(),
            escape_history: Vec::new(),
            last_reader: None,
            log_file: None,
            recent: Vec::new(),
            phones: Vec::new(),
            phone_port: None,
            phone_timeout: None,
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
