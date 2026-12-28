// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli`: runs a script without a window, for scripts, test benches and agents. It
//! prints the run's report as it goes (or JSON lines with `--json`) and ends with an exit code
//! a script can test: 0 when no command or check failed (a warning doesn't fail a run), 1 when
//! one failed, 2 when the run couldn't start, 3 when a JavaScript script stopped on an error of
//! its own, 64 for a mistake in the command line. It uses the same runner as the window, so a
//! script passes or fails in both alike.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::card;
use crate::decode;
use crate::journal::Journal;
use crate::js::decoders::{Decoders, Job, Out, Tree};
use crate::js::engine::{self, Options};
use crate::js::host::{
    self, End, Exchange, Failure, Field, Host, Kind, Meta, Note, Outgoing, ReaderInfo, Reconnect,
    Value, View,
};
use crate::js::readers::{self, Conn, Readers};
use crate::js::session::{tree_text, Session};
use crate::mcp::Cancel;
use crate::reader::phone::Phones;
use crate::reader::{self, CardLink, CardSystem, Disp, Origin, Proto, Share, SystemOpener};
use crate::runner::{
    self, AtrCheck, Done, ExchangeRecord, Judge, Numbers, Outcome, Run, Step, Summary,
};
use crate::scenario::hex_spaced as hex;
use crate::scenario::is_js;
use crate::scenario::{self, Target};

mod args;
mod init;
mod json;
mod phones;
mod run;
mod terminal;
mod watch;

use args::*;
pub use init::DTS;
use init::*;
use json::*;
use phones::*;
use run::*;
use terminal::*;
use watch::*;

/// No command or check failed; some commands may have a warning status word
/// (`runner::Mark::Warning`).
pub const PASSED: u8 = 0;
/// At least one command or check failed (an unexpected answer, an error status word with no
/// answer expected, no answer at all, a skipped command, a failed `expect`).
pub const FAILED: u8 = 1;
/// The run couldn't start: no service, no reader, no card, an unreadable file, another ATR, a
/// parameter with no value.
pub const NOT_RUN: u8 = 2;
/// The script stopped on an error of its own: an exception, a question with no answer, the
/// time limit (`--timeout`).
pub const SCRIPT_ERROR: u8 = 3;
/// The command line is wrong.
pub const USAGE_ERROR: u8 = 64;

pub const USAGE: &str = "\
Runs ApduStudio scripts (.apdu and .js files) from a terminal or another program.

Usage:
  apdustudio-cli run FILE [options]   Run a script on the card in a reader
  apdustudio-cli send APDU... [options]
                                      Send commands in hex, each one argument
                                      (\"00 A4 00 00 02 3F 00\"), as a script would:
                                      the options of run, but those for .js and --watch
  apdustudio-cli readers [--json]     List the readers, and the card in each
  apdustudio-cli mcp [options]        Serve an agent (Claude Code, any MCP client) on
                                      standard input and output: its tools send
                                      commands, run scripts and evaluate JavaScript
  apdustudio-cli init [DIR] [--lib LIB]...
                                      Write apdustudio.d.ts and jsconfig.json in DIR
                                      (default: here), for an editor to check .js scripts;
                                      --lib: where it finds the libraries' modules
  apdustudio-cli phone pair           Show a code for a phone to scan, and pair it as a
                                      contactless reader once you say yes
  apdustudio-cli phone list [--json]  List the paired phones
  apdustudio-cli phone forget PHONE   Forget a paired phone: its name or its number
  apdustudio-cli phone new-identity   A new key and certificate for this PC, if its key may
                                      have leaked: every paired phone is forgotten
  apdustudio-cli --help | --version

Add --demo to any command to use simulated readers, a card's, a SAM's and a phone's,
instead of PC/SC. Add --phones to readers, send or run to listen for the paired phones
while it works: each is a reader after PC/SC's (\"Phone Pixel 6 (NFC)\") once it links.
ApduStudio listens on the local network only then; an agent reaches phones through the
window's Phones dialog.

Options of run:
  --reader R           The reader: its name, part of its name, or its number in
                       the readers list (default: the first reader)
  --reader ALIAS=R     The reader of an alias of a JavaScript script's meta.readers
                       (asked when missing); its first alias is the connected card
  --iterations N       Run the script N times (default 1)
  --share MODE         shared (default) or exclusive
  --protocol P         any (default), t0 or t1
  --follow-up          Send GET RESPONSE after 61xx, and the command again with the
                       right Le after 6Cxx; the whole answer is compared
  --no-atr-check       Run even if the card's ATR isn't the script's atr: line
  --log FILE           Write the log, in the window's format, to FILE
  --disconnect D       leave (default), reset or unpower the card at the end
  --json               Write the run as JSON lines (exchanges, messages, checks,
                       files, summary) instead of the report
  --timeout SECONDS    Stop the run after that time (exit code 3), a command the reader
                       hasn't answered too
  --decoder MODULE     A JavaScript module that decodes every exchange (a file, from
                       here, or a path in the library folders); those set in the window
                       follow
  --no-decoders        Not the decoders set in the window
  --lib DIR            A library folder, for imports such as \"mycards/records.js\";
                       those set in the window follow
  --watch              Run again each time the script, or a module it imports, is
                       saved; Ctrl+C ends (the log holds the last run)

Options of run for JavaScript scripts (.js):
  --param NAME=VALUE   A parameter's value, or a question's answer
  --out DIR            The output folder (default: out/ beside the script)
  --allow-read PATH    Let the script read PATH (a file, or a folder and its files)
  --allow-write PATH   Let the script write PATH
  --no-input           Never ask: a value that isn't given takes its default, else
                       stops the run

Options of mcp:
  --allow CMD          Let these commands go too, besides those that read (SELECT,
                       READ BINARY, READ RECORD, GET DATA, GET CHALLENGE, GET RESPONSE,
                       and those the libraries declare in apdustudio.json once trusted):
                       CLA and INS, then P1 and P2 if they matter, ? for any hex digit
                       (\"80 60\", \"8? D6 ?? 01\"); repeatable
  --dangerously-allow-all-commands
                       Let every command go, one that writes, verifies a PIN or
                       authenticates too: the agent is told so; a wrong PIN or key
                       counts against the card's tries, and can block it
  --no-window          Serve here even when ApduStudio's window is open (--demo too)
  --lib, --decoder, --no-decoders, --allow-read, --allow-write
                       As for run
When ApduStudio's window is open, the agent works there, with its connection,
library folders and decoders: the person sees its exchanges and approves the
commands that don't only read; the options above don't apply. A window started
with --demo doesn't serve agents.

With no expected answer, a command fails on an error status word (64xx to 6Fxx)
and has a warning on 62xx, 63xx or a status word outside ISO/IEC 7816-4.

Exit codes: 0 no command or check failed (warnings don't fail a run), 1 a command
or a check failed, 2 the run couldn't start (a .apdu script with a mistake too), 3
a JavaScript script stopped on an error of its own, while it loads (a syntax
error) as while it runs, 64 the command line is wrong.
";

/// Runs the command line `args` (without the program's name) on the smart card service that
/// `open` gives, without the window's settings. Questions are read from `input` (None: no
/// terminal to ask); the report goes to `out`, questions, progress and errors to `err`.
/// Returns the exit code.
pub fn main(
    args: &[String],
    open: SystemOpener,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    main_with_settings(args, None, open, input, out, err)
}

/// As `main`, with the window's settings file (`settings::default_path`): its library folders,
/// decoders and trusted reading commands follow those of the command line.
pub fn main_with_settings(
    args: &[String],
    settings: Option<PathBuf>,
    open: SystemOpener,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    main_with_phones(args, settings, open, &Phones::default(), input, out, err)
}

/// As `main_with_settings`, with the phones `open` lists after PC/SC's readers
/// (`reader::phone::opener`): `--phones` listens for the paired ones while the command works,
/// and `phone` pairs them.
pub fn main_with_phones(
    args: &[String],
    settings: Option<PathBuf>,
    open: SystemOpener,
    phones: &Phones,
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let (args, listen) = take_flag(args);
    let mut cmd = match parse(&args) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "apdustudio-cli: {e}\nSee apdustudio-cli --help.");
            return USAGE_ERROR;
        }
    };
    let usage = |err: &mut dyn Write, e: &str| {
        let _ = writeln!(err, "apdustudio-cli: {e}\nSee apdustudio-cli --help.");
        USAGE_ERROR
    };
    match &cmd {
        Command::Mcp(..) if listen => {
            return usage(
                err,
                "--phones isn't for mcp: an agent reaches phones through ApduStudio's window, \
                 which listens for them (its Phones dialog) and shows the person what goes to \
                 the card",
            )
        }
        Command::Phone(_) | Command::Init(..) if listen => {
            return usage(err, "--phones is for readers, send and run")
        }
        _ => {}
    }
    // Listening until the command ends, when this is dropped.
    let _listening = if listen && matches!(cmd, Command::Readers(_) | Command::Run(_)) {
        match phones::listen(settings.as_deref(), phones, err) {
            Ok(l) => Some(l),
            Err(e) => {
                let _ = writeln!(err, "apdustudio-cli: {e}");
                return NOT_RUN;
            }
        }
    } else {
        None
    };
    if let Command::Run(a) | Command::Mcp(a, _) = &mut cmd {
        a.settings = settings.clone();
    }
    match cmd {
        Command::Phone(p) => phone_command(p, settings.as_deref(), phones, input, out, err),
        Command::Help => {
            let _ = write!(out, "{USAGE}");
            PASSED
        }
        Command::Version => {
            let _ = writeln!(
                out,
                "apdustudio-cli {} ({})",
                crate::app::APP_VERSION,
                crate::app::build_label()
            );
            PASSED
        }
        Command::Readers(json) => list_readers(&open, json, out, err),
        Command::Init(dir, libs) => match init(&dir, &libs) {
            Ok((written, kept)) => {
                for f in written {
                    let _ = writeln!(out, "wrote {}", f.display());
                }
                if let Some(cfg) = kept.filter(|_| !libs.is_empty()) {
                    let _ = writeln!(
                        out,
                        "kept {}: for the editor to find the libraries' modules, its \
                         compilerOptions.paths lists them: \"*\": [\"LIB/*\"]",
                        cfg.display()
                    );
                }
                PASSED
            }
            Err(e) => {
                let _ = writeln!(err, "apdustudio-cli: {e}");
                NOT_RUN
            }
        },
        Command::Mcp(a, s) => mcp::serve_stdio(*a, s, open, err),
        Command::Run(a) if a.watch => watch(&a, &open, input, out, err, &mut wait_for_change),
        Command::Run(a) => run_once(&a, &open, input, out, err, &mut Vec::new()),
    }
}

/// Runs the script once and returns its exit code; `files` gets the files of the modules it
/// imports.
fn run_once(
    a: &RunArgs,
    open: &SystemOpener,
    input: Option<&mut (dyn BufRead + '_)>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    files: &mut Vec<PathBuf>,
) -> u8 {
    let ran = if is_js(&a.file) {
        run_js(a, open, input, out, err, files)
    } else {
        run(a, open, out)
    };
    match ran {
        Ok(code) => code,
        Err(e) => {
            if a.json {
                // As every run: an error line, then the summary.
                let line = json(&[
                    ("type", J::s("error")),
                    ("message", J::s(&e)),
                    ("exit", J::I(NOT_RUN as i64)),
                ]);
                let _ = writeln!(out, "{line}");
                let none = Summary::default();
                let _ = writeln!(out, "{}", summary_json(&none, Some(&e), NOT_RUN));
            }
            let _ = writeln!(err, "apdustudio-cli: {e}");
            NOT_RUN
        }
    }
}

pub(crate) mod mcp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    /// A script of its own, in the system's temporary folder: `body` after the header.
    fn scenario_file(name: &str, body: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdu-studio-cli-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.apdu");
        let text = format!("{} {}\n{body}", scenario::HEADER, scenario::VERSION);
        std::fs::write(&p, text).expect("write the script");
        p
    }

    fn cli(f: &FakeSystem, line: &[String]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main(line, f.opener(), None, &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    const READER: &str = "Test Reader 0";
    const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];

    #[test]
    fn the_command_line_is_read_or_refused() {
        assert_eq!(parse(&args("")), Ok(Command::Help));
        assert_eq!(parse(&args("--version")), Ok(Command::Version));
        assert_eq!(parse(&args("readers")), Ok(Command::Readers(false)));
        assert_eq!(parse(&args("readers --json")), Ok(Command::Readers(true)));
        assert!(parse(&args("readers --all")).is_err());
        let Ok(Command::Run(a)) = parse(&args(
            "run t.apdu --reader 1 --iterations 3 --share exclusive --protocol T1 --follow-up \
             --no-atr-check --log out.log --disconnect unpower",
        )) else {
            panic!("not read");
        };
        assert_eq!(a.file, PathBuf::from("t.apdu"));
        assert_eq!(a.reader.as_deref(), Some("1"));
        assert_eq!(
            (a.iterations, a.share, a.proto, a.disconnect),
            (3, Share::Exclusive, Proto::T1, Disp::PowerDown)
        );
        assert!(a.follow_up && !a.check_atr);
        let spaced: Vec<String> = args(
            "mcp --lib libs --decoder d.js --allow-read data --dangerously-allow-all-commands --no-window \
             --allow 80_60 --allow 8?_D6_??_01",
        )
        .into_iter()
        .map(|a| a.replace('_', " "))
        .collect();
        let Ok(Command::Mcp(a, s)) = parse(&spaced) else {
            panic!("mcp not read");
        };
        assert_eq!(a.libs, [PathBuf::from("libs")]);
        assert_eq!(a.decoders, ["d.js"]);
        assert_eq!(a.allow_read, [PathBuf::from("data")]);
        assert_eq!(
            s,
            Serving {
                all: true,
                allow: vec!["80 60".into(), "8? D6 ?? 01".into()],
                no_window: true
            }
        );
        assert_eq!(
            parse(&args("mcp")),
            Ok(Command::Mcp(
                Box::new(RunArgs::new(PathBuf::new())),
                Serving::default()
            ))
        );
        for help in [
            "run --help",
            "run x.apdu -h",
            "init --help",
            "mcp --help",
            "readers -h",
        ] {
            assert_eq!(parse(&args(help)), Ok(Command::Help), "{help}");
        }
        for bad in [
            "init --frobnicate",
            "mcp --allow 80",
            "mcp --allow 80??",
            "run",
            "run a.apdu b.apdu",
            "run a.apdu --iterations 0",
            "run a.apdu --share direct",
            "run a.apdu --reader",
            "run a.apdu --frobnicate",
            "explode",
            "readers now",
            "mcp --frobnicate",
            "mcp now",
            "mcp --lib",
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
    }

    /// `send` runs the commands given as a script of their own, with the options of run.
    #[test]
    fn send_runs_the_commands_given() {
        let Ok(Command::Run(a)) = parse(&args("send 00B2010C00 --follow-up --reader 1")) else {
            panic!("send isn't read");
        };
        assert_eq!(a.sent, ["00B2010C00"]);
        assert!(a.follow_up);
        assert_eq!(a.reader.as_deref(), Some("1"));
        for (bad, why) in [
            ("send", "send needs a command"),
            ("send 00 A4", "4 bytes at least"),
            ("send 00A4040G", "not a command in hex"),
            (
                "send 00A40400 --param a=1",
                "send takes the options of run, but",
            ),
            (
                "send 00A40400 --watch",
                "send takes the options of run, but",
            ),
            (
                "send 00A40400 --reader sam=1",
                "send takes the options of run, but",
            ),
        ] {
            let e = parse(&args(bad)).expect_err(bad);
            assert!(e.contains(why), "{bad}: {e}");
        }

        let f = FakeSystem::with_card("Test Reader 0", &[0x3B, 0x02, 0x14, 0x50]);
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
        f.answer(&[0x00, 0xB2, 0x01, 0x0C, 0x00], &[0x6A, 0x83]);
        let line = vec![
            "send".to_string(),
            "00 A4 00 00 02 3F 00".to_string(),
            "00B2010C00".to_string(),
        ];
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let code = main(&line, f.opener(), None, &mut o, &mut e);
        let (o, e) = (String::from_utf8_lossy(&o), String::from_utf8_lossy(&e));
        assert_eq!(code, FAILED, "{o}{e}");
        assert!(o.contains("Run of the command line, 1 iteration"), "{o}");
        assert!(
            o.contains("    card    00 A4 00 00 02 3F 00\n    answer  90 00"),
            "{o}"
        );
        assert!(
            o.contains("    failed  SW 6A83, an error: Record not found"),
            "{o}"
        );
        assert!(o.contains("Result: 2 commands, 1 passed, 1 failed"), "{o}");
        // Typed by the person; the terminal counts its exchanges from 1 (phone link §9.5).
        let person = |exchange| reader::Sender {
            origin: Origin::Person,
            exchange,
            within: None,
            cleared: None,
        };
        assert_eq!(f.senders(), [person(1), person(2)]);
    }

    #[test]
    fn readers_are_picked_by_name_number_or_part_of_the_name() {
        let r: Vec<String> = ["ACME Contact 0", "ACME Contactless 0", "Other SAM 1"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick_reader(&r, None), Ok("ACME Contact 0".into()));
        assert_eq!(pick_reader(&r, Some("2")), Ok("Other SAM 1".into()));
        assert_eq!(
            pick_reader(&r, Some("contact")),
            Err("More than one reader matches \"contact\": 0 ACME Contact 0, 1 ACME Contactless 0. \
                 Name it in full, or give its number."
                .into())
        );
        assert_eq!(
            pick_reader(&r, Some("ACME Contact 0")),
            Ok("ACME Contact 0".into())
        );
        assert_eq!(
            pick_reader(&r, Some("contactless")),
            Ok("ACME Contactless 0".into())
        );
        // The readers are listed, to choose from.
        assert_eq!(
            pick_reader(&r, Some("7")),
            Err(
                "No reader matches \"7\". The readers: 0 ACME Contact 0, 1 ACME Contactless 0, \
                 2 Other SAM 1."
                    .into()
            )
        );
        assert!(pick_reader(&r, Some("nothing")).is_err());
        assert!(pick_reader(&[], None).is_err());
        assert_eq!(
            pick_reader(&[], Some("x")),
            Err("No reader matches \"x\": there is no reader.".into())
        );
    }

    #[test]
    fn a_run_that_passes_exits_0_and_one_that_fails_exits_1() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
        f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x02], &[0x6A, 0x82]);
        let good = scenario_file(
            "good",
            "atr: 3B021450\n\nstep: MF\ncard: 00A40000023F00\nexpect: 9000\n",
        );
        let (code, out, err) = cli(
            &f,
            &[
                "run".into(),
                good.display().to_string(),
                "--iterations".into(),
                "2".into(),
            ],
        );
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains(&format!("Reader: {READER}")), "{out}");
        assert!(
            out.contains("Result: 2 commands, 2 passed, 0 failed"),
            "{out}"
        );
        assert!(f.sent().contains(&Sent::Disconnect(Disp::Leave)));
        let bad = scenario_file(
            "bad",
            "card: 00A40000023F00\nexpect: 9000\ncard: 00B0000002\nexpect: 9000\n",
        );
        let (code, out, _) = cli(&f, &["run".into(), bad.display().to_string()]);
        assert_eq!(code, FAILED, "{out}");
        assert!(
            out.contains("Result: 2 commands, 1 passed, 1 failed"),
            "{out}"
        );
        // With nothing expected, an error status word fails the run; a warning doesn't.
        f.answer(&[0x00, 0xB0, 0x00, 0x01, 0x02], &[0x62, 0x82]);
        let error = scenario_file("error", "card: 00B0000002\n");
        let (code, out, _) = cli(&f, &["run".into(), error.display().to_string()]);
        assert_eq!(code, FAILED, "{out}");
        assert!(out.contains("SW 6A82, an error"), "{out}");
        let warning = scenario_file("warning", "card: 00B0000102\n");
        let (code, out, _) = cli(&f, &["run".into(), warning.display().to_string()]);
        assert_eq!(code, PASSED, "{out}");
        assert!(
            out.contains("Result: 1 command, 0 passed, 1 warning, 0 failed"),
            "{out}"
        );
        for p in [good, bad, error, warning] {
            if let Some(d) = p.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    /// --timeout ends a run whose command the reader never answers, as it ends one that loops,
    /// and says which command waits and what ends it.
    #[test]
    fn the_time_limit_ends_a_command_the_reader_never_answers() {
        let f = FakeSystem::with_card(READER, &ATR);
        let apdu = scenario_file("hang", "card: 00B0000002\nexpect: 9000\n");
        let js = js_file(
            "hang",
            "import { reader } from \"apdustudio\";\n\
             export default function () { reader().send(\"00 B0 00 00 02\"); }\n",
        );
        for p in [&apdu, &js] {
            f.hang_on(&[0x00, 0xB0, 0x00, 0x00, 0x02]);
            let t = Instant::now();
            let (got, out, err) = run_line(&f, p, "--timeout 0.3");
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
            assert_eq!(got, SCRIPT_ERROR, "{out}{err}");
            assert!(out.contains("passed its time limit"), "{out}");
            assert!(
                out.contains("The reader didn't answer in "),
                "{}: {out}{err}",
                p.display()
            );
            assert!(
                out.contains("taking the card out, or unplugging the reader, ends it"),
                "{out}"
            );
            f.release();
        }
        for p in [apdu, js] {
            if let Some(d) = p.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn a_run_that_cannot_start_exits_2_and_says_why() {
        let f = FakeSystem::with_card(READER, &ATR);
        let other = scenario_file("atr", "atr: 3B00\ncard: 00A40000023F00\n");
        let (code, _, err) = cli(&f, &["run".into(), other.display().to_string()]);
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("isn't the script's"), "{err}");
        assert!(
            !f.sent().iter().any(|s| matches!(s, Sent::Transmit(_))),
            "nothing was sent to the card"
        );
        // With --no-atr-check it runs.
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
        let (code, _, _) = cli(
            &f,
            &[
                "run".into(),
                other.display().to_string(),
                "--no-atr-check".into(),
            ],
        );
        assert_eq!(code, PASSED);
        let (code, _, err) = cli(&f, &args("run no-such-file.apdu"));
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("can't read no-such-file.apdu"), "{err}");
        // A mistake in the script names its line, and nothing is sent.
        let sent = f.sent().len();
        let broken = scenario_file("broken", "card: 00A4\ncrad: 00\n");
        let (code, _, err) = cli(&f, &["run".into(), broken.display().to_string()]);
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("line 3: unknown keyword"), "{err}");
        assert_eq!(f.sent().len(), sent);
        if let Some(d) = broken.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
        let (code, _, err) = cli(
            &f,
            &[
                "run".into(),
                other.display().to_string(),
                "--reader".into(),
                "nothing".into(),
            ],
        );
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("No reader matches"), "{err}");
        let (code, _, err) = cli(&f, &args("run"));
        assert_eq!(code, USAGE_ERROR);
        assert!(
            err.contains(
                "run needs a script (.apdu or .js file)
See apdustudio-cli --help."
            ),
            "{err}"
        );
        if let Some(d) = other.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// A JavaScript script of its own, in the system's temporary folder.
    fn js_file(name: &str, source: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdu-studio-cli-js-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.js");
        std::fs::write(&p, source).expect("write the script");
        p
    }

    fn run_line(f: &FakeSystem, script: &Path, rest: &str) -> (u8, String, String) {
        let mut line = vec!["run".to_string(), script.display().to_string()];
        line.extend(args(rest));
        cli(f, &line)
    }

    /// The window's settings follow the command line: its library folders after --lib's, its
    /// decoders after --decoder's (none with --no-decoders). Without them (`main`), nothing of
    /// the machine's is read.
    #[test]
    fn the_window_s_settings_follow_the_command_line() {
        let base =
            std::env::temp_dir().join(format!("apdu-studio-cli-{}-saved", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (lib1, lib2) = (base.join("lib1"), base.join("lib2"));
        for d in [&lib1, &lib2] {
            std::fs::create_dir_all(d).expect("a library folder");
        }
        std::fs::write(lib1.join("one.js"), "export const one = 1;\n").expect("one.js");
        // --lib comes first: this one.js isn't the one imported.
        std::fs::write(lib2.join("one.js"), "export const one = 100;\n").expect("one.js");
        std::fs::write(lib2.join("two.js"), "export const two = 2;\n").expect("two.js");
        std::fs::write(
            lib2.join("saved-decoder.js"),
            "export function decode(e) { return { name: \"Saved\", value: e.data.length }; }\n",
        )
        .expect("the decoder");
        let settings = base.join("ApduStudio.toml");
        crate::settings::save(
            &settings,
            &crate::settings::Settings {
                libraries: vec![lib2.clone()],
                decoders: vec!["saved-decoder.js".into()],
                ..Default::default()
            },
        )
        .expect("the settings");
        let script = base.join("t.js");
        std::fs::write(
            &script,
            "import { reader } from \"apdustudio\";\nimport { one } from \"one.js\";\n\
             import { two } from \"two.js\";\nexport default function () {\n  \
             console.log(`sum ${one + two}`);\n  reader().send(\"00 84 00 00 08\");\n}\n",
        )
        .expect("the script");
        let f = FakeSystem::with_card("Test Reader 0", &[0x3B, 0x02, 0x14, 0x50]);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        let run = |extra: &[&str], settings: Option<PathBuf>| {
            let mut line = vec!["run".to_string(), script.display().to_string()];
            line.extend([
                "--lib".to_string(),
                lib1.display().to_string(),
                "--json".into(),
            ]);
            line.extend(extra.iter().map(|s| s.to_string()));
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let code = main_with_settings(&line, settings, f.opener(), None, &mut o, &mut e);
            let o = String::from_utf8_lossy(&o).into_owned() + &String::from_utf8_lossy(&e);
            (code, o)
        };

        let (code, out) = run(&[], Some(settings.clone()));
        assert_eq!(code, PASSED, "{out}");
        assert!(out.contains(r#""text":"sum 3""#), "{out}");
        assert!(
            out.contains(r#""type":"decoded""#) && out.contains(r#""Saved""#),
            "{out}"
        );

        let (code, out) = run(&["--no-decoders"], Some(settings.clone()));
        assert_eq!(code, PASSED, "{out}");
        assert!(!out.contains(r#""type":"decoded""#), "{out}");

        // Without the settings, two.js is in no library folder.
        let (code, out) = run(&[], None);
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("two.js"), "{out}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A file field's default isn't a file the script may read when no person chose it; one
    /// given on the command line is.
    #[test]
    fn a_file_no_person_chose_is_read_only_where_allowed() {
        let f = FakeSystem::with_card(READER, &ATR);
        let outside = js_file("secret", "");
        let secret = outside.with_file_name("secret.txt");
        std::fs::write(&secret, "top secret").unwrap();
        let p = js_file(
            "default-file",
            &format!(
                "import {{ prompt }} from \"apdustudio/ui\";\nimport {{ readText }} from \"apdustudio/fs\";\n\
                 export default function () {{ console.log(readText(prompt(\"File\", {{ name: \"f\", type: \"file\", default: {:?} }}))); }}\n",
                secret.display().to_string()
            ),
        );
        let (code, out, _) = run_line(&f, &p, "--no-input");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("isn't allowed"), "{out}");
        assert!(!out.contains("top secret"), "{out}");
        let (code, out, _) = run_line(&f, &p, &format!("--param f={}", secret.display()));
        assert_eq!(code, PASSED, "{out}");
        assert!(out.contains("log     top secret"), "{out}");
        for s in [p, outside] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    const CHALLENGE: &str = r#"
import { reader, apdu, expect } from "apdustudio";
export const meta = { description: "A challenge" };
export const params = { length: { type: "number", min: 1, max: 8 } };
export default function ({ length }) {
  const r = reader().send(apdu(0x00, 0x84, 0x00, 0x00, null, length), { step: "Challenge" }).expect("90 00");
  expect(r.data).toHaveLength(length);
  console.log("challenge", r.data);
}
"#;

    #[test]
    fn a_javascript_run_exits_with_its_result() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        f.answer(&[0x00, 0x84, 0x00, 0x00, 0x04], &[0x6D, 0x00]);
        let p = js_file("challenge", CHALLENGE);
        let (code, out, err) = run_line(&f, &p, "--param length=8");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains("[1] Challenge"), "{out}");
        assert!(
            out.contains("log     challenge 01 02 03 04 05 06 07 08"),
            "{out}"
        );
        assert!(out.contains("Checks: 1, 1 passed, 0 failed"), "{out}");
        // A failed expectation: 1.
        let (code, out, _) = run_line(&f, &p, "--param length=4");
        assert_eq!(code, FAILED, "{out}");
        assert!(
            out.contains(
                "failed  SW 6D00, expected 9000 (Instruction code not supported or invalid)"
            ),
            "{out}"
        );
        // A parameter with no value and nobody to ask: 2; a wrong one too.
        let (code, _, err) = run_line(&f, &p, "");
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("--param length=VALUE"), "{err}");
        let (code, _, err) = run_line(&f, &p, "--param length=9");
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("--param length: at most 8"), "{err}");
        // A --param that names nothing is said.
        let (_, _, err) = run_line(&f, &p, "--param length=8 --param lenght=8");
        assert!(err.contains("--param lenght is no parameter"), "{err}");
        // An error of the script's own: 3, with its place.
        let broken = js_file("broken", "export default function () {\n  null.x;\n}\n");
        let (code, out, _) = run_line(&f, &broken, "");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(
            out.contains("Stopped by an error of the script: TypeError"),
            "{out}"
        );
        assert!(out.contains("t.js:2:"), "{out}");
        // The time limit: 3.
        let endless = js_file("endless", "export default function () { for (;;) {} }\n");
        let (code, out, _) = run_line(&f, &endless, "--timeout 0.2");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("time limit"), "{out}");
        // A sleep too long to count lasts until the time limit; a limit too long is refused.
        let sleepy = js_file(
            "sleepy",
            "import { sleep } from \"apdustudio\";\nexport default function () { sleep(Infinity); }\n",
        );
        let (code, out, _) = run_line(&f, &sleepy, "--timeout 0.2");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("time limit"), "{out}");
        let (code, _, err) = run_line(&f, &sleepy, "--timeout 1e20");
        assert_eq!(code, USAGE_ERROR, "{err}");
        assert!(err.contains("up to 2592000"), "{err}");
        if let Some(d) = sleepy.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
        // A question answered with --param, or not at all.
        let ask = js_file(
            "ask",
            "import { prompt } from \"apdustudio/ui\";\nexport default function () { console.log(prompt(\"PIN\", { name: \"pin\", type: \"hex\", bytes: 2 })); }\n",
        );
        let (code, out, _) = run_line(&f, &ask, "--param pin=1234");
        assert_eq!(code, PASSED, "{out}");
        assert!(out.contains("log     12 34"), "{out}");
        let (code, out, _) = run_line(&f, &ask, "--no-input");
        assert_eq!(code, SCRIPT_ERROR, "{out}");
        assert!(out.contains("the question \"PIN\" has no value"), "{out}");
        // In a terminal, the question is asked until the answer fits.
        let mut typed: &[u8] = b"12\n1234\n";
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let line = vec!["run".to_string(), ask.display().to_string()];
        let code = main(&line, f.opener(), Some(&mut typed), &mut o, &mut e);
        let (o, e) = (String::from_utf8_lossy(&o), String::from_utf8_lossy(&e));
        assert_eq!(code, PASSED, "{o}{e}");
        assert!(e.contains("PIN (2 bytes in hex): "), "{e}");
        assert!(e.contains("2 bytes are expected, not 1"), "{e}");
        for s in [p, broken, endless, ask] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn several_readers_are_given_by_alias() {
        const SAM: &str = "SAM Reader 1";
        let f = FakeSystem::with_card(READER, &ATR);
        f.add_reader(SAM, &[0x3B, 0x8F]);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        f.answer_in(
            SAM,
            &[0x00, 0x88, 0x00, 0x00, 0x08, 1, 2, 3, 4, 5, 6, 7, 8, 0x00],
            &[0xC1, 0x90, 0x00],
        );
        let p = js_file(
            "readers",
            r#"
import { reader, apdu } from "apdustudio";
export const meta = { readers: ["card", "sam"] };
export default function () {
  const challenge = reader("card").send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  reader("sam").send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00");
}
"#,
        );
        let (code, out, err) = run_line(&f, &p, "--reader sam=SAM");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains("card is Test Reader 0, ATR 3B 02 14 50; sam is SAM Reader 1, ATR 3B 8F"),
            "{out}"
        );
        assert!(out.contains("    sam     00 88 00 00 08 01"), "{out}");
        assert!(f.sent_to(SAM).len() == 1);
        // The first alias names the connected card's reader.
        let (code, out, err) = run_line(&f, &p, "--reader card=0 --reader sam=1 --json");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(r#""target":"card","reader":"sam","command":"00 88 00 00 08"#),
            "{out}"
        );
        for (line, why) in [
            (
                "--reader 0 --reader card=0 --reader sam=1",
                "both name the connected card's reader",
            ),
            (
                "--reader pin=1",
                "--reader pin=...: the script's readers are card, sam",
            ),
            ("--reader sam=0", "card and sam are both Test Reader 0"),
            (
                "--reader sam=Nothing",
                "--reader sam=Nothing: No reader matches",
            ),
            (
                "",
                "the script's reader \"sam\" isn't given: add --reader sam=R",
            ),
        ] {
            let (code, out, err) = run_line(&f, &p, line);
            assert_eq!(code, NOT_RUN, "{line}: {out}{err}");
            assert!(err.contains(why), "{line}: {err}");
        }
        // In a terminal, the reader is asked until one fits.
        let mut typed: &[u8] = b"7\nsam\n";
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let line = vec!["run".to_string(), p.display().to_string()];
        let code = main(&line, f.opener(), Some(&mut typed), &mut o, &mut e);
        let (o, e) = (String::from_utf8_lossy(&o), String::from_utf8_lossy(&e));
        assert_eq!(code, PASSED, "{o}{e}");
        assert!(e.contains("  1  SAM Reader 1\n"), "{e}");
        assert!(
            e.contains("Reader for \"sam\" (its number or name): "),
            "{e}"
        );
        assert!(e.contains("No reader matches \"7\""), "{e}");
        // A .apdu script has no aliases.
        let apdu = scenario_file("aliases", "card: 00 84 00 00 08\n");
        let (code, _, err) = cli(&f, &args(&format!("run {} --reader sam=1", apdu.display())));
        assert_eq!(code, NOT_RUN);
        assert!(err.contains("aliases are for JavaScript scripts"), "{err}");
        assert!(matches!(
            parse(&args("run x.js --reader sam=1 --reader sam=2")),
            Err(e) if e.contains("given twice")
        ));
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// The examples run on the demo's reader and card, as their comments say.
    #[test]
    fn the_javascript_examples_run_with_the_demo() {
        let f = crate::demo::system();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("js");
        let p = dir.join("card-and-sam.js");
        let (code, out, err) = run_line(&f, &p, "--reader sam=SAM");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(out.contains("sam is ApduStudio Demo SAM 0"), "{out}");
        assert!(
            out.contains("Result: 3 commands, 3 passed, 0 failed"),
            "{out}"
        );
    }

    #[test]
    fn json_lines_tell_the_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
        );
        let p = js_file("json", CHALLENGE);
        // Given twice, the last one wins, and neither is said to be unknown.
        let (code, out, err) = run_line(&f, &p, "--param length=4 --param length=8 --json");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(!err.contains("is no parameter"), "{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[0].starts_with(r#"{"type":"start","script":"#),
            "{out}"
        );
        assert!(
            lines[0].ends_with(r#""reader":"Test Reader 0","atr":"3B 02 14 50"}"#),
            "{out}"
        );
        assert_eq!(lines[1], r#"{"type":"script","description":"A challenge"}"#);
        assert!(
            lines[2].starts_with(
                r#"{"type":"exchange","iteration":1,"number":1,"step":"Challenge","target":"card","reader":null,"command":"00 84 00 00 08","plain":null,"response":"01 02 03 04 05 06 07 08 90 00","sw":"9000","ms":"#
            ),
            "{out}"
        );
        assert!(
            lines[2]
                .ends_with(r#","error":null,"expected":null,"verdict":"passed","problem":null}"#),
            "{out}"
        );
        assert!(
            lines[3].starts_with(
                r#"{"type":"amend","iteration":1,"number":1,"expected":"90 00","verdict":"passed""#
            ),
            "{out}"
        );
        assert!(
            lines[4].starts_with(r#"{"type":"check","passed":true,"text":"toHaveLength 8"#),
            "{out}"
        );
        assert_eq!(
            lines[5],
            r#"{"type":"message","level":"log","text":"challenge 01 02 03 04 05 06 07 08"}"#
        );
        assert_eq!(
            lines[6],
            r#"{"type":"summary","commands":1,"passed":1,"warnings":0,"failed":0,"checks_failed":0,"stopped":null,"exit":0}"#
        );
        // A .apdu script too.
        let apdu = scenario_file("json", "step: MF\ncard: 00A40000023F00\nexpect: 9000\n");
        f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x6A, 0x82]);
        let (code, out, _) = run_line(&f, &apdu, "--json");
        assert_eq!(code, FAILED);
        assert!(out.contains(r#""step":"MF","target":"card""#), "{out}");
        assert!(
            out.contains(
                r#""expected":"9000","verdict":"failed","problem":"byte 1 is 6A, expected 90 (SW 6A82: File or application not found)"}"#
            ),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"summary","commands":1,"passed":0,"warnings":0,"failed":1"#),
            "{out}"
        );
        // A command to fill in has every field too; a run that couldn't start ends with its
        // summary, as every run.
        let todo = scenario_file("todo", "card: 00 20 00 80 04 <PIN>\n");
        let (_, out, _) = run_line(&f, &todo, "--json");
        assert!(
            out.contains(r#""step":null,"target":"card","reader":null,"command":"00 20 00 80 04 <PIN>","plain":null,"response":null,"sw":null,"ms":null,"error":null,"expected":null,"verdict":"failed","problem":"it holds a placeholder"#),
            "{out}"
        );
        let missing = apdu.with_file_name("missing.apdu");
        let (code, out, _) = run_line(&f, &missing, "--json");
        assert_eq!(code, NOT_RUN);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert!(
            lines[0].starts_with(r#"{"type":"error","message":"#),
            "{out}"
        );
        assert!(
            lines[1].starts_with(r#"{"type":"summary","commands":0,"#)
                && lines[1].ends_with(r#","exit":2}"#),
            "{out}"
        );
        // The options of JavaScript scripts are refused for .apdu ones.
        let (code, _, err) = run_line(&f, &apdu, "--param x=1");
        assert_eq!(code, USAGE_ERROR);
        assert!(err.contains("are for JavaScript scripts"), "{err}");
        for s in [p, apdu, todo] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn readers_as_json_lines() {
        let f = FakeSystem::with_card("Empty Reader 1", &[]);
        f.set_card(None);
        f.add_reader(READER, &ATR);
        let open = f.opener();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(list_readers(&open, true, &mut out, &mut err), PASSED);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            out,
            "{\"type\":\"reader\",\"number\":0,\"name\":\"Empty Reader 1\",\"card\":false,\"atr\":null}\n\
             {\"type\":\"reader\",\"number\":1,\"name\":\"Test Reader 0\",\"card\":true,\"atr\":\"3B 02 14 50\"}\n"
        );
    }

    #[test]
    fn json_lines_carry_the_plain_command_and_the_decoded_tree() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xB2, 0x01, 0x3C, 0x01], &[0x2A, 0x90, 0x00]);
        let p = js_file(
            "decoded",
            r#"
import { reader, Bits } from "apdustudio";
import { show } from "apdustudio/ui";
export default function () {
  const r = reader().send("00 B2 01 3C 01", {
    plain: "00B2013C00",
    decode: (d) => ({ name: "Record", children: [new Bits(d).field("Count", 8, "forty-two"), { name: "Ratio", value: 1.23456 }] }),
  });
  show(r.data, "Data");
  show([{ n: 1 }], "Rows");
}
"#,
        );
        let (code, out, err) = run_line(&f, &p, "--json");
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(r#""command":"00 B2 01 3C 01","plain":"00 B2 01 3C 00","response""#),
            "{out}"
        );
        assert!(
            out.contains(
                r#"{"type":"decoded","iteration":1,"number":1,"by":"the script","of":"answer","tree":{"name":"Record","children":[{"name":"Count","value":42,"meaning":"forty-two","bytes":[0,1]},{"name":"Ratio","value":1.23456}]}}"#
            ),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"show","title":"Data","kind":"bytes","value":"2A"}"#),
            "{out}"
        );
        assert!(
            out.contains(r#"{"type":"show","title":"Rows","kind":"table","value":{"columns":["n"],"rows":[["1"]]}}"#),
            "{out}"
        );
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn registered_decoders_decode_the_exchanges_of_a_run() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&[0x00, 0xB2, 0x01, 0x3C, 0x01], &[0x2A, 0x90, 0x00]);
        let decoder = js_file(
            "decoder",
            r#"
export function decode(exchange, context) {
  if (exchange.command[1] !== 0xB2) return null;
  console.log("SFI", context.sfi);
  return { name: "Record", children: [{ name: "Count", value: exchange.data[0], bytes: [0, 1] }] };
}
"#,
        );
        let apdu = scenario_file("decoded", "card: 00B2013C01\n");
        let arg = format!("--decoder {}", decoder.display());
        let (code, out, err) = run_line(&f, &apdu, &arg);
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains("    log     t.js: SFI 7\n    decoded t.js\n"),
            "{out}"
        );
        assert!(out.contains("Count  42"), "{out}");
        let (code, out, err) = run_line(&f, &apdu, &format!("{arg} --json"));
        assert_eq!(code, PASSED, "{out}{err}");
        assert!(
            out.contains(
                r#"{"type":"decoded","iteration":1,"number":1,"by":"t.js","of":"answer","tree":{"name":"Record","children":[{"name":"Count","value":42,"bytes":[0,1]}]}}"#
            ),
            "{out}"
        );
        // A decoder that can't be found is said, and the run goes on.
        let (code, out, _) = run_line(&f, &apdu, "--decoder nowhere/decoder.js");
        assert_eq!(code, PASSED);
        assert!(
            out.contains("warn    the decoder nowhere/decoder.js can't decode: can't find"),
            "{out}"
        );
        for s in [decoder, apdu] {
            if let Some(d) = s.parent() {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    #[test]
    fn watch_runs_again_when_the_script_or_a_module_changes() {
        let f = FakeSystem::with_card(READER, &ATR);
        let p = js_file(
            "watch",
            "import { word } from \"./word.js\";\nexport default function () { console.log(word); }\n",
        );
        let module = p.with_file_name("word.js");
        std::fs::write(&module, "export const word = \"first\";\n").unwrap();
        let line = vec![
            "run".to_string(),
            p.display().to_string(),
            "--watch".to_string(),
        ];
        let Ok(Command::Run(a)) = parse(&line) else {
            panic!("--watch is read");
        };
        assert!(a.watch);
        let mut seen = Vec::new();
        let mut wait = |files: &[PathBuf], _: SystemTime| {
            seen.push(files.to_vec());
            match seen.len() {
                1 => {
                    std::fs::write(&module, "export const word = \"second\";\n").unwrap();
                    Some(module.clone())
                }
                _ => None,
            }
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = watch(&a, &f.opener(), None, &mut out, &mut err, &mut wait);
        let (out, err) = (
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        );
        assert_eq!(code, PASSED, "{out}{err}");
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].len(), 2, "{:?}", seen[0]);
        assert!(seen[0][1].ends_with("word.js"), "{:?}", seen[0]);
        let first = out.find("log     first").expect(&out);
        let again = out
            .find("word.js changed: the run starts again")
            .expect(&out);
        let second = out.find("log     second").expect(&out);
        assert!(first < again && again < second, "{out}");
        assert!(
            err.contains("waiting for a change to t.js or the module it imports (Ctrl+C ends)"),
            "{err}"
        );
    }

    #[test]
    fn a_change_is_seen_once_it_settles() {
        let dir = std::env::temp_dir().join(format!("apdu-studio-cli-poll-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("t.js");
        let module = dir.join("m.js");
        std::fs::write(&script, "a").unwrap();
        std::fs::write(&module, "b").unwrap();
        let files = vec![script.clone(), module.clone()];
        let writer = {
            let module = module.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                std::fs::write(&module, "bb").unwrap();
            })
        };
        // wait_for_change never gives up: a change it misses fails the test, not hang it.
        let waited = |files: &[PathBuf], since: SystemTime| {
            let (tx, rx) = std::sync::mpsc::channel();
            let files = files.to_vec();
            std::thread::spawn(move || {
                let _ = tx.send(wait_for_change(&files, since));
            });
            rx.recv_timeout(Duration::from_secs(20))
                .expect("a change is seen within 20 s")
        };
        let start = Instant::now();
        let since = SystemTime::now();
        assert_eq!(waited(&files, since), Some(module.clone()));
        assert!(start.elapsed() >= Duration::from_millis(400));
        writer.join().unwrap();
        // Saved during the run (after `since`): seen at once.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&script, "aa").unwrap();
        let start = Instant::now();
        assert_eq!(waited(&files, since), Some(script));
        assert!(start.elapsed() < Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The declarations name the version they come with.
    #[test]
    fn the_declarations_name_this_version() {
        let first = DTS.lines().next().unwrap_or_default();
        assert!(
            first.contains(&format!("(ApduStudio {})", env!("CARGO_PKG_VERSION"))),
            "{first}"
        );
    }

    #[test]
    fn init_writes_the_declarations_for_editors() {
        let dir = std::env::temp_dir().join(format!("apdu-studio-cli-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = FakeSystem::with_card(READER, &ATR);
        let (code, out, _) = cli(&f, &["init".into(), dir.display().to_string()]);
        assert_eq!(code, PASSED);
        assert!(
            out.contains("apdustudio.d.ts") && out.contains("jsconfig.json"),
            "{out}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("apdustudio.d.ts")).unwrap(),
            DTS
        );
        // jsconfig.json is kept once written, and init says so when it would have listed
        // library folders.
        std::fs::write(dir.join("jsconfig.json"), "{}").unwrap();
        let (_, out, _) = cli(&f, &["init".into(), dir.display().to_string()]);
        assert!(!out.contains("jsconfig.json"), "{out}");
        let d = dir.display().to_string();
        let (_, out, _) = cli(
            &f,
            &["init".into(), d.clone(), "--lib".into(), "lib".into()],
        );
        assert!(
            out.contains("kept ") && out.contains("compilerOptions.paths"),
            "{out}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn init_maps_the_library_folders_for_the_editor() {
        let dir = Path::new("scripts");
        let inside = dir.join("lib");
        let outside = std::env::temp_dir().join("cards");
        let cfg = jsconfig(dir, &[inside, outside.clone()]);
        let v: serde_json::Value = serde_json::from_str(&cfg).expect("JSON");
        let whole = format!("{}/*", outside.display()).replace('\\', "/");
        assert_eq!(
            v["compilerOptions"]["paths"]["*"],
            serde_json::json!(["./lib/*", whole])
        );
        assert_eq!(jsconfig(dir, &[]), JSCONFIG);
        assert_eq!(
            parse(&args("init here --lib a --lib b")).unwrap(),
            Command::Init("here".into(), vec!["a".into(), "b".into()])
        );
        assert!(parse(&args("init a b")).is_err());
        assert!(parse(&args("init --lib")).is_err());
    }

    /// No reader: nothing on the standard output, in text or JSON, and 0, as before; the
    /// standard error says so, what to do, and where to read more.
    #[test]
    fn readers_without_a_reader_says_what_to_do_on_the_standard_error() {
        let f = FakeSystem::default();
        for line in ["readers", "readers --json"] {
            let (code, out, err) = cli(&f, &args(line));
            assert_eq!((code, out.as_str()), (PASSED, ""), "{line}");
            assert_eq!(err, format!("{}\n", run::NO_READER), "{line}");
        }
        assert!(run::NO_READER.contains("Set up PC/SC on your system"));
        // With --phones, a paired phone's reader is listed, unavailable until it links, and
        // the listening says so: no word of a missing reader.
        let phones = crate::reader::phone::Phones::default();
        phones.set_paired(&[crate::reader::phone::pairing::Paired {
            device: "Pixel 6".into(),
            fingerprint: crate::reader::phone::tls::Fingerprint([1; 32]),
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }]);
        phones.set_listening(true);
        let open = crate::reader::phone::opener(f.opener(), phones);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run::list_readers(&open, false, &mut out, &mut err), PASSED);
        let out = String::from_utf8_lossy(&out);
        assert!(out.starts_with("0  Phone Pixel 6 (NFC)  ("), "{out}");
        assert_eq!(String::from_utf8_lossy(&err), "");
    }

    #[test]
    fn readers_are_listed_with_their_card() {
        let f = FakeSystem::with_card(READER, &ATR);
        let (code, out, _) = cli(&f, &args("readers"));
        assert_eq!(code, PASSED);
        assert_eq!(out, format!("0  {READER}  (card, ATR 3B 02 14 50)\n"));
    }
}
