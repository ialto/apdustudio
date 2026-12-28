// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Phones in a terminal (`reader::phone`): `--phones` listens for the paired ones while
//! `readers`, `send` or `run` works; `phone pair`, `phone list` and `phone forget` keep the
//! paired phones in the window's settings, and `phone new-identity` gives the PC a new key. Not for `mcp`: an agent reaches phones through the
//! window, which holds the listener and shows it.
//!
//! The settings are read again before each change and written at once, as the window does
//! for its phones: the two may change them in turn.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError};

use super::*;
use crate::reader::phone::connection::Notice;
use crate::reader::phone::listener::{Bind, Listening, DEFAULT_PORT, VPN_CAVEAT};
use crate::reader::phone::pairing::{self, Paired};
use crate::reader::phone::{self, tls, Phones};
use crate::settings::{self, Settings};

/// `phone`'s commands.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PhoneCommand {
    /// Shows a code to scan, and pairs the phone that scans it once the person says yes.
    Pair,
    /// The paired phones; as JSON lines with `--json`.
    List(bool),
    /// Forgets a phone: its name, its reader's name or its number in the list.
    Forget(String),
    /// A new key and certificate for the PC; every paired phone is forgotten.
    NewIdentity,
}

/// How long `--phones` waits for a paired phone to link before the command goes on without.
pub(super) const LINK_WAIT: Duration = Duration::from_secs(10);

pub(super) const NO_SETTINGS: &str =
    "the paired phones are kept in the window's settings, and there is no settings folder \
     here (APPDATA, or HOME, isn't set)";

/// Takes `--phones` out of `args`: true when it was there.
pub(super) fn take_flag(args: &[String]) -> (Vec<String>, bool) {
    let listen = args.iter().any(|a| a == "--phones");
    let rest = args.iter().filter(|a| *a != "--phones").cloned().collect();
    (rest, listen)
}

/// `phone ...`'s arguments.
pub(super) fn parse_phone(mut it: std::slice::Iter<'_, String>) -> Result<Command, String> {
    let sub = it.next().map(String::as_str);
    let rest: Vec<&str> = it.map(String::as_str).collect();
    if rest.iter().any(|a| matches!(*a, "--help" | "-h")) {
        return Ok(Command::Help);
    }
    let cmd = match (sub, rest.as_slice()) {
        (Some("--help" | "-h"), _) => return Ok(Command::Help),
        (Some("pair"), []) => PhoneCommand::Pair,
        (Some("list"), []) => PhoneCommand::List(false),
        (Some("list"), ["--json"]) => PhoneCommand::List(true),
        (Some("forget"), [which]) if !which.starts_with('-') => {
            PhoneCommand::Forget(which.to_string())
        }
        (Some("new-identity"), []) => PhoneCommand::NewIdentity,
        (Some("new-identity"), [a, ..]) => {
            return Err(format!("phone new-identity takes no argument: {a}"))
        }
        (Some("pair"), [a, ..]) => return Err(format!("phone pair takes no argument: {a}")),
        (Some("list"), [a, ..]) => return Err(format!("phone list takes --json only: {a}")),
        (Some("forget"), _) => {
            return Err(
                "phone forget takes one phone: its name, or its number in phone list".into(),
            )
        }
        (Some(other), _) => {
            return Err(format!(
                "phone's commands are pair, list, forget and new-identity: {other}"
            ))
        }
        (None, _) => return Err("phone needs a command: pair, list, forget or new-identity".into()),
    };
    Ok(Command::Phone(cmd))
}

/// What the terminal says below where ApduStudio listens.
fn vpn_warning() -> String {
    format!(
        "{} Leave --phones out while it is connected.",
        VPN_CAVEAT.replace("named here", "named above")
    )
}

/// The settings, read now; Err with words when they can't be read.
fn read(path: &Path) -> Result<Settings, String> {
    match settings::load(path) {
        (s, None) => Ok(s),
        (_, Some(e)) => Err(format!(
            "the settings can't be read from {}: {e}",
            path.display()
        )),
    }
}

/// The settings, to change: Err with words when they can't be written over (unreadable, or
/// written by a newer version), as the window refuses too.
fn read_to_change(path: &Path) -> Result<Settings, String> {
    let s = read(path)?;
    if s.is_newer() {
        return Err(format!(
            "{} was written by a newer version of ApduStudio: change the phones with that \
             version",
            path.display()
        ));
    }
    Ok(s)
}

fn write(path: &Path, s: &Settings) -> Result<(), String> {
    settings::save(path, s).map_err(|e| format!("writing {} failed: {e}", path.display()))
}

/// The paired phones, by name, for a message: "Pixel 6, Pixel 7".
fn names(paired: &[Paired]) -> String {
    paired
        .iter()
        .map(|p| phone::shown_name(&p.device))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `--phones`: listens for the paired phones, which `phones` lists as readers meanwhile, and
/// waits up to `LINK_WAIT` for one to link. Dropping the result stops listening.
pub(super) fn listen(
    settings: Option<&Path>,
    phones: &Phones,
    err: &mut dyn Write,
) -> Result<Listening, String> {
    let path = settings.ok_or_else(|| format!("--phones: {NO_SETTINGS}"))?;
    let s = read(path)?;
    if s.phones.is_empty() {
        return Err(
            "--phones: no phone is paired. Pair one with apdustudio-cli phone pair, or \
                    in the window (Phones...)."
                .into(),
        );
    }
    phones.set_paired(&s.phones);
    phones.set_timeout(s.phone_time());
    let mut listening = Listening::start(
        Bind::Network,
        s.phone_port.unwrap_or(DEFAULT_PORT),
        Some(&tls::identity_path(path)),
        phones,
        phone::serve(),
    )?;
    let _ = writeln!(
        err,
        "Listening for phones on {} (paired: {}).\n{}",
        listening.place(),
        names(&s.phones),
        vpn_warning()
    );
    let linked = || phones.shown().iter().any(|p| p.linked);
    let kept = (path, phones);
    if !linked() {
        let _ = writeln!(
            err,
            "Waiting for a paired phone to link, {} s at most: open ApduStudio on the phone.",
            LINK_WAIT.as_secs()
        );
        let end = Instant::now() + LINK_WAIT;
        while !linked() && Instant::now() < end {
            tell(&listening.notes, kept, err);
            std::thread::sleep(Duration::from_millis(50));
        }
        tell(&listening.notes, kept, err);
        if !linked() {
            let _ = writeln!(
                err,
                "No phone linked: its reader is listed, unavailable, until it does."
            );
        }
    }
    // What the connections tell from now on goes to the standard error as it comes, while
    // the command runs.
    let notes = std::mem::replace(&mut listening.notes, mpsc::channel().1);
    let (path, phones) = (path.to_path_buf(), phones.clone());
    let _ = std::thread::Builder::new()
        .name("phone notes".into())
        .spawn(move || {
            for n in notes {
                if let Some(say) = &n.say {
                    eprintln!("{say}");
                }
                keep(&path, &phones, &n, &mut std::io::stderr());
            }
        });
    Ok(listening)
}

/// Writes what the phones' connections told the person, and only that: the log's words stay
/// out of the terminal; keeps what they change in the settings at `kept`'s path and in its
/// phones. Returns the phones whose yes is to be taken back (`Notice::undo`).
fn tell(
    notes: &Receiver<Notice>,
    (path, phones): (&Path, &Phones),
    err: &mut dyn Write,
) -> Vec<tls::Fingerprint> {
    let mut undo = Vec::new();
    for n in notes.try_iter() {
        if let Some(say) = &n.say {
            let _ = writeln!(err, "{say}");
        }
        keep(path, phones, &n, err);
        undo.extend(n.undo);
    }
    undo
}

/// What a phone's link changes in the settings at `path`, and in `phones`: a phone that
/// forgot this PC is forgotten here too (§4.4), at once, and then in the file; a phone that
/// linked keeps the day (§4.3). A phone that can't be forgotten in the file is said on `err`;
/// a day that can't be written, not.
fn keep(path: &Path, phones: &Phones, n: &Notice, err: &mut dyn Write) {
    if n.forgotten.is_none() && n.linked.is_none() {
        return;
    }
    if let Some(phone) = &n.forgotten {
        phones.forget(phone);
    }
    let kept = (|| -> Result<(), String> {
        let mut s = read_to_change(path)?;
        let mut changed = false;
        if let Some(phone) = n.forgotten {
            let before = s.phones.len();
            s.phones.retain(|p| p.fingerprint != phone);
            changed = s.phones.len() != before;
        }
        if let Some(phone) = n.linked {
            changed |= pairing::linked_on(&mut s.phones, &phone, &pairing::today());
        }
        if changed {
            write(path, &s)?;
        }
        Ok(())
    })();
    if let (Err(e), Some(_)) = (kept, n.forgotten) {
        let _ = writeln!(
            err,
            "apdustudio-cli: the phone that forgot this PC is forgotten until this run ends, but \
             the settings still keep it ({e}): apdustudio-cli phone forget forgets it there."
        );
    }
}

/// Takes back a yes the phone didn't hear, in the settings at `path` and in `phones`: the
/// phone's earlier entry given back, or a new phone forgotten (§4.2).
fn take_back(path: &Path, phones: &Phones, before: pairing::Before) -> Result<(), String> {
    let mut s = read_to_change(path)?;
    before.undo(&mut s.phones);
    write(path, &s)?;
    phones.set_paired(&s.phones);
    Ok(())
}

/// Runs `phone pair`, `phone list`, `phone forget` or `phone new-identity`.
pub(super) fn phone_command(
    cmd: PhoneCommand,
    settings: Option<&Path>,
    phones: &Phones,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let Some(path) = settings else {
        let _ = writeln!(err, "apdustudio-cli: {NO_SETTINGS}.");
        return NOT_RUN;
    };
    let done = match cmd {
        PhoneCommand::List(json) => list(path, json, out),
        PhoneCommand::Forget(which) => forget(path, &which, out),
        PhoneCommand::NewIdentity => new_identity(path, out),
        PhoneCommand::Pair => pair(path, phones, input, out, err),
    };
    match done {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(err, "apdustudio-cli: {e}");
            NOT_RUN
        }
    }
}

fn list(path: &Path, as_json: bool, out: &mut dyn Write) -> Result<u8, String> {
    let s = read(path)?;
    if as_json {
        for p in &s.phones {
            let line = json(&[
                ("type", J::s("phone")),
                ("name", J::s(&phone::shown_name(&p.device))),
                ("reader", J::s(&phone::reader_name(&p.device))),
                ("fingerprint", J::s(&p.fingerprint.hex())),
                (
                    "paired",
                    J::opt(Some(p.paired.as_str()).filter(|d| !d.is_empty())),
                ),
                (
                    "last_linked",
                    J::opt(Some(p.last_linked.as_str()).filter(|d| !d.is_empty())),
                ),
            ]);
            let _ = writeln!(out, "{line}");
        }
        return Ok(PASSED);
    }
    if s.phones.is_empty() {
        let _ = writeln!(
            out,
            "No phone is paired: apdustudio-cli phone pair pairs one, as the window's Phones \
             dialog does."
        );
        return Ok(PASSED);
    }
    for (i, p) in s.phones.iter().enumerate() {
        let day = match (p.paired.as_str(), p.last_linked.as_str()) {
            ("", "") => String::new(),
            (paired, "") => format!("  paired {paired}"),
            ("", last) => format!("  last linked {last}"),
            (paired, last) => format!("  paired {paired}, last linked {last}"),
        };
        let _ = writeln!(
            out,
            "{}  {}  ({}, fingerprint {}){day}",
            i + 1,
            phone::shown_name(&p.device),
            phone::reader_name(&p.device),
            p.fingerprint.short()
        );
    }
    let _ = writeln!(
        out,
        "They are listed as readers while ApduStudio listens for phones (--phones, or the \
         window's Phones dialog), on port {}.",
        s.phone_port.unwrap_or(DEFAULT_PORT)
    );
    Ok(PASSED)
}

/// A new key and certificate, kept where the old one was: every paired phone is forgotten, as
/// none would get past the handshake of a PC it doesn't know.
fn new_identity(path: &Path, out: &mut dyn Write) -> Result<u8, String> {
    let mut s = read_to_change(path)?;
    let forgotten = std::mem::take(&mut s.phones);
    if !forgotten.is_empty() {
        write(path, &s)?;
    }
    let id = tls::Identity::renew(&tls::identity_path(path))?;
    let _ = writeln!(
        out,
        "ApduStudio has a new identity for the phones, fingerprint {}.",
        id.fingerprint.short()
    );
    if !forgotten.is_empty() {
        let _ = writeln!(
            out,
            "Forgotten, to pair again: {}. Forget this PC in their app as well.",
            names(&forgotten)
        );
    }
    Ok(PASSED)
}

fn forget(path: &Path, which: &str, out: &mut dyn Write) -> Result<u8, String> {
    let mut s = read_to_change(path)?;
    let Some(i) = pairing::find(&s.phones, which) else {
        return Err(if s.phones.is_empty() {
            format!("no phone is paired, so none is called {which}")
        } else {
            format!(
                "no paired phone is called {which}. The paired phones: {}.",
                names(&s.phones)
            )
        });
    };
    let gone = s.phones.remove(i);
    write(path, &s)?;
    let _ = writeln!(
        out,
        "{} is forgotten: it no longer gets past ApduStudio's handshake. Forget this PC in \
         the phone's app as well.",
        phone::shown_name(&gone.device)
    );
    Ok(PASSED)
}

/// Shows the pairing's code until a phone asks or the code expires, and asks the person (§4.2):
/// on a terminal only, since they compare the value the phone shows.
fn pair(
    path: &Path,
    phones: &Phones,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, String> {
    let Some(input) = input else {
        return Err(
            "pairing asks you to compare a value with the phone's screen, and to answer: run \
             apdustudio-cli phone pair in a terminal"
                .into(),
        );
    };
    let s = read_to_change(path)?;
    phones.set_paired(&s.phones);
    let listening = Listening::start(
        Bind::Network,
        s.phone_port.unwrap_or(DEFAULT_PORT),
        Some(&tls::identity_path(path)),
        phones,
        phone::serve(),
    )?;
    let offer = listening.pair()?;
    if offer.addresses.is_empty() {
        return Err(
            "this PC has no address on a local network for the phone to reach: connect it to \
             the phone's Wi-Fi network, then pair again"
                .into(),
        );
    }
    let _ = writeln!(out, "{}", pairing::qr_terminal(&offer.code_text())?);
    let _ = writeln!(
        out,
        "Scan this code with ApduStudio on the phone, within {} minutes.\n\
         ApduStudio listens on {}; its key is {}.\n{}",
        pairing::PAIRING_TIME.as_secs() / 60,
        listening.place(),
        offer.pc.short(),
        vpn_warning()
    );
    let _ = out.flush();
    // A question withdrawn while the pairing stays open (the phone stopped) waits for the
    // phone to scan the code again.
    let (ask, name, s, before) = loop {
        let ask = loop {
            tell(&listening.notes, (path, phones), err);
            match listening.asks.recv_timeout(Duration::from_millis(100)) {
                Ok(ask) => break ask,
                Err(RecvTimeoutError::Timeout) if listening.pairing_open() => {}
                Err(_) => {
                    tell(&listening.notes, (path, phones), err);
                    let why = if offer.open_now() {
                        "the pairing stopped"
                    } else {
                        "the code expired"
                    };
                    return Err(format!(
                        "{why} and no phone paired: run apdustudio-cli phone pair again"
                    ));
                }
            }
        };
        let declared = phone::shown_name(&phone::clean_name(&ask.device));
        let _ = write!(
            err,
            "{}\nPair it? [y/N] ",
            pairing::question(&ask.device, &ask.comparison)
        );
        let _ = err.flush();
        let mut line = String::new();
        let yes = matches!(input.read_line(&mut line), Ok(n) if n > 0)
            && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
        if !yes {
            ask.question.answer(None);
            tell(&listening.notes, (path, phones), err);
            let _ = writeln!(out, "{declared} isn't paired: you said no.");
            return Ok(FAILED);
        }
        // Read again: the window may have changed them meanwhile.
        let mut s = read_to_change(path)?;
        let (name, before) = pairing::keep(&mut s.phones, &ask.device, ask.fingerprint);
        if ask.question.answer(Some(name.clone())) {
            break (ask, name, s, before);
        }
        tell(&listening.notes, (path, phones), err);
        let _ = writeln!(err, "{}", pairing::withdrawn(&declared));
        if !listening.pairing_open() {
            return Err("no phone paired: run apdustudio-cli phone pair again".into());
        }
        let _ = writeln!(err, "The code stays valid: scan it again.");
    };
    write(path, &s)?;
    phones.set_paired(&s.phones);
    // The phone's connection now sends `paired`: let it go out before listening stops.
    let by = Instant::now() + Duration::from_secs(3);
    while !listening.linked(&ask.fingerprint) && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    let undone = tell(&listening.notes, (path, phones), err).contains(&ask.fingerprint);
    drop(listening);
    if undone {
        take_back(path, phones, before)?;
        // Said after what the phone's connection told: nothing paired, or paired as before.
        return Err("the phone stopped pairing: run apdustudio-cli phone pair again".into());
    }
    let _ = writeln!(
        out,
        "{} is paired: it is listed as the reader {} while ApduStudio listens for phones \
         (--phones, or the window's Phones dialog).",
        phone::shown_name(&name),
        phone::reader_name(&name)
    );
    Ok(PASSED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::phone::tls::Fingerprint;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    fn settings_with(name: &str, phones: &[(&str, u8)]) -> PathBuf {
        let path = crate::settings::tests::temp_file(name);
        let s = Settings {
            phones: phones
                .iter()
                .map(|(d, b)| Paired {
                    device: d.to_string(),
                    fingerprint: Fingerprint([*b; 32]),
                    paired: "2026-12-19".into(),
                    last_linked: String::new(),
                })
                .collect(),
            ..Settings::default()
        };
        settings::save(&path, &s).expect("saved");
        path
    }

    fn cli(line: &str, settings: Option<&Path>) -> (u8, String, String) {
        cli_with(&args(line), settings)
    }

    /// The command, its arguments as they are: one may hold a space, as a quoted one does.
    fn cli_with(args: &[String], settings: Option<&Path>) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with_phones(
            args,
            settings.map(Path::to_path_buf),
            crate::demo::system().opener(),
            &Phones::default(),
            None,
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// The person compares a value with the phone's screen and answers: on a terminal only,
    /// refused before a code is shown (§4.2).
    #[test]
    fn pairing_asks_on_a_terminal_only() {
        let path = settings_with("pair-no-terminal", &[]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = phone_command(
            PhoneCommand::Pair,
            Some(&path),
            &Phones::default(),
            None,
            &mut out,
            &mut err,
        );
        assert_eq!(code, NOT_RUN);
        let err = String::from_utf8_lossy(&err);
        assert!(
            err.contains("run apdustudio-cli phone pair in a terminal"),
            "{err}"
        );
        assert!(out.is_empty(), "no code shown");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn phone_s_commands_are_parsed() {
        let p = |l: &str| parse(&args(l));
        assert_eq!(p("phone pair"), Ok(Command::Phone(PhoneCommand::Pair)));
        assert_eq!(
            p("phone list"),
            Ok(Command::Phone(PhoneCommand::List(false)))
        );
        assert_eq!(
            p("phone list --json"),
            Ok(Command::Phone(PhoneCommand::List(true)))
        );
        assert_eq!(
            p("phone forget Pixel"),
            Ok(Command::Phone(PhoneCommand::Forget("Pixel".into())))
        );
        assert_eq!(p("phone --help"), Ok(Command::Help));
        assert_eq!(p("phone pair --help"), Ok(Command::Help));
        assert!(p("phone").is_err());
        assert!(p("phone call").is_err());
        assert!(p("phone forget").is_err());
        assert!(p("phone pair now").is_err());
        assert_eq!(
            p("phone new-identity"),
            Ok(Command::Phone(PhoneCommand::NewIdentity))
        );
        assert!(p("phone new-identity now").is_err());
    }

    /// A new identity replaces the key kept for these settings, and forgets every phone.
    #[test]
    fn a_new_identity_forgets_every_phone() {
        let path = settings_with("phone-renew", &[("Pixel 6", 0xA1), ("Pixel 7", 0x07)]);
        let key = tls::identity_path(&path);
        assert_eq!(key, path.with_file_name(tls::IDENTITY_FILE), "beside these");
        let (first, _) = tls::Identity::load_or_create(&key).unwrap();
        let (code, out, err) = cli("phone new-identity", Some(&path));
        assert_eq!(code, PASSED, "{err}");
        let now = tls::Identity::load(&key).unwrap();
        assert_ne!(now.fingerprint, first.fingerprint);
        assert!(
            out.contains(&format!("fingerprint {}.", now.fingerprint.short())),
            "{out}"
        );
        assert!(
            out.contains("Forgotten, to pair again: Pixel 6, Pixel 7."),
            "{out}"
        );
        assert!(settings::load(&path).0.phones.is_empty());
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_paired_phones_are_listed_and_one_is_forgotten() {
        let path = settings_with("phone-list", &[("Pixel 6", 0xA1), ("Pixel 6 (2)", 0x07)]);
        let (code, out, _) = cli("phone list", Some(&path));
        assert_eq!(code, PASSED);
        assert!(
            out.contains("1  Pixel 6  (Phone Pixel 6 (NFC), fingerprint A1A1 A1A1"),
            "{out}"
        );
        assert!(out.contains("paired 2026-12-19"), "{out}");
        assert!(out.contains("on port 7816"), "{out}");
        let (code, out, _) = cli("phone list --json", Some(&path));
        assert_eq!(code, PASSED);
        let line: serde_json::Value =
            serde_json::from_str(out.lines().nth(1).expect("two lines")).expect("JSON");
        assert_eq!(line["name"], "Pixel 6 (2)");
        assert_eq!(line["fingerprint"], "07".repeat(32));
        // Forgotten by number, then a name nothing matches.
        let (code, out, _) = cli("phone forget 1", Some(&path));
        assert_eq!(code, PASSED, "{out}");
        assert!(out.starts_with("Pixel 6 is forgotten"), "{out}");
        assert_eq!(settings::load(&path).0.phones.len(), 1);
        let (code, _, err) = cli("phone forget Galaxy", Some(&path));
        assert_eq!(code, NOT_RUN);
        assert!(
            err.contains("no paired phone is called Galaxy. The paired phones: Pixel 6 (2)."),
            "{err}"
        );
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The phones whose names the cleaning emptied read "Phone" and "Phone (2)" in the list,
    /// its JSON and forget's words, and forget finds them so.
    #[test]
    fn emptied_names_read_phone_and_phone_2() {
        let path = settings_with("phone-emptied", &[("", 0xA1), ("(2)", 0x07)]);
        let (code, out, _) = cli("phone list", Some(&path));
        assert_eq!(code, PASSED);
        assert!(out.contains("1  Phone  (Phone (NFC), fingerprint"), "{out}");
        assert!(
            out.contains("2  Phone (2)  (Phone (2) (NFC), fingerprint"),
            "{out}"
        );
        let (_, out, _) = cli("phone list --json", Some(&path));
        let names: Vec<serde_json::Value> = out
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("JSON"))
            .filter(|v| v["type"] == "phone")
            .map(|v| v["name"].clone())
            .collect();
        assert_eq!(names, ["Phone", "Phone (2)"]);
        let forget = |name: &str| {
            cli_with(
                &args("phone forget")
                    .into_iter()
                    .chain([name.into()])
                    .collect::<Vec<_>>(),
                Some(&path),
            )
        };
        let (code, out, _) = forget("Phone (2)");
        assert_eq!(code, PASSED, "{out}");
        assert!(out.starts_with("Phone (2) is forgotten"), "{out}");
        let (code, out, _) = forget("Phone");
        assert_eq!(code, PASSED, "{out}");
        assert!(out.starts_with("Phone is forgotten"), "{out}");
        assert!(settings::load(&path).0.phones.is_empty());
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A phone that stopped pairing as the person accepted it: its notice is said, and the
    /// yes taken back in the settings: a new phone goes, one kept before gets its entry back.
    #[test]
    fn a_yes_the_phone_did_not_hear_is_taken_back() {
        let path = settings_with("unkeep", &[("Pixel 6", 0xA1), ("Pixel 7", 0xA2)]);
        let phones = Phones::default();
        let kept = settings::load(&path).0.phones;
        phones.set_paired(&kept);
        let yes = |phone: u8| {
            let mut s = settings::load(&path).0;
            let (_, before) = pairing::keep(&mut s.phones, "Pixel 6a", Fingerprint([phone; 32]));
            write(&path, &s).unwrap();
            phones.set_paired(&s.phones);
            before
        };
        let before = yes(0xA1);
        assert_ne!(settings::load(&path).0.phones, kept);
        take_back(&path, &phones, before).unwrap();
        assert_eq!(settings::load(&path).0.phones, kept, "its entry back");
        assert!(phones.is_paired(&Fingerprint([0xA1; 32])));
        let before = yes(0xA3);
        let say = "The phone stopped pairing as you accepted it: nothing was paired.";
        let (tx, rx) = mpsc::channel();
        tx.send(Notice {
            say: Some(say.into()),
            warning: true,
            log: String::new(),
            update: None,
            undo: Some(Fingerprint([0xA3; 32])),
            forgotten: None,
            linked: None,
        })
        .unwrap();
        let mut err = Vec::new();
        assert_eq!(
            tell(&rx, (&path, &phones), &mut err),
            [Fingerprint([0xA3; 32])]
        );
        assert_eq!(String::from_utf8(err).unwrap(), format!("{say}\n"));
        take_back(&path, &phones, before).unwrap();
        assert_eq!(settings::load(&path).0.phones, kept, "the new phone gone");
        assert!(!phones.is_paired(&Fingerprint([0xA3; 32])));
        assert!(phones.is_paired(&Fingerprint([0xA2; 32])));
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A phone that forgot this PC is forgotten in the settings and among the readers (§4.4);
    /// a phone that linked keeps the day, which phone list shows (§4.3).
    #[test]
    fn a_phone_that_forgot_this_pc_is_forgotten_and_one_that_linked_keeps_the_day() {
        let path = settings_with("phone-notes", &[("Pixel 6", 0xA1), ("Pixel 7", 0xA2)]);
        let phones = Phones::default();
        phones.set_paired(&settings::load(&path).0.phones);
        let notice = |forgotten, linked| Notice {
            say: None,
            warning: false,
            log: String::new(),
            update: None,
            undo: None,
            forgotten,
            linked,
        };
        let (tx, rx) = mpsc::channel();
        tx.send(notice(None, Some(Fingerprint([0xA2; 32]))))
            .unwrap();
        tx.send(notice(Some(Fingerprint([0xA1; 32])), None))
            .unwrap();
        let mut err = Vec::new();
        assert!(tell(&rx, (&path, &phones), &mut err).is_empty());
        assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
        let kept = settings::load(&path).0.phones;
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].device, "Pixel 7");
        let today = pairing::today();
        assert_eq!(kept[0].last_linked, today);
        assert!(!phones.is_paired(&Fingerprint([0xA1; 32])));
        assert!(phones.is_paired(&Fingerprint([0xA2; 32])));
        let (code, out, _) = cli("phone list", Some(&path));
        assert_eq!(code, PASSED);
        assert!(
            out.starts_with(&format!(
                "1  Pixel 7  (Phone Pixel 7 (NFC), fingerprint A2A2 A2A2 A2A2 A2A2)  paired \
                 2026-12-19, last linked {today}\n"
            )),
            "{out}"
        );
        let (_, out, _) = cli("phone list --json", Some(&path));
        assert!(
            out.contains(&format!("\"last_linked\":\"{today}\"")),
            "{out}"
        );
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A phone that forgot this PC is no longer a reader at once, even when the settings
    /// can't be changed: the person is told they still keep it.
    #[test]
    fn a_phone_that_forgot_this_pc_is_no_reader_even_when_the_settings_can_t_change() {
        let path = settings_with("phone-forgot-newer", &[("Pixel 6", 0xA1)]);
        let phones = Phones::default();
        phones.set_paired(&settings::load(&path).0.phones);
        // Written by a newer version: not changed.
        let text = std::fs::read_to_string(&path).unwrap();
        let (this, newer) = (settings::VERSION, settings::VERSION + 1);
        let newer_text = text.replace(&format!("version = {this}"), &format!("version = {newer}"));
        assert_ne!(newer_text, text, "a phone makes the file this version's");
        std::fs::write(&path, newer_text).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let mut err = Vec::new();
        let n = Notice {
            say: None,
            warning: false,
            log: String::new(),
            update: None,
            undo: None,
            forgotten: Some(Fingerprint([0xA1; 32])),
            linked: None,
        };
        keep(&path, &phones, &n, &mut err);
        assert!(!phones.is_paired(&Fingerprint([0xA1; 32])));
        let err = String::from_utf8_lossy(&err);
        assert!(
            err.starts_with(
                "apdustudio-cli: the phone that forgot this PC is forgotten until this run ends, \
                 but the settings still keep it ("
            ),
            "{err}"
        );
        assert!(
            err.contains("written by a newer version of ApduStudio"),
            "{err}"
        );
        assert!(err
            .trim_end()
            .ends_with("apdustudio-cli phone forget forgets it there."));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn phones_need_the_settings_and_phones_isn_t_for_agents() {
        let (code, _, err) = cli("phone list", None);
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("no settings folder here"), "{err}");
        let (code, _, err) = cli("mcp --phones", None);
        assert_eq!(code, USAGE_ERROR);
        assert!(err.contains("through ApduStudio's window"), "{err}");
        // Nothing paired: --phones says how to pair, and doesn't listen.
        let path = settings_with("phones-none", &[]);
        let (code, _, err) = cli("readers --phones", Some(&path));
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("no phone is paired"), "{err}");
        assert!(!err.contains("no PC/SC reader"), "said once: {err}");
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
