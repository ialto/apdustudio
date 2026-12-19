// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Phones in a terminal (`reader::phone`): `--phones` listens for the paired ones while
//! `readers`, `send` or `run` works; `phone pair`, `phone list` and `phone forget` keep the
//! paired phones in the window's settings. Not for `mcp`: an agent reaches phones through the
//! window, which holds the listener and shows it.
//!
//! The settings are read again before each change and written at once, as the window does
//! for its phones: the two may change them in turn.

use std::sync::mpsc::RecvTimeoutError;

use super::*;
use crate::reader::phone::listener::{Bind, Listening, DEFAULT_PORT};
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
        (Some("pair"), [a, ..]) => return Err(format!("phone pair takes no argument: {a}")),
        (Some("list"), [a, ..]) => return Err(format!("phone list takes --json only: {a}")),
        (Some("forget"), _) => {
            return Err(
                "phone forget takes one phone: its name, or its number in phone list".into(),
            )
        }
        (Some(other), _) => {
            return Err(format!(
                "phone's commands are pair, list and forget: {other}"
            ))
        }
        (None, _) => return Err("phone needs a command: pair, list or forget".into()),
    };
    Ok(Command::Phone(cmd))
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
        .map(|p| p.device.as_str())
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
    let listening = Listening::start(
        Bind::Network,
        s.phone_port.unwrap_or(DEFAULT_PORT),
        Some(&tls::identity_path(path)),
        phones,
        phone::serve(),
    )?;
    let _ = writeln!(
        err,
        "Listening for phones on port {} (paired: {}).",
        listening.port(),
        names(&s.phones)
    );
    let linked = || phones.shown().iter().any(|p| p.linked);
    if !linked() {
        let _ = writeln!(
            err,
            "Waiting for a paired phone to link, {} s at most: open ApduStudio on the phone.",
            LINK_WAIT.as_secs()
        );
        let end = Instant::now() + LINK_WAIT;
        while !linked() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        if !linked() {
            let _ = writeln!(
                err,
                "No phone linked: its reader is listed, unavailable, until it does."
            );
        }
    }
    Ok(listening)
}

/// Runs `phone pair`, `phone list` or `phone forget`.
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
                ("name", J::s(&p.device)),
                ("reader", J::s(&phone::reader_name(&p.device))),
                ("fingerprint", J::s(&p.fingerprint.hex())),
                (
                    "paired",
                    J::opt(Some(p.paired.as_str()).filter(|d| !d.is_empty())),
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
        let day = if p.paired.is_empty() {
            String::new()
        } else {
            format!("  paired {}", p.paired)
        };
        let _ = writeln!(
            out,
            "{}  {}  ({}, certificate {}){day}",
            i + 1,
            p.device,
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
        gone.device
    );
    Ok(PASSED)
}

/// Shows the pairing's code until a phone asks or the code expires, and asks the person.
fn pair(
    path: &Path,
    phones: &Phones,
    mut input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, String> {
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
    let code = offer.code_text();
    let _ = writeln!(out, "{}", pairing::qr_terminal(&code)?);
    let addresses: Vec<String> = offer.addresses.iter().map(|a| a.to_string()).collect();
    let _ = writeln!(
        out,
        "Scan this code with ApduStudio on the phone, within {} minutes.\n\
         ApduStudio listens on {}, port {}; its certificate is {}.\n\
         The code, to type if the phone can't scan it:\n{code}",
        pairing::PAIRING_TIME.as_secs() / 60,
        addresses.join(", "),
        offer.port,
        offer.pc.short()
    );
    let _ = out.flush();
    loop {
        match listening.asks.recv_timeout(Duration::from_millis(100)) {
            Ok(ask) => {
                // Read again: the window may have changed them meanwhile.
                let mut s = read_to_change(path)?;
                let shown = pairing::unique_name(&ask.device, &s.phones);
                let Some(input) = input.as_mut() else {
                    let _ = ask.answer.send(false);
                    return Err(format!(
                        "{shown} asks to pair, and there is no terminal to say yes: run \
                         apdustudio-cli phone pair in a terminal"
                    ));
                };
                let _ = write!(
                    err,
                    "Pair {shown}? It will be able to act as a reader for ApduStudio. \
                     Certificate {}. [y/N] ",
                    ask.fingerprint.short()
                );
                let _ = err.flush();
                let mut line = String::new();
                let yes = matches!(input.read_line(&mut line), Ok(n) if n > 0)
                    && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
                if !yes {
                    let _ = ask.answer.send(false);
                    let _ = writeln!(out, "{shown} isn't paired.");
                    return Ok(FAILED);
                }
                let name = pairing::add(&mut s.phones, &ask.device, ask.fingerprint);
                write(path, &s)?;
                phones.set_paired(&s.phones);
                let _ = ask.answer.send(true);
                let _ = writeln!(
                    out,
                    "{name} is paired: it is listed as the reader {} while ApduStudio listens \
                     for phones (--phones, or the window's Phones dialog).",
                    phone::reader_name(&name)
                );
                return Ok(PASSED);
            }
            Err(RecvTimeoutError::Timeout) if listening.pairing_open() => {}
            Err(_) => {
                return Err(
                    "the code expired and no phone paired: run apdustudio-cli phone \
                            pair again"
                        .into(),
                )
            }
        }
    }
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
                })
                .collect(),
            ..Settings::default()
        };
        settings::save(&path, &s).expect("saved");
        path
    }

    fn cli(line: &str, settings: Option<&Path>) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with_phones(
            &args(line),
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
    }

    #[test]
    fn the_paired_phones_are_listed_and_one_is_forgotten() {
        let path = settings_with("phone-list", &[("Pixel 6", 0xA1), ("Pixel 6 (2)", 0x07)]);
        let (code, out, _) = cli("phone list", Some(&path));
        assert_eq!(code, PASSED);
        assert!(
            out.contains("1  Pixel 6  (Phone Pixel 6 (NFC), certificate A1A1 A1A1"),
            "{out}"
        );
        assert!(out.contains("paired 2026-12-19"), "{out}");
        assert!(out.contains("on port 47400"), "{out}");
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
        if let Some(dir) = path.parent().and_then(Path::parent) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
