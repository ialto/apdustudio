// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli` itself, started as a person or a program would, on the demo readers: its
//! arguments, exit codes and outputs, the examples, the MCP server over its standard input and
//! output. The other tests call `cli::main` in memory; these see what they can't (the
//! executable's own handling of arguments, `--demo`, standard input). Each run gets a settings
//! folder of its own: nothing of the machine's is read.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CLI: &str = env!("CARGO_BIN_EXE_apdustudio-cli");

/// A folder of the test's own, empty.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("apdustudio-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("a folder");
    d
}

/// The program, with its settings in `home` (Windows, macOS and Linux read them from there).
fn cli(home: &Path) -> Command {
    let mut c = Command::new(CLI);
    c.current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        .stdin(Stdio::null());
    c
}

fn run(home: &Path, args: &[&str]) -> (i32, String, String) {
    let o: Output = cli(home)
        .args(args)
        .output()
        .expect("apdustudio-cli starts");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

#[test]
fn the_version_the_help_and_mistakes() {
    let home = folder("args");
    let (code, out, _) = run(&home, &["--version"]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with(&format!("apdustudio-cli {}", env!("CARGO_PKG_VERSION"))),
        "{out}"
    );
    for help in [&["--help"][..], &["run", "--help"], &["mcp", "-h"], &[]] {
        let (code, out, _) = run(&home, help);
        assert_eq!(code, 0, "{help:?}");
        assert!(out.contains("Usage:"), "{help:?}: {out}");
    }
    for (bad, why) in [
        (&["frobnicate"][..], "unknown command: frobnicate"),
        (&["run"], "run needs a script"),
        (
            &["run", "x.apdu", "--frobnicate"],
            "unknown option: --frobnicate",
        ),
        (&["send", "00 A4"], "4 bytes at least"),
    ] {
        let (code, _, err) = run(&home, bad);
        assert_eq!(code, 64, "{bad:?}");
        assert!(err.contains(why), "{bad:?}: {err}");
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// An argument that isn't text is said, with the exit code of a mistake (not a panic).
#[test]
fn an_argument_that_isn_t_text_is_a_mistake() {
    let home = folder("not-text");
    #[cfg(windows)]
    let arg = {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0x61, 0xD800, 0x62])
    };
    #[cfg(unix)]
    let arg = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![b'a', 0xFF, b'b'])
    };
    let o = cli(&home).arg("run").arg(arg).output().expect("it starts");
    assert_eq!(o.status.code(), Some(64));
    assert!(String::from_utf8_lossy(&o.stderr).contains("isn't valid text"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_demo_readers_are_listed() {
    let home = folder("readers");
    let (code, out, _) = run(&home, &["readers", "--demo"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("0  ApduStudio Demo Reader 0  (card, ATR 3B 88"),
        "{out}"
    );
    assert!(out.contains("1  ApduStudio Demo SAM 0"), "{out}");
    // The simulated phone, after them, holding a contactless card (PC/SC part 3's ATR).
    assert!(
        out.contains("2  Phone Demo (NFC)  (card, ATR 3B 84 80 01 41 50 44 55 05)"),
        "{out}"
    );
    // The second, holding a storage card: the ATR PC/SC part 3 builds for one, NFC-V's.
    assert!(
        out.contains(
            "3  Phone Demo 2 (NFC)  (card, ATR 3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 \
             00 00 00 63)"
        ),
        "{out}"
    );
    let (code, out, _) = run(&home, &["readers", "--json", "--demo"]);
    assert_eq!(code, 0);
    let lines: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[1]["name"], "ApduStudio Demo SAM 0");
    assert_eq!(lines[2]["name"], "Phone Demo (NFC)");
    assert_eq!(lines[3]["name"], "Phone Demo 2 (NFC)");
    // A reader no name or number matches: the readers are listed to choose from.
    let (code, _, err) = run(
        &home,
        &["send", "00 84 00 00 08", "--reader", "7", "--demo"],
    );
    assert_eq!(code, 2);
    assert!(
        err.contains(
            "The readers: 0 ApduStudio Demo Reader 0, 1 ApduStudio Demo SAM 0, 2 Phone Demo \
             (NFC), 3 Phone Demo 2 (NFC)."
        ),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// The demo script: four commands pass, two fail on purpose (a missing record, the PIN's
/// template), as the README says.
#[test]
fn the_demo_script_runs_as_the_readme_says() {
    let home = folder("demo-apdu");
    let (code, out, _) = run(&home, &["run", "examples/demo.apdu", "--demo"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("Result: 6 commands, 4 passed, 2 failed"),
        "{out}"
    );
    assert!(
        out.contains("failed  byte 1 is 6A, expected 90 (SW 6A83: Record not found)"),
        "{out}"
    );
    let (code, out, _) = run(&home, &["send", "00 A4 00 00 02 3F 00", "--demo"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("answer  90 00"), "{out}");
    let _ = std::fs::remove_dir_all(&home);
}

/// The first steps, the README's picture and the site's: every command passes on the demo card.
#[test]
fn the_first_steps_pass_on_the_demo_card() {
    let home = folder("first-steps");
    let (code, out, _) = run(&home, &["run", "examples/first-steps.apdu", "--demo"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("Result: 4 commands, 4 passed, 0 failed"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Every example in `examples/js` runs on the demo readers and passes, with what it needs.
#[test]
fn every_javascript_example_passes_on_the_demo_readers() {
    let home = folder("examples");
    let out_dir = home.join("out");
    let mut seen = Vec::new();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("js");
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("examples/js")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "js"))
        .collect();
    scripts.sort();
    let lib = dir.join("lib").display().to_string();
    let decoder = dir.join("lib/demo/decoder.js").display().to_string();
    for script in scripts {
        let name = script.file_name().unwrap().to_string_lossy().into_owned();
        let extra: &[&str] = match name.as_str() {
            "card-and-sam.js" => &["--reader", "sam=1"],
            "verify-pin.js" => &["--param", "pin=31323334"],
            // The example library, and its registered decoder.
            "use-library.js" => &["--lib", &lib, "--decoder", &decoder],
            _ => &[],
        };
        let s = script.display().to_string();
        let o = out_dir.display().to_string();
        let mut args = vec!["run", &s, "--demo", "--no-input", "--out", &o];
        args.extend(extra);
        let (code, out, err) = run(&home, &args);
        assert_eq!(code, 0, "{name}\n{out}{err}");
        assert!(out.contains(", 0 failed"), "{name}\n{out}");
        if name == "use-library.js" {
            assert!(out.contains("decoded decoder.js"), "{out}");
            assert!(out.contains("Record label   \"Record 2\""), "{out}");
        }
        seen.push(name);
    }
    assert!(seen.len() >= 5, "{seen:?}");
    let _ = std::fs::remove_dir_all(&home);
}

/// The card-family example says what each demo phone told of its card, and that a PC/SC reader
/// gives the ATR only; it sends nothing.
#[test]
fn the_card_family_example_tells_each_demo_card() {
    let home = folder("card-family");
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/js/card-family.js")
        .display()
        .to_string();
    for (reader, said) in [
        (
            "0",
            "ApduStudio Demo Reader 0 gives the card's ATR only, 3B 88 80 01 00 00 00 00 77 81 \
             80 00 7F: a phone's reader tells more of a contactless card.",
        ),
        (
            "2",
            "Phone Demo (NFC): ISO/IEC 14443 type A, with a UID of single size, a card that \
             takes APDUs",
        ),
        (
            "3",
            "Phone Demo 2 (NFC): ISO/IEC 15693, a vicinity card, a storage card",
        ),
    ] {
        let args = ["run", &script, "--demo", "--no-input", "--reader", reader];
        let (code, out, err) = run(&home, &args);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(said), "{out}");
        assert!(
            out.contains("Result: 0 commands, 0 passed, 0 failed"),
            "{out}"
        );
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// The MCP server over its standard input and output, as an agent's client starts it: the
/// handshake, the tools, a call. The input's end lets it exit.
#[test]
fn the_mcp_server_answers_over_its_standard_input_and_output() {
    let home = folder("mcp");
    let mut child = cli(&home)
        .args(["mcp", "--demo"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("apdustudio-cli mcp starts");
    {
        let mut input = child.stdin.take().expect("its input");
        let messages = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"send","arguments":{"command":"00 A4 00 00 02 3F 00"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"send","arguments":{"command":"00 D6 00 00 01 FF"}}}"#,
        ];
        for m in messages {
            writeln!(input, "{m}").expect("a message");
        }
    }
    let o = child.wait_with_output().expect("it ends with its input");
    assert_eq!(o.status.code(), Some(0));
    let out = String::from_utf8_lossy(&o.stdout);
    let answers: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect();
    assert_eq!(answers.len(), 4, "{out}");
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "apdustudio");
    let tools = answers[1]["result"]["tools"].as_array().expect("the tools");
    assert!(tools.iter().any(|t| t["name"] == "reference"));
    let sent = &answers[2]["result"];
    assert_eq!(sent["isError"], false, "{sent}");
    assert!(
        sent["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("90 00"),
        "{sent}"
    );
    // A command that writes, without the window: refused.
    let refused = &answers[3]["result"];
    assert_eq!(refused["isError"], true, "{refused}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn init_writes_the_declarations_for_an_editor() {
    let home = folder("init");
    let target = home.join("scripts");
    let t = target.display().to_string();
    let (code, out, _) = run(&home, &["init", &t]);
    assert_eq!(code, 0, "{out}");
    for f in ["apdustudio.d.ts", "jsconfig.json"] {
        assert!(target.join(f).is_file(), "{f}");
    }
    let _ = std::fs::remove_dir_all(&home);
}
