// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Scripts run on the fake reader, their requests served at once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::engine::{self, Options};
use super::host::{
    self, End, Exchange, Failure, Field, Host, Meta, Note, Outgoing, ReaderInfo, Reconnect, Value,
    View,
};
use super::readers::{self, Conn, Readers};
use super::session::Session;
use crate::decode::{self, Span};
use crate::reader::fake::{FakeSystem, Sent};
use crate::reader::{CardLink, CardSystem, Disp, Proto, Share};
use crate::runner::Settings;

const READER: &str = "Test Reader 0";
const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];
const SETTINGS: Settings = Settings {
    response_buffer: 65536,
    no_time: true,
    follow_up: false,
};

struct TestHost {
    session: Session,
    system: FakeSystem,
    link: Option<Box<dyn CardLink>>,
    readers: Readers,
    /// The readers of the aliases after the first, as `--reader ALIAS=R` would give them.
    names: HashMap<String, String>,
    params: HashMap<String, String>,
    /// Answers to questions, by name; none: the question fails.
    answers: HashMap<String, String>,
    allow: bool,
    asked: Vec<String>,
    progress: Vec<(f64, f64, String)>,
    /// The trees decoded: exchange number, bytes decoded, tree.
    decoded: Vec<(u32, Vec<u8>, decode::Field)>,
    shown: Vec<(String, View)>,
    /// The order of the requests that start a run and of the commands sent.
    calls: Vec<&'static str>,
    log: String,
}

impl Host for TestHost {
    fn params(&mut self, _: &Meta, fields: &[Field]) -> Result<Vec<Value>, String> {
        self.calls.push("params");
        fields
            .iter()
            .map(|f| {
                let text = self
                    .params
                    .get(&f.name)
                    .or(f.default.as_ref())
                    .ok_or_else(|| format!("parameter {} has no value", f.name))?;
                f.parse(text).map_err(|e| format!("{}: {e}", f.name))
            })
            .collect()
    }

    fn readers(&mut self, aliases: &[String]) -> Result<(), String> {
        self.calls.push("readers");
        let names = aliases[1..]
            .iter()
            .map(|a| {
                self.names
                    .get(a)
                    .cloned()
                    .ok_or_else(|| format!("no reader for {a}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.readers.connect(&mut self.system, aliases, &names)?;
        let text = self.readers.connected_text(&mut self.link);
        let log = &mut self.log;
        self.session
            .note(Note::Info, &text, &mut |l| log.push_str(l));
        Ok(())
    }

    fn begin(&mut self, at: std::time::Instant) {
        self.calls.push("begin");
        self.session.begin(at);
    }

    fn send(&mut self, cmd: &Outgoing) -> Result<Exchange, String> {
        self.calls.push("send");
        let link = self.readers.link(&mut self.link, cmd.reader.as_deref())?;
        let log = &mut self.log;
        let (ex, _) = self.session.send(cmd, link, &mut |l| log.push_str(l));
        Ok(ex)
    }

    fn decoded(&mut self, number: u32, source: &[u8], tree: &decode::Field) {
        let log = &mut self.log;
        self.session
            .decoded(None, source, tree, &mut |l| log.push_str(l));
        self.decoded.push((number, source.to_vec(), tree.clone()));
    }

    fn amend(&mut self, number: u32, expected: &str) -> Result<Option<String>, String> {
        let log = &mut self.log;
        self.session
            .amend(number, expected, &mut |l| log.push_str(l))
            .map(|(why, _)| why)
    }

    fn reader(&mut self, alias: Option<&str>) -> Result<ReaderInfo, String> {
        self.readers.info(&mut self.link, alias)
    }

    fn reconnect(&mut self, alias: Option<&str>, how: Reconnect) -> Result<ReaderInfo, String> {
        let info = self
            .readers
            .reconnect(&mut self.system, &mut self.link, alias, how)?;
        let text = readers::reconnected_text(&self.readers.label(alias), how.disposition, &info);
        let log = &mut self.log;
        self.session
            .note(Note::Info, &text, &mut |l| log.push_str(l));
        Ok(info)
    }

    fn disconnect(&mut self, alias: Option<&str>, disposition: Disp) -> Result<(), String> {
        self.readers
            .disconnect(&mut self.link, alias, disposition)?;
        let text = readers::disconnected_text(&self.readers.label(alias), disposition);
        let log = &mut self.log;
        self.session
            .note(Note::Info, &text, &mut |l| log.push_str(l));
        Ok(())
    }

    fn step(&mut self, text: &str) {
        self.session.step(text);
    }

    fn note(&mut self, note: Note, text: &str) {
        let log = &mut self.log;
        self.session.note(note, text, &mut |l| log.push_str(l));
    }

    fn check(&mut self, passed: bool, text: &str) {
        let log = &mut self.log;
        self.session.check(passed, text, &mut |l| log.push_str(l));
    }

    fn ask(&mut self, field: &Field) -> Result<Value, String> {
        self.asked.push(field.label.clone());
        let a = self
            .answers
            .get(&field.name)
            .ok_or_else(|| format!("no answer to \"{}\"", field.name))?;
        field.parse(a)
    }

    fn form(&mut self, _: &str, fields: &[Field]) -> Result<Vec<Value>, String> {
        fields.iter().map(|f| self.ask(f)).collect()
    }

    fn show(&mut self, title: &str, view: &View) {
        let log = &mut self.log;
        self.session.show(title, view, &mut |l| log.push_str(l));
        self.shown.push((title.to_string(), view.clone()));
    }

    fn allow(&mut self, _: bool, _: &Path) -> bool {
        self.allow
    }

    fn progress(&mut self, done: f64, total: f64, text: &str) {
        self.progress.push((done, total, text.into()));
    }

    fn iteration_done(&mut self) -> bool {
        let log = &mut self.log;
        self.session.iteration_done(&mut |l| log.push_str(l)).0
    }
}

/// A folder of its own for a test's scripts.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("apdustudio-js-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("a test folder");
    d
}

struct Ran {
    end: End,
    report: String,
    host: TestHost,
}

fn run_with(
    f: &FakeSystem,
    script: &Path,
    iterations: u32,
    opts: Options,
    setup: impl FnOnce(&mut TestHost),
) -> Ran {
    let mut host = test_host(f, iterations);
    setup(&mut host);
    let handle = engine::start(script, opts);
    let end = host::serve(&handle.requests, &mut host);
    host.readers.close(Disp::Leave);
    let log = &mut host.log;
    let summary = host.session.finish(&end, &mut |l| log.push_str(l));
    Ran {
        end,
        report: summary.report,
        host,
    }
}

/// A host connected to the fake reader's card.
fn test_host(f: &FakeSystem, iterations: u32) -> TestHost {
    let link = f
        .clone()
        .connect(READER, Share::Shared, Proto::Any)
        .expect("fake connect");
    let (session, first) = Session::start("t.js", iterations, SETTINGS);
    TestHost {
        session,
        system: f.clone(),
        link: Some(link),
        readers: Readers::new(Conn {
            name: READER.into(),
            share: Share::Shared,
            proto: Proto::Any,
        }),
        names: HashMap::new(),
        params: HashMap::new(),
        answers: HashMap::new(),
        allow: false,
        asked: Vec::new(),
        progress: Vec::new(),
        decoded: Vec::new(),
        shown: Vec::new(),
        calls: Vec::new(),
        log: first,
    }
}

fn run(f: &FakeSystem, dir: &Path, source: &str) -> Ran {
    let p = dir.join("t.js");
    std::fs::write(&p, source).expect("write the script");
    run_with(f, &p, 1, Options::default(), |_| {})
}

fn card() -> FakeSystem {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(
        &[0x00, 0x84, 0x00, 0x00, 0x08],
        &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
    );
    f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
    f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x02], &[0x6A, 0x82]);
    f
}

fn failed_message(end: &End) -> (Failure, String) {
    match end {
        End::Failed {
            failure, message, ..
        } => (*failure, message.clone()),
        other => panic!("not a failure: {other:?}"),
    }
}

#[test]
fn a_script_sends_commands_and_checks_answers() {
    let dir = folder("send");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
import { reader, apdu, step, expect, hex, bytes } from "apdustudio";
export const meta = { description: "Reads a challenge", api: 1 };
export default function () {
  const card = reader();
  step("Get a challenge");
  const r = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00");
  expect(r.data).toEqual(bytes("0102030405060708"));
  expect(r.sw).toBe(0x9000);
  expect(r.ok).toBeTruthy();
  console.log("challenge", r.data, { n: 1 });
  card.send("00 A4 0000 02 3F00", { step: "Select the MF", expect: "90 00" });
  expect(hex(card.atr)).toBe("3B 02 14 50");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(r.report.contains("[1] Get a challenge\n"), "{}", r.report);
    assert!(r.report.contains("card    00 84 00 00 08"), "{}", r.report);
    assert!(r.report.contains("[2] Select the MF\n"), "{}", r.report);
    assert!(
        r.report
            .contains("log     challenge 01 02 03 04 05 06 07 08 { n: 1 }"),
        "{}",
        r.report
    );
    assert!(r.report.contains("check   ok: toBe 36864"), "{}", r.report);
    assert!(
        r.report.contains("Result: 2 commands, 2 passed, 0 failed"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("Checks: 4, 4 passed, 0 failed"),
        "{}",
        r.report
    );
    assert_eq!(r.host.log, r.report, "the log is the report");
}

#[test]
fn a_failed_expectation_stops_the_run_and_fails_it() {
    let dir = folder("expect");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
import { reader } from "apdustudio";
export default function () {
  const card = reader();
  const r = card.send("00B0000002");
  if (r.sw === 0x6A82) r.check("6A 82");
  card.send("00B0000002").expect("90 00");
  console.log("not reached");
}
"#,
    );
    let (failure, message) = failed_message(&r.end);
    assert_eq!(failure, Failure::Check);
    assert!(
        message.starts_with("ExpectationError: [2] expected 90 00"),
        "{message}"
    );
    assert!(!r.report.contains("not reached"), "{}", r.report);
    // The first command, an error status word, passes once 6A82 is what it expects.
    assert!(
        r.report.contains("Result: 2 commands, 1 passed, 1 failed"),
        "{}",
        r.report
    );
    assert!(r.report.contains("expect  6A 82"), "{}", r.report);
    assert!(
        r.report.contains("Stopped: ExpectationError"),
        "{}",
        r.report
    );
    // expect.soft counts and goes on.
    let r = run(
        &f,
        &dir,
        r#"
import { expect } from "apdustudio";
export default function () {
  expect.soft(1).toBe(2);
  expect.soft([1, 2]).not.toEqual([1, 2]);
  expect.soft(0x6f).toBe(0x6e);
  expect.soft([1, 2, 3]).toHaveLength(12);
  console.log("reached");
}
"#,
    );
    assert_eq!(r.end, End::Done);
    assert!(r.report.contains("reached"), "{}", r.report);
    assert!(
        r.report.contains("Checks: 4, 0 passed, 4 failed"),
        "{}",
        r.report
    );
    assert!(
        r.report
            .contains("check   failed: toBe 2, received 1 (t.js:4:"),
        "{}",
        r.report
    );
    // Whole numbers from 10 on show their hex too; a length doesn't.
    assert!(
        r.report
            .contains("check   failed: toBe 110 (0x6E), received 111 (0x6F) (t.js:6:"),
        "{}",
        r.report
    );
    assert!(
        r.report
            .contains("check   failed: toHaveLength 12, received 3 (t.js:7:"),
        "{}",
        r.report
    );
}

#[test]
fn errors_name_the_file_and_line() {
    let dir = folder("errors");
    let f = card();
    std::fs::write(
        dir.join("helper.js"),
        "export function boom() {\n  return undefined.x;\n}\n",
    )
    .unwrap();
    let r = run(
        &f,
        &dir,
        "import { boom } from \"./helper.js\";\nexport default function () {\n  boom();\n}\n",
    );
    let End::Failed {
        failure,
        message,
        stack,
        at,
    } = &r.end
    else {
        panic!("{:?}", r.end);
    };
    assert_eq!(*failure, Failure::Script);
    assert!(message.starts_with("TypeError:"), "{message}");
    assert!(stack.contains("helper.js:2:"), "{stack}");
    assert!(stack.contains("t.js:3:"), "{stack}");
    let at = at.as_ref().expect("a place");
    assert!(at.file.ends_with("helper.js") && at.line == 2, "{at:?}");
    assert!(
        r.report
            .contains("Stopped by an error of the script: TypeError"),
        "{}",
        r.report
    );
    // A syntax error, an unknown import, no default function.
    let r = run(&f, &dir, "export default function () {\n  let x = ;\n}\n");
    let (failure, message) = failed_message(&r.end);
    assert_eq!(failure, Failure::Script);
    assert!(message.starts_with("SyntaxError"), "{message}");
    let r = run(
        &f,
        &dir,
        "import { x } from \"mycards\";\nexport default function () {}\n",
    );
    let (_, message) = failed_message(&r.end);
    assert!(
        message.contains("mycards") && message.contains("--lib"),
        "{message}"
    );
    let r = run(
        &f,
        &dir,
        "import * as n from \"apdustudio:native\";\nexport default function () {}\n",
    );
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("ApduStudio's own"), "{message}");
    let r = run(&f, &dir, "export const meta = { api: 99 };\n");
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("API 99"), "{message}");
    let r = run(&f, &dir, "export const x = 1;\n");
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("no default function"), "{message}");
    // The card can't be used while the script loads.
    let r = run(
        &f,
        &dir,
        "import { reader } from \"apdustudio\";\nreader().send(\"00A4000000\");\nexport default function () {}\n",
    );
    let (_, message) = failed_message(&r.end);
    assert!(
        message.contains("move it into the default function"),
        "{message}"
    );
    // A wrong option is named.
    let r = run(
        &f,
        &dir,
        "import { reader } from \"apdustudio\";\nexport default function () { reader().send(\"00A4000000\", { expected: \"9000\" }); }\n",
    );
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("unknown option \"expected\""), "{message}");
}

#[test]
fn parameters_and_questions_reach_the_script() {
    let dir = folder("params");
    let f = card();
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        r#"
import { hex } from "apdustudio";
import { prompt, confirm, choose, progress } from "apdustudio/ui";
export const params = {
  aid: { label: "Application", type: "hex", minBytes: 5, maxBytes: 16, default: "F0 41 50 44 55" },
  count: { label: "Count", default: 2 },
  verbose: { default: false },
};
export default function ({ aid, count, verbose }) {
  console.log(hex(aid), count + 1, verbose);
  const pin = prompt("PIN", { name: "pin", type: "hex", bytes: 4 });
  const go = confirm("Go on?", { name: "go" });
  const app = choose("Application", ["Alpha", "Beta"], { name: "app" });
  progress(1, 3, "first");
  console.log(hex(pin), go, app);
}
"#,
    )
    .unwrap();
    let r = run_with(&f, &p, 1, Options::default(), |h| {
        h.params.insert("count".into(), "41".into());
        h.answers.insert("pin".into(), "31323334".into());
        h.answers.insert("go".into(), "yes".into());
        h.answers.insert("app".into(), "2".into());
    });
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(
        r.report.contains("log     F0 41 50 44 55 42 false"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("log     31 32 33 34 true Beta"),
        "{}",
        r.report
    );
    assert_eq!(r.host.asked, ["PIN", "Go on?", "Application"]);
    assert_eq!(r.host.progress, [(1.0, 3.0, "first".to_string())]);
    // A question nobody answers stops the run; a wrong parameter doesn't start it.
    let r = run_with(&f, &p, 1, Options::default(), |_| {});
    let (failure, message) = failed_message(&r.end);
    assert_eq!(failure, Failure::Script);
    assert!(message.contains("no answer to \"pin\""), "{message}");
    let r = run_with(&f, &p, 1, Options::default(), |h| {
        h.params.insert("aid".into(), "A0".into());
    });
    assert!(
        matches!(&r.end, End::NotStarted(m) if m.contains("aid: from 5 to 16 bytes")),
        "{:?}",
        r.end
    );
}

#[test]
fn files_are_read_and_written_where_allowed() {
    let dir = folder("files");
    let f = card();
    std::fs::write(dir.join("keys.json"), "{\"k\": \"00112233\"}").unwrap();
    let outside = folder("files-outside");
    std::fs::write(outside.join("secret.txt"), "s").unwrap();
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        format!(
            r#"
import {{ bytes }} from "apdustudio";
import {{ readJson, writeJson, writeText, appendText, readText, output, exists, list, readFile }} from "apdustudio/fs";
export default function () {{
  const keys = readJson("keys.json");
  writeJson(output("r.json"), {{ key: bytes(keys.k), n: 1n }});
  appendText(output("r.json"), "end");
  console.log(readText(output("r.json")).includes("00 11 22 33"), exists("nothing.txt"), list().map((e) => e.name).join(","));
  let refused = "";
  try {{ writeText("t.js", "x"); }} catch (e) {{ refused = e.message; }}
  console.log(refused.includes("isn't allowed"));
  readFile({outside:?});
}}
"#,
            outside = outside.join("secret.txt").display().to_string()
        ),
    )
    .unwrap();
    let r = run_with(&f, &p, 1, Options::default(), |_| {});
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("--allow-read"), "{message}");
    assert!(
        r.report.contains("log     true false keys.json,out,t.js"),
        "{}",
        r.report
    );
    assert!(r.report.contains("log     true\n"), "{}", r.report);
    assert!(
        r.report.contains("file    read keys.json (17 bytes)"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("file    wrote out/r.json"),
        "{}",
        r.report
    );
    let written = std::fs::read_to_string(dir.join("out").join("r.json")).unwrap();
    assert!(
        written.contains("\"key\": \"00 11 22 33\"") && written.ends_with("end"),
        "{written}"
    );
    // Allowed on the command line, or by the user.
    let opts = Options {
        allow_read: vec![outside.clone()],
        ..Options::default()
    };
    assert_eq!(run_with(&f, &p, 1, opts, |_| {}).end, End::Done);
    assert_eq!(
        run_with(&f, &p, 1, Options::default(), |h| h.allow = true).end,
        End::Done
    );
    let _ = std::fs::remove_dir_all(&outside);
}

/// A static import is code; an import() made while the script runs reads as the script does;
/// nothing is written while the script loads.
#[test]
fn import_reads_as_the_script_does() {
    let dir = folder("imports");
    let f = card();
    let outside = folder("imports-outside");
    std::fs::write(outside.join("mod.js"), "export const word = \"outside\";\n").unwrap();
    std::fs::write(dir.join("near.js"), "export const word = \"near\";\n").unwrap();
    let module = outside
        .join("mod.js")
        .display()
        .to_string()
        .replace('\\', "/");
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        format!(
            r#"
import {{ word }} from "../apdustudio-js-{pid}-imports-outside/mod.js";
export default async function () {{
  console.log("static", word, (await import("./near.js")).word);
  const m = await import({module:?});
  console.log("dynamic", m.word);
}}
"#,
            pid = std::process::id()
        ),
    )
    .unwrap();
    let r = run_with(&f, &p, 1, Options::default(), |_| {});
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("import() isn't allowed"), "{message}");
    assert!(
        r.report.contains("log     static outside near"),
        "{}",
        r.report
    );
    let opts = Options {
        allow_read: vec![outside.clone()],
        ..Options::default()
    };
    let r = run_with(&f, &p, 1, opts, |_| {});
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(r.report.contains("log     dynamic outside"), "{}", r.report);
    assert_eq!(
        run_with(&f, &p, 1, Options::default(), |h| h.allow = true).end,
        End::Done
    );

    // A write as the script loads is refused, and leaves nothing.
    let w = dir.join("w.js");
    std::fs::write(
        &w,
        r#"
import { writeText, output } from "apdustudio/fs";
writeText(output("loaded.txt"), "x");
export default function () {}
"#,
    )
    .unwrap();
    let r = run_with(&f, &w, 1, Options::default(), |_| {});
    let (_, message) = failed_message(&r.end);
    assert!(
        message.contains("Writing a file can't be used while the script loads"),
        "{message}"
    );
    assert!(!dir.join("out").join("loaded.txt").exists());
    let _ = std::fs::remove_dir_all(&outside);
}

/// The bytes ApduStudio gives a script count in its memory: too many are an error.
#[test]
fn bytes_from_apdustudio_count_in_the_memory_limit() {
    let dir = folder("memory");
    let f = card();
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        r#"
import { aes } from "apdustudio/crypto";
export default function () {
  const key = new Uint8Array(16);
  const data = new Uint8Array(1 << 20);
  const kept = [];
  for (let i = 0; i < 64; i++) kept.push(aes.ecb.encrypt(key, data));
  console.log("kept", kept.length);
}
"#,
    )
    .unwrap();
    let opts = Options {
        memory: 16 << 20,
        ..Options::default()
    };
    let r = run_with(&f, &p, 1, opts, |_| {});
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("out of memory"), "{message}\n{}", r.report);
}

/// A script that writes faster than it is read waits: nothing is lost, and a very long line
/// is cut.
#[test]
fn a_flood_of_lines_waits_for_the_reader() {
    let dir = folder("flood");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
export default function () {
  for (let i = 0; i < 5000; i++) console.log("line", i);
  console.log("x".repeat(3 << 20));
}
"#,
    );
    assert_eq!(r.end, End::Done);
    assert!(r.report.contains("log     line 4999\n"), "the last line");
    assert_eq!(r.report.matches("log     line ").count(), 5000);
    assert!(r.report.contains("… (2097152 more characters)"));
}

#[test]
fn cryptography_matches_its_standards() {
    let dir = folder("crypto");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
import { bytes, hex, expect } from "apdustudio";
import { aes, tdes, des, cmac, mac, pad, unpad, sha1, sha256, hmac, random } from "apdustudio/crypto";
export default function () {
  const k = bytes("000102030405060708090a0b0c0d0e0f");
  expect(aes.ecb.encrypt(k, "00112233445566778899aabbccddeeff")).toEqual(bytes("69c4e0d86a7b0430d8cdb78070b4c55a"));
  const c = aes.cbc.encrypt(k, bytes("0f0e0d0c0b0a09080706050403020100"), "00112233445566778899aabbccddeeff");
  expect(aes.cbc.decrypt(k, bytes("0f0e0d0c0b0a09080706050403020100"), c)).toEqual(bytes("00112233445566778899aabbccddeeff"));
  expect(des.ecb.encrypt("133457799BBCDFF1", "0123456789ABCDEF")).toEqual(bytes("85E813540F0AB405"));
  expect(tdes.ecb.encrypt("133457799BBCDFF1133457799BBCDFF1", "0123456789ABCDEF")).toEqual(bytes("85E813540F0AB405"));
  expect(cmac.aes("2b7e151628aed2a6abf7158809cf4f3c", "")).toEqual(bytes("bb1d6929e95937287fa37d129b756746"));
  expect(hex(pad.iso9797m2("0102", 8), "")).toBe("0102800000000000");
  expect(hex(pad.iso9797m2("01020304050607", 8), "")).toBe("0102030405060780");
  expect(unpad.iso9797m2("0102800000000000")).toEqual(bytes("0102"));
  expect(hex(pad.pkcs7("01", 4), "")).toBe("01030303");
  expect(mac.alg3("7962D9ECE03D1ACD4C76089DCE131543", "72C29C2371CC9BDB65B779B8E8D37B29ECC154AA56A8799FAE2F498F76ED92F2" + "8000000000000000")).toEqual(bytes("5F1448EEA8AD90A7"));
  expect(hex(sha1("616263"), "")).toBe("A9993E364706816ABA3E25717850C26C9CD0D89D");
  expect(sha256(bytes("616263")).length).toBe(32);
  expect(hmac("sha256", "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b", "4869205468657265")).toEqual(bytes("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"));
  expect(random(8)).toHaveLength(8);
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(!r.report.contains("failed:"), "{}", r.report);
}

#[test]
fn rsa_and_curves_sign_agree_and_compute() {
    let dir = folder("pk");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
import { bytes, hex, concat, equal, expect } from "apdustudio";
import { rsa, ec, sha256, aes } from "apdustudio/crypto";
export default function () {
  // The textbook key: 65^17 mod 3233 = 2790, and back.
  expect(rsa.public({ n: "0CA1", e: "11" }, "0041")).toEqual(bytes("0AE6"));
  expect(rsa.private({ n: "0CA1", d: "0AC1" }, "0AE6")).toEqual(bytes("0041"));
  const k = rsa.generate(1024);
  expect(k.n).toHaveLength(128);
  for (const scheme of ["pkcs1", "pss"]) {
    const sig = rsa.sign(k, "616263", { scheme, hash: "sha1" });
    expect(rsa.verify({ n: k.n, e: k.e }, "616263", sig, { scheme, hash: "sha1" })).toBe(true);
    expect(rsa.verify(k, "616264", sig, { scheme, hash: "sha1" })).toBe(false);
  }
  expect(rsa.sign(k, sha256("616263"), { hashed: true })).toEqual(rsa.sign(k, "616263"));
  expect(rsa.decrypt(k, rsa.encrypt(k, "1234", { label: "4C" }), { label: "4C" })).toEqual(bytes("1234"));
  expect(rsa.fromSpki(rsa.toSpki(k)).n).toEqual(k.n);
  expect(rsa.fromPkcs8(rsa.toPkcs8(k)).d).toEqual(k.d);
  expect(() => rsa.sign(k, "00", { saltLength: 20 })).toThrow("unknown option saltLength");
  expect(() => rsa.sign(k, "00", { hashed: 1 })).toThrow("hashed is true or false, not a number");
  expect(() => rsa.sign(k, "00", { scheme: "pss", salt: "32" })).toThrow("salt is a number, not text");
  expect(() => aes.ecb.encrypt(bytes(16), bytes(16), bytes(16))).toThrow("aes.ecb takes (key, data)");
  expect(() => rsa.public({ n: "0CA1" }, "00")).toThrow("the key has no e");

  // RFC 6979, A.2.5.
  const d = "C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721";
  const key = { curve: "P-256", d, Q: ec.public({ curve: "P-256", d }) };
  expect(hex(key.Q, "").slice(2, 10)).toBe("60FED4BA");
  expect(hex(ec.sign(key, "73616D706C65"), "").slice(0, 8)).toBe("EFD48B2A");
  for (const curve of ec.curves) {
    const a = ec.generate(curve);
    const b = ec.generate(curve);
    expect(ec.ecdh(a, b)).toEqual(ec.ecdh(b, a.Q));
    const sig = ec.sign(a, "01", { format: "der" });
    expect(sig[0]).toBe(0x30);
    expect(ec.verify({ curve, Q: a.Q }, "01", sig, { format: "der" })).toBe(true);
    expect(ec.verify(a, "02", sig, { format: "der" })).toBe(false);
    // PACE's generic mapping: G' = s G + H, then keys on G'.
    const H = ec.mul(curve, b.d, a.Q);
    const G2 = ec.add(curve, ec.mul(curve, "0102"), H);
    const pa = ec.mul(curve, a.d, G2);
    const pb = ec.mul(curve, b.d, G2);
    expect(equal(ec.mul(curve, a.d, pb), ec.mul(curve, b.d, pa))).toBe(true);
    const short = ec.point(curve, a.Q, { compressed: true });
    expect(short).toHaveLength((a.Q.length + 1) / 2);
    expect(ec.point(curve, short)).toEqual(a.Q);
    expect(ec.fromPkcs8(ec.toPkcs8(a)).Q).toEqual(a.Q);
    expect(ec.fromSpki(ec.toSpki(a)).curve).toBe(curve);
  }
  expect(() => ec.generate("P-192")).toThrow("unknown curve");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(!r.report.contains("failed:"), "{}", r.report);
}

#[test]
fn bytes_and_tlv_are_built_and_read() {
    let dir = folder("bytes");
    let f = card();
    let r = run(
        &f,
        &dir,
        r#"
import { bytes, hex, concat, xor, equal, toNumber, fromNumber, toBigInt, toBase64, fromBase64, tlv, apdu, expect } from "apdustudio";
export default function () {
  const aid = bytes("F0 41 50 44 55 01");
  expect(hex(bytes("00 A4 04 00", aid.length, aid))).toBe("00 A4 04 00 06 F0 41 50 44 55 01");
  expect(hex(apdu(0x00, 0xA4, 0x04, 0x00, aid, 0))).toBe("00 A4 04 00 06 F0 41 50 44 55 01 00");
  expect(hex(apdu(0x00, 0xB0, 0x00, 0x00, null, 256))).toBe("00 B0 00 00 00");
  expect(hex(apdu(0x00, 0xB0, 0x00, 0x00, null, 512))).toBe("00 B0 00 00 00 02 00");
  expect(apdu(0x00, 0xD6, 0x00, 0x00, new Uint8Array(300)).length).toBe(4 + 3 + 300);
  expect(hex(xor("0F0F", "FF00"), "")).toBe("F00F");
  expect(equal(concat("01", [2], bytes(3)), "010203")).toBe(true);
  expect(toNumber("0102")).toBe(258);
  expect(toNumber("0201", true)).toBe(258);
  expect(hex(fromNumber(258, 4), "")).toBe("00000102");
  expect(toBigInt("FFFFFFFFFFFFFFFF")).toBe(18446744073709551615n);
  expect(toBase64("616263")).toBe("YWJj");
  expect(fromBase64("YWJjZA==")).toEqual(bytes("61626364"));
  const fci = bytes("6F 0E 84 06 F04150445501 A5 04 50 02 44 4D");
  const t = tlv.parse(fci);
  expect(t[0].tag).toBe(0x6F);
  expect(tlv.find(fci, 0x84).value).toEqual(aid);
  expect(tlv.find(fci, "50").value).toEqual(bytes("444D"));
  expect(hex(tlv.build(0x6F, tlv.build(0x84, aid)), "")).toBe("6F088406F04150445501");
  expect(hex(tlv.build(0xDF21, "01"), "")).toBe("DF210101");
  expect(tlv.build(0x53, new Uint8Array(200)).subarray(0, 3)).toEqual(bytes("53 81 C8"));
  expect(() => bytes("0G")).toBeDefined();
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(!r.report.contains("failed:"), "{}", r.report);
}

#[test]
fn iterations_call_the_function_again_and_stop_ends_a_loop() {
    let dir = folder("loop");
    let f = card();
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        "import { reader } from \"apdustudio\";\nlet n = 0;\nexport default function () { n++; console.log(\"call\", n); reader().send(\"0084000008\", { expect: \"*\" }); }\n",
    )
    .unwrap();
    let r = run_with(&f, &p, 3, Options::default(), |_| {});
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(r.report.contains("call 3"), "{}", r.report);
    assert!(r.report.contains("Iteration 3 of 3"), "{}", r.report);
    assert!(
        r.report.contains("Result: 3 commands, 3 passed, 0 failed"),
        "{}",
        r.report
    );
    // An endless loop ends at the time limit.
    std::fs::write(&p, "export default function () { for (;;) {} }\n").unwrap();
    let opts = Options {
        timeout: Some(std::time::Duration::from_millis(200)),
        ..Options::default()
    };
    let r = run_with(&f, &p, 1, opts, |_| {});
    let (failure, message) = failed_message(&r.end);
    assert_eq!(failure, Failure::Script);
    assert!(message.contains("time limit"), "{message}");
    // And Stop ends it.
    let handle = engine::start(&p, Options::default());
    let first = handle.requests.recv().expect("a request");
    assert!(matches!(first, host::Request::Params { .. }));
    if let host::Request::Params { reply, .. } = first {
        reply.send(Ok(Vec::new())).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    handle.stop();
    let end = loop {
        match handle.requests.recv().expect("the end") {
            host::Request::Finished(end) => break end,
            _ => continue,
        }
    };
    assert_eq!(end, End::Stopped);
    // Memory has a limit.
    std::fs::write(
        &p,
        "export default function () { const a = []; for (;;) a.push(new Array(1e6).fill(1)); }\n",
    )
    .unwrap();
    let opts = Options {
        memory: 32 << 20,
        ..Options::default()
    };
    let r = run_with(&f, &p, 1, opts, |_| {});
    let (_, message) = failed_message(&r.end);
    assert!(message.contains("memory"), "{message}");
}

#[test]
fn bits_read_and_write_fields_where_they_lie() {
    let dir = folder("bits");
    let r = run(
        &card(),
        &dir,
        r#"
import { Bits, BitWriter, expect, hex } from "apdustudio";
export default function () {
  const w = new BitWriter().write(1, 6).write(0x3FF, 10).write(5, 3).writeBytes("AB").write(2n ** 60n, 61);
  expect(w.length).toBe(6 + 10 + 3 + 8 + 61);
  const data = w.bytes();
  expect(data.length).toBe(11);
  const b = new Bits(data);
  expect(b.field("Version", 6, { 1: "Version 1" })).toEqual({ name: "Version", value: 1, bits: [0, 6], meaning: "Version 1" });
  expect(b.peek(10)).toBe(0x3FF);
  expect(b.read(10)).toBe(0x3FF);
  expect(b.field("Kind", 3, (v) => ({ meaning: "odd", problem: v > 4 ? "too big" : undefined }))).toEqual({ name: "Kind", value: 5, bits: [16, 3], meaning: "odd", problem: "too big" });
  expect(hex(b.readBytes(1))).toBe("AB");
  expect(b.readBigInt(61)).toBe(2n ** 60n);
  expect(b.remaining).toBe(0);
  expect(() => b.read(4)).toThrow("4 bits asked at bit 88, 0 left");
  expect(() => b.read(0)).not.toThrow();
  expect(() => new BitWriter().write(8, 3)).toThrow("doesn't fit in 3 bits");
  const g = new Bits("01 02 03").group("Header", (bits) => [bits.field("A", 8), bits.bytesField("B", 2)]);
  expect(g.bytes).toEqual([0, 3]);
  expect(g.children[0].bytes).toEqual([0, 1]);
  expect(hex(g.children[1].value)).toBe("02 03");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
}

#[test]
fn a_decoded_answer_reaches_the_exchange_its_values_the_script() {
    let dir = folder("decoded");
    let f = card();
    f.answer(
        &[0x00, 0xB2, 0x01, 0x3C, 0x03],
        &[0b0000_0111, 0xFF, 0x80, 0x90, 0x00],
    );
    let r = run(
        &f,
        &dir,
        r#"
import { reader, expect, Bits } from "apdustudio";
function environment(data) {
  const b = new Bits(data);
  return {
    name: "Environment",
    children: [
      b.field("Version", 6),
      b.group("Network", (bits) => [bits.field("Country", 10), bits.field("Region", 7, "North")]),
      b.field("Flag", 1, { 0: "Off", 1: "On" }),
    ],
  };
}
export default function () {
  const card = reader();
  const r = card.send("00 B2 01 3C 03", { decode: environment, expect: "90 00", plain: "00 B2 01 3C 00" });
  expect(r.values).toEqual({ Version: 1, Network: { Country: 0x3FF, Region: 64 }, Flag: 0 });
  expect(r.decoded.name).toBe("Environment");
  // No data, nothing to decode.
  const none = card.send("00 B0 00 00 02", { decode: environment });
  expect(none.decoded).toBe(undefined);
  expect(() => card.send("00 84 00 00 08", { decode: () => ({ name: "Bad", bits: [60, 8] }) })).toThrow("go past the 64 bits decoded");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    let (number, source, tree) = &r.host.decoded[0];
    assert_eq!(r.host.decoded.len(), 1);
    assert_eq!(*number, 1);
    assert_eq!(source, &[0b0000_0111, 0xFF, 0x80]);
    assert_eq!(tree.name, "Environment");
    assert_eq!(tree.children[0].at, Span::Bits { first: 0, len: 6 });
    assert_eq!(tree.children[1].children[1].meaning, "North");
    assert_eq!(tree.children[2].shown(), "Off");
    assert!(
        r.report
            .contains("[1]\n    card    00 B2 01 3C 03\n    plain   00 B2 01 3C 00\n"),
        "{}",
        r.report
    );
    assert!(r.report.contains("bits 0 to 5"), "{}", r.report);
    assert!(r.report.contains("Country"), "{}", r.report);
}

#[test]
fn the_built_in_decoders_give_their_trees_to_scripts() {
    let dir = folder("builtin");
    let r = run(
        &card(),
        &dir,
        r#"
import { bytes, expect } from "apdustudio";
import * as decode from "apdustudio/decode";
export default function () {
  const c = decode.command("00 A4 04 00 02 3F 00");
  expect(c.name).toBe("Command");
  expect(c.bytes).toEqual([0, 7]);
  const ins = c.children.find((f) => f.name === "INS");
  expect(ins.bytes).toEqual([1, 1]);
  const t = decode.tlv("6F 04 84 02 A0 00");
  expect(t.children[0].bytes).toEqual([0, 2]);
  expect(t.children[0].children[0].bytes).toEqual([2, 4]);
  expect(() => decode.tlv("84 05 A0")).toThrow("aren't wholly BER-TLV");
  // Asked for, BER-TLV is read whatever its first tag: here a primitive one ISO/IEC 7816-4 doesn't name.
  const counter = decode.tlv("DF 20 02 10 8A");
  expect(counter.children[0].bytes).toEqual([0, 5]);
  expect(counter.children[0].value).toEqual(bytes("10 8A"));
  // An answer alone is only guessed at; GET DATA's command says it is the object asked for.
  expect(decode.response("DF 20 02 10 8A 90 00").children[0].children).toBe(undefined);
  const got = decode.response("DF 20 02 10 8A 90 00", "80 CA DF 20 00");
  expect(got.children[0].meaning).toBe("5 bytes, read as BER-TLV");
  expect(decode.response("DF 20 02 10 8A 90 00", "80 CA DF 21 00").children[0].children).toBe(undefined);
  expect(decode.response("90 00").children.at(-1).bytes).toEqual([0, 2]);
  expect(decode.values({ name: "R", children: [{ name: "A", value: 1 }, { name: "A", value: 2 }] })).toEqual({ A: [1, 2] });
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
}

/// reader().contactless is null for a PC/SC reader. decode.contactless decodes what a phone tells
/// of a card of each technology as Card info shows it, in a tree that holds over its value; an
/// object that isn't one is refused with what is wrong. The values are made up.
#[test]
fn contactless_facts_are_null_for_pc_sc_and_decode_as_card_info_shows_them() {
    let dir = folder("contactless");
    let r = run(
        &card(),
        &dir,
        r#"
import { reader, bytes, expect } from "apdustudio";
import * as decode from "apdustudio/decode";
const none = {
  atqa: null, sak: null, applicationData: null, protocolInfo: null, pmm: null, systemCode: null,
  dsfid: null, responseFlags: null, historical: null, hiLayerResponse: null, storageClasses: [],
};
const names = (t) => t.children.map((f) => f.name);
export default function () {
  expect(reader().contactless).toBe(null);

  const a = { ...none, tech: "NFC-A", storage: false, uid: bytes("08 A1 23 45"), atqa: bytes("04 00"), sak: 0x20, historical: bytes("41 50 44 55") };
  const t = decode.contactless(a);
  expect(decode.checkTree(t, t.value).name).toBe("Contactless card");
  expect(t.meaning).toBe("A type A card that takes APDUs, as the phone gives it (the SAK of the last cascade level)");
  expect(t.value).toEqual(bytes("08 A1 23 45 04 00 20 41 50 44 55"));
  expect(names(t)).toEqual(["UID", "ATQA", "SAK", "Historical bytes"]);
  expect(t.children[2].bytes).toEqual([6, 1]);

  const b = { ...none, tech: "NFC-B", storage: false, uid: "A1 23 45 67", applicationData: "00 00 00 00", protocolInfo: "00 81 71", hiLayerResponse: "F0 41" };
  const tb = decode.contactless(b);
  decode.checkTree(tb, tb.value);
  expect(tb.meaning).toBe("A type B card that takes APDUs, as the phone gives it");
  expect(names(tb).at(-1)).toBe("Higher-layer response");

  const f = { ...none, tech: "NFC-F", storage: true, uid: "F0 41 50 44 55 01 A1 23", pmm: "00 00 00 00 00 00 00 00", systemCode: "A1 23" };
  const tf = decode.contactless(f);
  decode.checkTree(tf, tf.value);
  expect(names(tf)).toEqual(["IDm", "PMm", "System code"]);

  const v = { ...none, tech: "NFC-V", storage: true, uid: "A1 23 45 67 89 AB 41 F0", dsfid: 0, responseFlags: 0, storageClasses: ["MifareUltralight"] };
  const tv = decode.contactless(v);
  decode.checkTree(tv, tv.value);
  expect(tv.meaning).toBe("An NFC-V storage card, as the phone gives it");
  expect(names(tv)).toEqual(["UID", "DSFID", "Response flags", "Android's classes"]);

  expect(() => decode.contactless(null)).toThrow("contactless: takes reader().contactless, not null");
  expect(() => decode.contactless({ ...a, tech: "NFC-X" })).toThrow('tech is "NFC-A", "NFC-B", "NFC-F" or "NFC-V", not "NFC-X"');
  expect(() => decode.contactless({ ...a, storage: 1 })).toThrow("storage is true or false, not 1");
  expect(() => decode.contactless({ ...a, atqa: null })).toThrow("an NFC-A card's atqa is 2 bytes, not null");
  expect(() => decode.contactless({ ...v, dsfid: undefined })).toThrow("an NFC-V card's dsfid is a byte, and it is missing");
  expect(() => decode.contactless({ ...a, atqa: "04" })).toThrow("atqa is 2 bytes, not 1");
  expect(() => decode.contactless({ ...a, sak: 300 })).toThrow("sak is a byte, from 0 to 255, not 300");
  expect(() => decode.contactless({ ...v, storageClasses: ["Other"] })).toThrow('storageClasses: "Other" isn\'t one of MifareClassic, MifareUltralight');
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
}

#[test]
fn tag_dictionaries_name_and_read_tlv_objects() {
    let dir = folder("tags");
    let r = run(
        &card(),
        &dir,
        r#"
import { bytes, expect, Bits } from "apdustudio";
import { tlv, values, checkTree } from "apdustudio/decode";
export default function () {
  // A record (E1, private class) holding a counter, a bit set and a known value; A5/88 differs from 88.
  const data = bytes("E1 0B DF 20 02 10 8A 82 01 40 88 01 02 A5 03 88 01 01");
  const t = tlv(data, {
    tags: {
      "DF20": { name: "Counter", meaning: (v) => String(v[0] * 256 + v[1]) },
      "82": { name: "Profile", fields: (v) => { const b = new Bits(v); b.skip(1); return [b.field("Signed", 1, { 0: "No", 1: "Yes" })]; } },
      "88": { name: "Mode", meaning: { "02": "Two" } },
      "a5/88": "Inner",
      "A5": "Template",
    },
    reference: "My spec",
  });
  expect(checkTree(t, data).name).toBe("BER-TLV");
  const [rec, tmpl] = t.children;
  const [counter, profile, mode] = rec.children;
  expect([counter.name, counter.meaning, counter.reference]).toEqual(["Counter", "4234", "My spec"]);
  expect(counter.value).toEqual(bytes("10 8A"));
  expect(profile.children[0].bits).toEqual([73, 1]);
  expect(profile.children[0].meaning).toBe("Yes");
  expect([mode.name, mode.meaning]).toEqual(["Mode", "Two"]);
  expect([tmpl.name, tmpl.children[0].name]).toEqual(["Template", "Inner"]);
  expect(rec.name).toBe("Tag E1, private class");
  expect(values(t)["Tag E1, private class"].Counter).toEqual(bytes("10 8A"));
  // Mistakes say where they are.
  expect(() => tlv(data, { tag: {} })).toThrow('unknown option "tag"');
  expect(() => tlv(data, { tags: { "DF2": "X" } })).toThrow('tags["DF2"]: a key is a tag in hex');
  expect(() => tlv(data, { tags: { "82": { label: "X" } } })).toThrow('unknown key "label"');
  expect(() => tlv(data, { tags: { "82": { meaning: 3 } } })).toThrow("meaning is 3");
  expect(() => tlv(data, { tags: { "82": { fields: (v) => [{ name: "Far", bytes: [0, 2] }] } } })).toThrow("tlv: 82 > Far: bytes [0, 2] go past the value's 1 byte");
  expect(() => tlv(data, { tags: { "DF20": { meaning: (v) => v.nope.x } } })).toThrow("tlv: DF20: ");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
}

#[test]
fn text_reads_and_writes_as_utf8() {
    let dir = folder("text");
    let r = run(
        &card(),
        &dir,
        r#"
import { bytes, expect, fromText, toText } from "apdustudio";
export default function () {
  expect(fromText("APDUSTUDIO")).toEqual(bytes("41 50 44 55 53 54 55 44 49 4F"));
  expect(fromText("é€😀")).toEqual(bytes("C3 A9 E2 82 AC F0 9F 98 80"));
  expect(toText("C3 A9 E2 82 AC F0 9F 98 80")).toBe("é€😀");
  expect(toText("41 FF 42 C3")).toBe("A�B�");
  expect(toText("C0 80")).toBe("��");
  expect(() => bytes("APDU")).toThrow("fromText gives a text's bytes");
  expect(() => fromText(3)).toThrow("fromText takes text");
  // The web's TextEncoder and TextDecoder, for UTF-8.
  expect(new TextEncoder().encode("é€")).toEqual(bytes("C3 A9 E2 82 AC"));
  expect(new TextEncoder().encoding).toBe("utf-8");
  expect(new TextDecoder().decode(bytes("41 50 44 55"))).toBe("APDU");
  expect(new TextDecoder("UTF-8").decode(new Uint8Array([0xC3, 0xA9]).buffer)).toBe("é");
  expect(new TextDecoder().decode(new DataView(new Uint8Array([0x41, 0x42]).buffer, 1))).toBe("B");
  expect(() => new TextDecoder("latin1")).toThrow("TextDecoder reads UTF-8 only");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
}

#[test]
fn shown_values_and_forms_reach_the_host() {
    let dir = folder("show");
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        r#"
import { Bits, bytes, expect } from "apdustudio";
import { show, form } from "apdustudio/ui";
export default function () {
  const v = form("Holder", { name: { label: "Name" }, pin: { type: "hex", bytes: 2 } });
  expect(v.name).toBe("Ann");
  expect(v.pin).toEqual(bytes("1234"));
  show(bytes("01 02"), "Two bytes");
  const d = bytes("A5");
  show({ name: "R", children: [new Bits(d).field("X", 4)] }, { title: "Tree", bytes: d });
  show([{ a: 1, b: bytes("FF") }, { a: 2, c: "x" }], "Rows");
  show({ k: 1 });
  show("hello");
  expect(() => show({ name: "Bad", bits: [0, 9] }, { bytes: "00" })).toThrow("go past the 8 bits");
  expect(() => form("Nothing", {})).toThrow("no field to ask");
}
"#,
    )
    .unwrap();
    let r = run_with(&card(), &p, 1, Options::default(), |h| {
        h.answers.insert("name".into(), "Ann".into());
        h.answers.insert("pin".into(), "12 34".into());
    });
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert_eq!(r.host.asked, ["Name", "pin"]);
    let shown = &r.host.shown;
    assert_eq!(shown[0], ("Two bytes".into(), View::Bytes(vec![1, 2])));
    let View::Tree { source, tree } = &shown[1].1 else {
        panic!("{shown:?}")
    };
    assert_eq!(source, &[0xA5]);
    assert_eq!(tree.children[0].at, Span::Bits { first: 0, len: 4 });
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        shown[2].1,
        View::Table {
            columns: s(&["a", "b", "c"]),
            rows: vec![s(&["1", "FF", ""]), s(&["2", "", "x"])],
        }
    );
    assert_eq!(
        shown[3],
        (
            String::new(),
            View::Table {
                columns: s(&["Name", "Value"]),
                rows: vec![s(&["k", "1"])],
            }
        )
    );
    assert_eq!(shown[4], (String::new(), View::Text("hello".into())));
    assert!(r.report.contains("    show    Two bytes\n"), "{}", r.report);
    assert!(r.report.contains("0000  01 02"), "{}", r.report);
    assert!(r.report.contains("a  b   c\n"), "{}", r.report);
}

const SAM: &str = "Test SAM 0";

/// The card, and a SAM in a second reader that answers a cryptogram to the card's challenge.
fn card_and_sam() -> FakeSystem {
    let f = card();
    f.add_reader(SAM, &[0x3B, 0x8F]);
    f.answer_in(
        SAM,
        &[0x00, 0x88, 0x00, 0x00, 0x08, 1, 2, 3, 4, 5, 6, 7, 8, 0x00],
        &[0xC1, 0xC2, 0xC3, 0xC4, 0x90, 0x00],
    );
    f
}

fn run_readers(f: &FakeSystem, dir: &Path, source: &str) -> Ran {
    let p = dir.join("t.js");
    std::fs::write(&p, source).expect("write the script");
    run_with(f, &p, 1, Options::default(), |h| {
        h.names.insert("sam".into(), SAM.into());
    })
}

#[test]
fn the_run_s_time_counts_from_the_first_call_after_the_forms() {
    let dir = folder("begin");
    let p = dir.join("t.js");
    std::fs::write(
        &p,
        r#"
import { reader, apdu } from "apdustudio";
export const meta = { readers: ["card", "sam"] };
export default function () {
  reader("sam").send(apdu(0x00, 0x88, 0x00, 0x00, [1, 2, 3, 4, 5, 6, 7, 8], 0));
}
"#,
    )
    .expect("write the script");
    let r = run_with(&card_and_sam(), &p, 2, Options::default(), |h| {
        h.names.insert("sam".into(), SAM.into());
    });
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert_eq!(
        r.host.calls,
        ["params", "readers", "begin", "send", "send"],
        "{}",
        r.report
    );
}

#[test]
fn a_script_sends_to_each_reader_by_its_alias() {
    let dir = folder("readers");
    let f = card_and_sam();
    let r = run_readers(
        &f,
        &dir,
        r#"
import { reader, apdu, expect, hex } from "apdustudio";
export const meta = { readers: ["card", "sam"] };
export default function () {
  const card = reader("card");
  const sam = reader("sam");
  expect(reader()).toBe(card);
  expect(card.alias).toBe("card");
  expect(sam.name).toBe("Test SAM 0");
  expect(hex(sam.atr)).toBe("3B 8F");
  expect(hex(card.atr)).toBe("3B 02 14 50");
  const challenge = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  const r = sam.send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00");
  expect(r.reader).toBe("sam");
  expect(hex(r.data)).toBe("C1 C2 C3 C4");
  expect(() => reader("pin")).toThrow("the script's readers are card, sam (meta.readers)");
  sam.reconnect({ disposition: "unpower", share: "exclusive" });
  sam.disconnect("reset");
  expect(() => sam.atr).toThrow("disconnected");
}
"#,
    );
    assert_eq!(r.end, End::Done, "{}", r.report);
    assert!(
        r.report
            .contains("card is Test Reader 0, ATR 3B 02 14 50; sam is Test SAM 0, ATR 3B 8F"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("    card    00 84 00 00 08"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("    sam     00 88 00 00 08 01"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("sam reconnected (unpower), ATR 3B 8F"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("sam disconnected (reset)"),
        "{}",
        r.report
    );
    assert_eq!(f.sent_to(READER), vec![vec![0x00, 0x84, 0x00, 0x00, 0x08]]);
    assert_eq!(f.sent_to(SAM).len(), 1);
    let sent = f.sent();
    assert!(sent.contains(&Sent::Reconnect {
        share: Share::Exclusive,
        proto: Proto::Any,
        disp: Disp::PowerDown
    }));
    assert!(sent.contains(&Sent::Disconnect(Disp::Reset)));
}

#[test]
fn meta_readers_must_be_aliases() {
    let dir = folder("aliases");
    let f = card();
    for (readers, why) in [
        (r#"["card", "card"]"#, r#"meta.readers names "card" twice"#),
        (r#"["card", "2nd"]"#, r#""2nd" isn't an alias"#),
        (r#""card""#, "meta.readers is a list of aliases"),
        (
            r#"["a","b","c","d","e","f","g","h","i"]"#,
            "meta.readers names 9 readers: 8 at most",
        ),
    ] {
        let r = run(
            &f,
            &dir,
            &format!(
                "export const meta = {{ readers: {readers} }};\nexport default function () {{}}\n"
            ),
        );
        let (_, message) = failed_message(&r.end);
        assert!(message.contains(why), "{readers}: {message}");
    }
    // An alias with no meta.readers.
    let r = run(
        &f,
        &dir,
        r#"
import { reader } from "apdustudio";
export default function () { reader("sam").send("00 84 00 00 08"); }
"#,
    );
    let (_, message) = failed_message(&r.end);
    assert!(
        message.contains(r#"reader("sam"): the script names no readers"#),
        "{message}"
    );
}

#[test]
fn a_reader_with_no_reader_given_stops_the_run_before_it_starts() {
    let dir = folder("no-sam");
    let f = card_and_sam();
    let r = run(
        &f,
        &dir,
        r#"
export const meta = { readers: ["card", "sam"] };
export default function () {}
"#,
    );
    assert_eq!(r.end, End::NotStarted("no reader for sam".into()));
}

#[test]
fn control_takes_a_control_code_and_the_connected_card_reconnects() {
    let dir = folder("control");
    let f = card();
    let code = crate::card::ctl_code(3400);
    f.answer_control(code, &[0x01, 0x02], &[0x90, 0x00]);
    let r = run(
        &f,
        &dir,
        r#"
import { reader, controlCode, expect, hex } from "apdustudio";
export default function () {
  const card = reader();
  expect(card.alias).toBe(undefined);
  expect(hex(card.control("01 02", controlCode(3400)).bytes)).toBe("90 00");
  expect(hex(card.control("01 02", { code: controlCode(3400), expect: "90 00" }).bytes)).toBe("90 00");
  expect(() => card.control("01 02", -1)).toThrow("the code is a whole number");
  expect(() => card.reconnect({ disposition: "eject" })).toThrow('reconnect: disposition is "leave", "reset", "unpower"');
  card.reconnect();
  // In any case, as the command line and agents write them.
  card.reconnect({ protocol: "t1", share: "Shared", disposition: "LEAVE" });
  card.disconnect();
  card.send("00 84 00 00 08");
}
"#,
    );
    let (failure, message) = failed_message(&r.end);
    assert_eq!(failure, Failure::Check, "{}", r.report);
    assert!(message.contains("[3] no answer"), "{message}");
    assert_eq!(
        f.sent()
            .iter()
            .filter(|s| **s == Sent::Control(code, vec![0x01, 0x02]))
            .count(),
        2
    );
    assert!(f.sent().contains(&Sent::Reconnect {
        share: Share::Shared,
        proto: Proto::Any,
        disp: Disp::Reset
    }));
    assert!(
        r.report
            .contains("card reconnected (reset), ATR 3B 02 14 50"),
        "{}",
        r.report
    );
    assert!(
        r.report.contains("card disconnected (leave)"),
        "{}",
        r.report
    );
}

#[test]
fn the_console_keeps_its_variables_and_reaches_the_card() {
    let dir = folder("console");
    let f = card();
    let mut host = test_host(&f, 1);
    let c = engine::console(&dir, Options::default());
    let mut eval = |code: &str| {
        assert!(c.eval(code));
        match host::serve_until(&c.handle.requests, &mut host) {
            host::Served::Evaluated(v) => v,
            host::Served::Finished(end) => panic!("the console ended: {end:?}"),
        }
    };
    let some = |s: &str| Ok(Some(s.to_string()));
    assert_eq!(eval("let n = 6"), Ok(None));
    assert_eq!(eval("n * 7"), some("42"));
    assert_eq!(eval("const k = bytes('0A0B'); k"), some("0A 0B"));
    assert_eq!(eval("hex(k)"), some("\"0A 0B\""));
    assert_eq!(eval("({ value: 1, k })"), some("{ value: 1, k: <0A 0B> }"));
    assert_eq!(eval("await Promise.resolve(n + 1)"), some("7"));
    assert_eq!(eval("Promise.resolve(n + 2)"), some("8"));
    std::fs::write(dir.join("lib.js"), "export const twice = (x) => 2 * x;\n").unwrap();
    assert_eq!(
        eval("const lib = await import('./lib.js'); lib.twice(n)"),
        some("12")
    );
    assert_eq!(
        eval("reader().send('0084000008').data"),
        some("01 02 03 04 05 06 07 08")
    );
    assert_eq!(eval("sha256('').length + ec.curves.length"), some("37"));
    assert_eq!(
        eval("typeof decode.atr + typeof fs.readText"),
        some("\"functionfunction\"")
    );
    assert_eq!(eval("console.log('seen', k)"), Ok(None));
    let e = eval("function f() { throw new Error('boom') }\nf()").unwrap_err();
    assert!(e.starts_with("Error: boom"), "{e}");
    assert!(e.contains("console:1"), "{e}");
    let e = eval("n +").unwrap_err();
    assert!(e.starts_with("SyntaxError"), "{e}");
    assert_eq!(eval("n"), some("6"));
    // A name declared again: the error says why, and a block keeps its names to itself.
    let e = eval("const k = 1").unwrap_err();
    assert!(e.contains("redeclaration of 'k'"), "{e}");
    assert!(e.contains("put the code in a block"), "{e}");
    assert_eq!(eval("{ const k = 2; k * 3 }"), some("6"));
    assert_eq!(eval("{ const k = 3; k * 3 }"), some("9"));
    assert_eq!(
        eval("hex(new TextEncoder().encode('AB'))"),
        some("\"41 42\"")
    );
    // Stop ends the entry, not the console.
    let stop = c.handle.stopper();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        stop();
    });
    assert!(eval("for (;;) {}").is_err());
    t.join().unwrap();
    assert_eq!(eval("n"), some("6"));
    assert!(host.log.contains("seen 0A 0B"), "{}", host.log);
}

/// A stop that comes before the console's engine reaches the entry, while it still starts
/// (Esc at once on the first entry, an agent's call cancelled), ends that entry all the same.
#[test]
fn a_stop_that_comes_before_the_console_s_entry_starts_ends_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;
    let dir = folder("console-early-stop");
    let f = card();
    let mut host = test_host(&f, 1);
    let c = engine::console(&dir, Options::default());
    assert!(c.eval("for (;;) {}"));
    c.handle.stop();
    // A stop forgotten would leave the loop running: a second one, after 10 s, ends it and
    // fails the test.
    let late = Arc::new(AtomicBool::new(false));
    let (again, flag) = (c.handle.stopper(), late.clone());
    let (done, waited) = mpsc::channel::<()>();
    let t = std::thread::spawn(move || {
        if waited.recv_timeout(Duration::from_secs(10)).is_err() {
            flag.store(true, Ordering::Relaxed);
            again();
        }
    });
    let mut eval = |code: Option<&str>| {
        if let Some(code) = code {
            assert!(c.eval(code));
        }
        match host::serve_until(&c.handle.requests, &mut host) {
            host::Served::Evaluated(v) => v,
            host::Served::Finished(end) => panic!("the console ended: {end:?}"),
        }
    };
    let stopped = eval(None);
    let _ = done.send(());
    t.join().unwrap();
    assert!(
        !late.load(Ordering::Relaxed),
        "the early stop was forgotten"
    );
    assert!(stopped.is_err(), "{stopped:?}");
    // The stop was for that entry: the next one runs.
    assert_eq!(eval(Some("6 * 7")), Ok(Some("42".to_string())));
}
