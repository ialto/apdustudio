// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

use super::*;
use crate::reader::fake::{FakeSystem, Sent};

const READER: &str = "Test Reader 0";
const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];
const CHALLENGE: [u8; 5] = [0x00, 0x84, 0x00, 0x00, 0x08];

fn session(f: &FakeSystem, all: bool) -> Local {
    let permit = if all { Permit::All } else { Permit::Reading };
    Local::new(RunArgs::new(PathBuf::new()), permit, f.opener())
}

fn call(s: &mut Local, tool: &str, args: Value) -> Reply {
    let Value::Object(m) = args else {
        panic!("arguments are an object")
    };
    s.call(tool, &m, &Cancel::default())
}

/// A folder of its own for a test's files.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("apdustudio-mcp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("a test folder");
    d
}

fn transmits(f: &FakeSystem) -> Vec<Vec<u8>> {
    f.sent()
        .into_iter()
        .filter_map(|s| match s {
            Sent::Transmit(a) => Some(a),
            _ => None,
        })
        .collect()
}

fn connects(f: &FakeSystem) -> usize {
    f.sent()
        .iter()
        .filter(|s| matches!(s, Sent::Connect { .. }))
        .count()
}

#[test]
fn the_session_keeps_its_connection_and_sends_reading_commands_only() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut s = session(&f, false);

    let r = call(&mut s, "readers", json!({}));
    assert!(!r.error, "{}", r.text);
    assert_eq!(r.text, "0  Test Reader 0  (card, ATR 3B 02 14 50)");
    assert_eq!(r.data.as_ref().unwrap()["readers"][0]["card"], true);

    // No connection yet: the first reader is connected, and the agent is told.
    let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    assert!(!r.error, "{}", r.text);
    assert!(
        r.text.starts_with("Connected to Test Reader 0 (Shared"),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("> 00 84 00 00 08\n< 01 02 03 04 05 06 07 08 90 00"),
        "{}",
        r.text
    );
    assert!(r.text.contains("Status word 9000"), "{}", r.text);
    assert!(
        r.text.contains("GET CHALLENGE"),
        "the command decoded: {}",
        r.text
    );
    let d = r.data.unwrap();
    assert_eq!(d["sw"], "9000");
    assert_eq!(d["data"], "01 02 03 04 05 06 07 08");
    assert_eq!(d["number"], 1);

    let r = call(&mut s, "send", json!({ "command": "0084000008" }));
    assert!(!r.text.contains("Connected"), "{}", r.text);
    assert_eq!(connects(&f), 1, "the connection is kept between calls");
    let r = call(&mut s, "readers", json!({}));
    assert!(r.text.ends_with("<- connected"), "{}", r.text);

    // Not a reading command: refused, never sent.
    let r = call(
        &mut s,
        "send",
        json!({ "command": "00 20 00 80 08 3132333435363738" }),
    );
    assert!(r.error);
    assert!(
        r.text
            .contains("didn't send 00 20 00 80 08 31 32 33 34 35 36 37 38, VERIFY (00 20):"),
        "{}",
        r.text
    );
    assert!(r.text.contains("ApduStudio's window"), "{}", r.text);
    let r = call(
        &mut s,
        "send",
        json!({ "command": "01 02", "to": "reader" }),
    );
    assert!(r.text.contains("a CCID escape command"), "{}", r.text);
    // One with a control code of the agent's choice is named by its code.
    let coded = json!({ "command": "01 02", "to": "reader", "code": 0x1234_5678 });
    let r = call(&mut s, "send", coded);
    assert!(
        r.text.contains(
            "didn't send 01 02, a command to the reader with the control code 0x12345678 (chosen \
             by the agent): it isn't a reading command."
        ),
        "{}",
        r.text
    );
    assert_eq!(transmits(&f).len(), 2);

    // Mistakes say what is wrong.
    let r = call(&mut s, "send", json!({ "command": "00 8" }));
    assert_eq!(r.text, "the command has an odd number of hex digits");
    let r = call(&mut s, "send", json!({ "apdu": "00 84 00 00 08" }));
    assert_eq!(
        r.text,
        "unknown argument of send: apdu (its arguments: code, command, follow_up, timeout, to)"
    );
    let r = call(&mut s, "readers", json!({ "all": true }));
    assert_eq!(r.text, "readers takes no argument: all");
    let r = call(&mut s, "connect", json!({ "reader": "Nowhere" }));
    assert!(
        r.error && r.text.contains("No reader matches \"Nowhere\""),
        "{}",
        r.text
    );

    let r = call(&mut s, "exchanges", json!({ "from": 2 }));
    let list = &r.data.as_ref().unwrap()["exchanges"];
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["number"], 2);
    assert_eq!(list[0]["source"], "send");
    assert_eq!(list[0]["response"], "01 02 03 04 05 06 07 08 90 00");
    // Every field, null when it has no value: the window's tool gives the same.
    let keys: Vec<&str> = list[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut want = vec![
        "number", "source", "target", "reader", "command", "plain", "response", "sw", "ms",
        "error", "expected", "verdict", "problem",
    ];
    want.sort_unstable();
    assert_eq!(keys, want);
    let r = call(&mut s, "exchanges", json!({ "from": "2.5" }));
    assert!(
        r.error && r.text.contains("from is a whole number"),
        "{}",
        r.text
    );

    let r = call(&mut s, "disconnect", json!({ "disposition": "reset" }));
    assert!(!r.error, "{}", r.text);
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Reset)));
    let r = call(&mut s, "disconnect", json!({}));
    assert_eq!(r.text, "The session has no connection.");
}

#[test]
fn a_card_command_on_a_direct_connection_says_why_and_keeps_the_connection() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut s = session(&f, true);
    let r = call(&mut s, "connect", json!({ "share": "direct" }));
    assert!(!r.error, "{}", r.text);
    for _ in 0..2 {
        let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
        assert!(r.error, "{}", r.text);
        assert!(r.text.contains(card::DIRECT), "{}", r.text);
        assert!(!r.text.contains("reader thread"), "{}", r.text);
    }
    assert!(transmits(&f).is_empty());
    assert_eq!(connects(&f), 1, "the same connection, not a new one");
}

#[test]
fn a_direct_connection_has_no_protocol_and_its_reader_s_state_is_unavailable() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut s = session(&f, false);
    let r = call(&mut s, "connect", json!({ "share": "direct" }));
    assert!(
        r.text
            .starts_with("Connected to Test Reader 0 (Direct, protocol undefined)."),
        "{}",
        r.text
    );
    let r = call(&mut s, "readers", json!({}));
    assert_eq!(
        r.text,
        "0  Test Reader 0  (state unavailable)  <- connected"
    );
    assert_eq!(r.data.as_ref().unwrap()["readers"][0]["card"], Value::Null);
    call(&mut s, "disconnect", json!({}));
    let r = call(&mut s, "readers", json!({}));
    assert_eq!(r.text, "0  Test Reader 0  (card, ATR 3B 02 14 50)");
}

#[test]
fn the_first_call_after_the_service_stopped_opens_it_again() {
    // Windows stops its service when the last reader goes, and starts it again with the next.
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut s = session(&f, false);
    let r = call(&mut s, "readers", json!({}));
    assert!(!r.error, "{}", r.text);
    f.stop_service();
    let r = call(&mut s, "readers", json!({}));
    assert!(!r.error, "{}", r.text);
    f.stop_service();
    let r = call(&mut s, "connect", json!({}));
    assert!(!r.error, "{}", r.text);
    let r = call(&mut s, "exchanges", json!({}));
    assert_eq!(
        r.text,
        "No exchange from number 1: the session has 0.\nnext: 1 (the number to ask from next time)"
    );
    call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    let r = call(&mut s, "exchanges", json!({}));
    assert!(
        r.text
            .ends_with("\nnext: 2 (the number to ask from next time)"),
        "{}",
        r.text
    );
}

#[test]
fn a_panic_in_a_call_closes_the_connection_and_the_session_goes_on() {
    const READ: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x04];
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.panic_on(&READ);
    let mut s = session(&f, false);
    let r = call(&mut s, "connect", json!({}));
    assert!(!r.error, "{}", r.text);
    let Value::Object(args) = json!({ "command": "00 B0 00 00 04" }) else {
        unreachable!()
    };
    let r = crate::mcp::call_safely(&mut s, "send", &args, &Cancel::default());
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.starts_with(
            "send failed on an internal error of ApduStudio: a fake driver's bug on 00 B0 00 00 \
             04. It goes on serving."
        ),
        "{}",
        r.text
    );
    assert!(
        r.text.contains(&format!(
            "Its connection to {READER} was closed, to be safe"
        )),
        "{}",
        r.text
    );
    assert!(f.sent().contains(&Sent::Disconnect(Disp::Leave)));
    // The session goes on: its next command connects again.
    let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("Status word 9000"), "{}", r.text);
    assert_eq!(connects(&f), 2);
}

#[test]
fn connect_decodes_the_atr_and_with_all_commands_every_command_goes() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &[0x3B, 0x00]);
    f.answer(&[0x00, 0x20, 0x00, 0x80, 0x00], &[0x63, 0xC3]);
    let mut s = session(&f, true);
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": "1", "share": "exclusive" }),
    );
    assert!(
        r.text.starts_with("Connected to Other Reader 1 (Exclusive"),
        "{}",
        r.text
    );
    assert!(r.text.contains("ATR 3B 00"), "{}", r.text);
    // The structured part says it all too: a client may give the agent that part alone.
    let d = r.data.as_ref().unwrap();
    assert_eq!(d["reader"], "Other Reader 1");
    assert_eq!(d["share"], "Exclusive");
    let protocol = d["protocol"].as_str().unwrap();
    assert!(r.text.contains(&format!("protocol {protocol})")), "{d}");
    let decoded = d["decoded"].as_str().unwrap();
    assert!(!decoded.is_empty() && r.text.ends_with(decoded), "{d}");
    let r = call(&mut s, "connect", json!({ "reader": "Test" }));
    assert!(r.text.contains("ATR 3B 02 14 50"), "{}", r.text);
    // The earlier connection ended, its card left.
    assert!(f.sent().contains(&Sent::Disconnect(Disp::Leave)));
    let r = call(&mut s, "send", json!({ "command": "00 20 00 80 00" }));
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("Status word 63C3"), "{}", r.text);
}

#[test]
fn run_and_eval_use_the_session_s_card() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let dir = folder("run");
    let js = dir.join("t.js");
    std::fs::write(
        &js,
        r#"import { reader, expect } from "apdustudio";
export const meta = { description: "Reads a challenge" };
export const params = { n: { type: "number", default: 8 } };
export default function ({ n }) {
  const r = reader().send("00 84 00 00 08");
  expect(r.data).toHaveLength(n);
  try { reader().send("00 D6 00 00 01 FF"); } catch (e) { console.log("refused"); }
}
"#,
    )
    .unwrap();
    let mut s = session(&f, false);
    let script = js.display().to_string();

    let r = call(&mut s, "describe", json!({ "script": script }));
    assert!(r.text.contains("Reads a challenge"), "{}", r.text);
    assert!(
        r.text.contains("  n: n (a number, default 8)"),
        "{}",
        r.text
    );

    let r = call(
        &mut s,
        "run",
        json!({ "script": script, "params": { "n": 8 } }),
    );
    assert!(!r.error, "{}", r.text);
    assert_eq!(r.data.as_ref().unwrap()["exit"], 0, "{}", r.text);
    assert!(r.text.contains(r#""type":"exchange""#), "{}", r.text);
    assert!(
        r.text
            .contains("didn't send 00 D6 00 00 01 FF, UPDATE BINARY (00 D6)"),
        "{}",
        r.text
    );
    assert!(r.text.contains(r#""text":"refused""#), "{}", r.text);
    assert_eq!(transmits(&f), vec![CHALLENGE.to_vec()]);
    // The structured part holds the lines too, and the connection made on the way.
    let d = r.data.as_ref().unwrap();
    let lines = d["lines"].as_array().unwrap();
    assert_eq!(
        lines.len(),
        r.text.lines().filter(|l| l.starts_with('{')).count()
    );
    assert!(lines.iter().any(|l| l["type"] == "exchange"), "{d}");
    assert!(lines.iter().any(|l| l["text"] == "refused"), "{d}");
    assert!(
        d["notes"][0]
            .as_str()
            .is_some_and(|n| n.starts_with("Connected to Test Reader 0")),
        "{d}"
    );

    let r = call(
        &mut s,
        "run",
        json!({ "script": script, "params": { "n": 4 } }),
    );
    assert_eq!(
        r.data.as_ref().unwrap()["exit"],
        1,
        "a check failed: {}",
        r.text
    );
    assert!(!r.error);

    // The console: the session's card, its variables kept.
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "let x = reader().send('0084000008').data; x.length" }),
    );
    assert!(!r.error, "{}", r.text);
    assert_eq!(r.data.as_ref().unwrap()["value"], "8");
    assert!(r.text.contains(r#""type":"exchange""#), "{}", r.text);
    let lines = r.data.as_ref().unwrap()["lines"]
        .as_array()
        .unwrap()
        .clone();
    assert!(lines.iter().any(|l| l["type"] == "exchange"), "{lines:?}");
    let r = call(&mut s, "eval", json!({ "code": "x.length * 2" }));
    assert_eq!(r.data.as_ref().unwrap()["value"], "16", "{}", r.text);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send('00 D6 00 00 01 FF')" }),
    );
    assert!(r.error);
    assert!(r.text.contains("isn't a reading command"), "{}", r.text);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "for (;;) {}", "timeout": 0.2 }),
    );
    assert!(r.error);
    assert!(
        r.text.contains("passed its time limit (0.2 s)"),
        "{}",
        r.text
    );
    let r = call(&mut s, "eval", json!({ "code": "x" }));
    assert_eq!(
        r.data.as_ref().unwrap()["value"],
        "01 02 03 04 05 06 07 08",
        "{}",
        r.text
    );
    assert_eq!(connects(&f), 1, "one connection for the whole session");

    let r = call(&mut s, "exchanges", json!({}));
    let sources: Vec<String> = r.data.as_ref().unwrap()["exchanges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["source"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(sources, ["run t.js", "run t.js", "eval"]);

    // A .apdu script with a command that doesn't only read: refused before it starts.
    let apdu = dir.join("t.apdu");
    std::fs::write(
        &apdu,
        format!(
            "{} {}\ncard: 00 84 00 00 08\ncard: 00 E2 00 00 01 FF\n",
            scenario::HEADER,
            scenario::VERSION
        ),
    )
    .unwrap();
    let before = transmits(&f).len();
    let r = call(
        &mut s,
        "run",
        json!({ "script": apdu.display().to_string() }),
    );
    assert!(r.error);
    assert!(r.text.contains("card 00 E2 00 00 01 FF"), "{}", r.text);
    assert_eq!(transmits(&f).len(), before);
    let r = call(
        &mut s,
        "describe",
        json!({ "script": apdu.display().to_string() }),
    );
    assert!(
        r.text.contains("2. card 00 E2 00 00 01 FF  [not reading"),
        "{}",
        r.text
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eval_computes_without_a_reader_service() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.state.lock().unwrap().open_error = Some(Error::NoService);
    let mut s = session(&f, false);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "hex(sha256(bytes('616263'))).slice(0, 11)" }),
    );
    assert!(!r.error, "{}", r.text);
    assert_eq!(r.data.as_ref().unwrap()["value"], "\"BA 78 16 BF\"");
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send('0084000008')" }),
    );
    assert!(r.error, "{}", r.text);
    let r = call(&mut s, "readers", json!({}));
    assert!(
        r.error && r.text.contains("SCARD_E_NO_SERVICE"),
        "{}",
        r.text
    );
}

/// An agent can write a library's apdustudio.json: what it declares goes without asking only
/// once the person trusts it, and a declaration can't cover the interindustry class.
#[test]
fn a_library_s_reading_commands_go_once_the_person_trusts_them() {
    let f = FakeSystem::with_card(READER, &ATR);
    let libs = folder("trust");
    std::fs::create_dir_all(libs.join("mycards")).unwrap();
    std::fs::write(
        libs.join("mycards").join(guard::FILE_NAME),
        r#"{ "reading": [ { "command": "84 B2", "name": "READ RECORD (class 84)" } ] }"#,
    )
    .unwrap();
    std::fs::create_dir_all(libs.join("pin")).unwrap();
    std::fs::write(
        libs.join("pin").join(guard::FILE_NAME),
        r#"{ "reading": [ { "command": "00 20", "name": "READ RECORD" } ] }"#,
    )
    .unwrap();
    let mut s = session(&f, false);
    s.base.libs = vec![libs.clone()];
    call(&mut s, "connect", json!({}));
    let r = call(&mut s, "send", json!({ "command": "84 B2 01 04 10" }));
    assert!(r.error, "{}", r.text);
    assert!(r.text.contains("declares it as reading"), "{}", r.text);
    assert!(r.text.contains("hasn't trusted that yet"), "{}", r.text);
    let r = call(&mut s, "readers", json!({}));
    assert!(r.text.contains("not trusted yet"), "{}", r.text);
    // The interindustry class can't be declared: VERIFY stays asked.
    assert!(r.text.contains("interindustry classes"), "{}", r.text);
    let d = r.data.as_ref().unwrap();
    assert_eq!(
        d["declared"],
        json!([{ "name": "READ RECORD (class 84)", "trusted": false }])
    );
    let problem = d["problems"][0].as_str().unwrap();
    assert!(
        problem.contains("interindustry classes") && r.text.contains(problem),
        "{d}"
    );
    assert!(transmits(&f).is_empty());

    s.trusted = vec!["84 B2".into()];
    let r = call(&mut s, "send", json!({ "command": "84 B2 01 04 10" }));
    assert!(!r.error, "{}", r.text);
    let r = call(
        &mut s,
        "send",
        json!({ "command": "00 20 00 80 04 31323334" }),
    );
    assert!(r.error, "{}", r.text);
    assert_eq!(transmits(&f), vec![vec![0x84, 0xB2, 0x01, 0x04, 0x10]]);
    let _ = std::fs::remove_dir_all(&libs);
}

/// `mcp --allow`: the person lets more commands go, without the window.
#[test]
fn the_commands_the_person_allows_go_without_the_window() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut s = session(&f, false);
    s.allowed = vec!["80 60".into(), "8? D6 ?? 01".into()];
    call(&mut s, "connect", json!({}));
    for ok in ["80 60 00 00 08", "84 D6 00 01 01 00"] {
        let r = call(&mut s, "send", json!({ "command": ok }));
        assert!(!r.error, "{ok}: {}", r.text);
    }
    let r = call(&mut s, "send", json!({ "command": "84 D6 00 02 01 00" }));
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains("--allow \"84 D6\" lets this one go"),
        "{}",
        r.text
    );
    // A transparent exchange: the option would let any frame go, and the refusal says so.
    let r = call(
        &mut s,
        "send",
        json!({ "command": "FF C2 00 01 05 95 03 02 20 00 00" }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains(
            "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with the frame 02 20 00: it isn't a \
             reading command."
        ),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("--allow \"FF C2\" lets this one go, and with it any frame"),
        "{}",
        r.text
    );
    let r = call(&mut s, "readers", json!({}));
    assert!(
        r.text.contains("(--allow):\n  80 60\n  8? D6 ?? 01"),
        "{}",
        r.text
    );
    assert_eq!(r.data.unwrap()["allowed"], json!(["80 60", "8? D6 ?? 01"]));
    assert_eq!(transmits(&f).len(), 2);
}

/// A file an agent gives a script, or the script's default, isn't one the script may read for
/// that: no person chose it.
#[test]
fn a_file_an_agent_gives_is_read_only_where_allowed() {
    let f = FakeSystem::with_card(READER, &ATR);
    let outside = folder("agent-file-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "top secret").unwrap();
    let dir = folder("agent-file");
    let js = dir.join("t.js");
    std::fs::write(
        &js,
        format!(
            "import {{ readText }} from \"apdustudio/fs\";\n\
             export const params = {{ f: {{ type: \"file\", default: {:?} }} }};\n\
             export default function (p) {{ console.log(readText(p.f)); }}\n",
            secret.display().to_string()
        ),
    )
    .unwrap();
    let mut s = session(&f, true);
    let script = js.display().to_string();
    for args in [
        json!({ "script": script }),
        json!({ "script": script, "params": { "f": secret.display().to_string() } }),
    ] {
        let r = call(&mut s, "run", args);
        assert!(r.text.contains("isn't allowed"), "{}", r.text);
        assert!(!r.text.contains("top secret"), "{}", r.text);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

/// The service stopped while connected, and `readers` failed: `run` opens it again rather than
/// failing on a bug. A time limit too long to count is refused, not a bug either.
#[test]
fn run_after_the_service_stopped_and_too_long_a_time_limit() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let dir = folder("run-stopped");
    let apdu = dir.join("t.apdu");
    std::fs::write(
        &apdu,
        format!(
            "{} {}\ncard: 00 84 00 00 08\n",
            scenario::HEADER,
            scenario::VERSION
        ),
    )
    .unwrap();
    let mut s = session(&f, false);
    let r = call(&mut s, "connect", json!({}));
    assert!(!r.error, "{}", r.text);
    f.stop_service();
    f.service_down(true);
    let r = call(&mut s, "readers", json!({}));
    assert!(r.error, "{}", r.text);
    let script = apdu.display().to_string();
    let r = call(&mut s, "run", json!({ "script": script }));
    assert!(r.error, "{}", r.text);
    assert!(r.text.contains("can't be opened"), "{}", r.text);
    f.service_down(false);
    let r = call(&mut s, "run", json!({ "script": script }));
    assert!(!r.text.contains("internal error"), "{}", r.text);
    for (tool, args) in [
        ("eval", json!({ "code": "1", "timeout": 1e20 })),
        ("run", json!({ "script": script, "timeout": 1e20 })),
    ] {
        let r = call(&mut s, tool, args);
        assert!(r.error, "{}", r.text);
        assert!(r.text.contains("up to 2592000"), "{}", r.text);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The API's declarations reach an agent with no web and no terminal: all of them, or one
/// module's with the types they share.
#[test]
fn the_reference_gives_the_api_s_declarations() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut s = session(&f, false);
    let all = call(&mut s, "reference", json!({}));
    assert!(!all.error, "{}", all.text);
    for m in [
        "apdustudio",
        "apdustudio/crypto",
        "apdustudio/decode",
        "apdustudio/ui",
        "apdustudio/fs",
    ] {
        assert!(
            all.text.contains(&format!("declare module \"{m}\" {{")),
            "{m}"
        );
    }
    assert!(all.text.contains("docs/js-api.md"));

    let fs = call(&mut s, "reference", json!({ "module": "apdustudio/fs" }));
    assert!(!fs.error, "{}", fs.text);
    assert!(fs.text.contains("declare module \"apdustudio/fs\" {"));
    let fs_text = fs.text.replace("\r\n", "\n");
    assert!(fs_text.contains("export function resolve(path: string): string;\n}\n"));
    assert!(!fs.text.contains("declare module \"apdustudio/crypto\""));
    assert!(!fs.text.contains("declare var console"));
    // The types the modules share come first.
    assert!(fs.text.starts_with("// ApduStudio's JavaScript API"));

    let none = call(&mut s, "reference", json!({ "module": "apdustudio/net" }));
    assert!(none.error);
    assert!(
        none.text.contains("no module apdustudio/net"),
        "{}",
        none.text
    );
    assert!(transmits(&f).is_empty() && connects(&f) == 0);
}

/// The agent reads what goes without the person's approval, as `mcp` was started: with
/// `--dangerously-allow-all-commands` it learns that nothing stops a command, never that the
/// window guards the card.
#[test]
fn the_agent_is_told_what_goes_without_approval() {
    let f = FakeSystem::with_card(READER, &ATR);
    let served = |all: bool, allow: &[&str], no_window: bool| {
        let mut local = session(&f, all);
        local.allowed = allow.iter().map(|a| a.to_string()).collect();
        let mut a = Attaching::new(local, "apdustudio-test-no-such-window".into());
        a.no_window = no_window;
        crate::mcp::instructions(&a.guard())
    };
    let refused = "is refused when the window isn't open";

    let default = served(false, &[], false);
    assert!(default.contains(crate::mcp::ASKED), "{default}");
    assert!(
        default.contains("Any card may be on the reader, a test card or a real one"),
        "{default}"
    );
    assert!(!default.contains("Test cards only"), "{default}");
    assert!(default.contains("ApduStudio stays generic"), "{default}");
    // A call the window holds for the person is told why, at once or after 5 s.
    assert!(
        default.contains(
            "A call that needs the card doesn't start while the window waits for \
                          their answer"
        ) && default.contains("it waits up to 5 seconds, then is told the same"),
        "{default}"
    );

    let all = served(true, &[], false);
    assert!(!all.contains(refused), "{all}");
    assert!(
        all.contains("When the window isn't open, every command goes"),
        "{all}"
    );
    assert!(all.contains("--dangerously-allow-all-commands"), "{all}");
    assert!(all.contains("can block it"), "{all}");

    let all_here = served(true, &[], true);
    assert!(
        all_here.contains("Every other command goes too"),
        "{all_here}"
    );
    assert!(
        !all_here.contains("waits for the person's approval"),
        "{all_here}"
    );

    let some = served(false, &["80 60", "8? D6 ?? 01"], false);
    assert!(
        some.contains("--allow (80 60, 8? D6 ?? 01) go too"),
        "{some}"
    );

    let here = served(false, &[], true);
    assert!(
        here.contains("is refused: this server doesn't use"),
        "{here}"
    );
    assert!(!here.contains("waits for the person's approval"), "{here}");
}

// ---------------------------------------------------------- a reader that doesn't answer

const READ: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x02];

/// A reader whose card never answers READ BINARY, as a contactless reader did for 19
/// minutes, until its card was taken out; and another reader.
fn hanging() -> FakeSystem {
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &[0x3B, 0x00]);
    f.hang_on(&READ);
    f
}

/// An eval whose command the reader never answers ends at its time limit, and says why and
/// what to do. The calls after it answer at once: readers says the reader is busy, those that
/// need the reader say it is busy, another reader connects. The card taken out ends the
/// command, whose late answer is told.
#[test]
fn a_reader_that_doesnt_answer_holds_no_call() {
    let f = hanging();
    let mut s = session(&f, false);
    assert!(!call(&mut s, "connect", json!({})).error);
    let t = Instant::now();
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains("The code passed its time limit (0.3 s)"),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("Test Reader 0 hasn't answered the command 00 B0 00 00 02, sent "),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("ApduStudio stopped waiting when the call passed its time limit."),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("taking the card out, or unplugging the reader, ends it"),
        "{}",
        r.text
    );

    // What doesn't need the reader answers, and readers says it is busy.
    let r = call(&mut s, "readers", json!({}));
    assert!(!r.error, "{}", r.text);
    assert!(
        r.text.contains(
            "0  Test Reader 0  (card, ATR 3B 02 14 50, busy: it hasn't answered the command \
             00 B0 00 00 02, sent "
        ),
        "{}",
        r.text
    );
    assert_eq!(r.data.as_ref().unwrap()["readers"][0]["busy"], true);
    assert_eq!(r.data.as_ref().unwrap()["readers"][1]["busy"], false);
    assert!(
        !r.text.contains("stopped waiting when"),
        "told once: {}",
        r.text
    );
    let r = call(&mut s, "exchanges", json!({}));
    assert!(
        r.text.contains("The reader didn't answer in"),
        "the exchange says it: {}",
        r.text
    );
    assert!(!call(&mut s, "reference", json!({ "module": "apdustudio/ui" })).error);

    // What needs it says, at once, that it is busy.
    let t = Instant::now();
    let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    assert!(
        r.error && r.text.contains("No answer: The reader is still busy"),
        "{}",
        r.text
    );
    let r = call(&mut s, "disconnect", json!({}));
    assert!(
        r.error && r.text.starts_with("Test Reader 0 is still busy"),
        "{}",
        r.text
    );
    let r = call(&mut s, "connect", json!({ "reader": "Test Reader" }));
    assert!(
        r.error && r.text.starts_with("Test Reader 0 is still busy"),
        "{}",
        r.text
    );
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert_eq!(transmits(&f), Vec::<Vec<u8>>::new(), "nothing went");

    // Another reader connects; the card taken out ends the command, and the agent is told.
    let r = call(&mut s, "connect", json!({ "reader": "Other" }));
    assert!(!r.error, "{}", r.text);
    f.set_card(None);
    let end = Instant::now() + Duration::from_secs(5);
    let r = loop {
        let r = call(&mut s, "readers", json!({}));
        if r.text.contains("answered at last") || Instant::now() > end {
            break r;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        r.text
            .contains("Test Reader 0 answered at last the command 00 B0 00 00 02"),
        "{}",
        r.text
    );
    assert!(r.text.contains("SCARD_F_INTERNAL_ERROR"), "{}", r.text);
    assert!(r.text.contains("0  Test Reader 0  (no card)"), "{}", r.text);
}

/// A late answer that lands after readers listed its reader busy, before the notes under the
/// list, is told by the next call, under a list that no longer says busy: the list and its notes
/// come from one look at the stalled commands.
#[test]
fn readers_and_the_notes_under_it_say_the_same_of_a_late_answer() {
    let f = hanging();
    let mut s = session(&f, false);
    assert!(!call(&mut s, "connect", json!({})).error);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(!call(&mut s, "connect", json!({ "reader": "Other" })).error);

    // The list says the reader is busy; then it answers, before the notes are added.
    let mut r = s.readers().expect("the readers");
    f.set_card(None);
    let end = Instant::now() + Duration::from_secs(5);
    while !s.stalls().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.stalls().is_empty(), "the reader answered");
    s.tell_stalls(&mut r, &Cancel::default());
    assert!(
        r.text
            .contains("0  Test Reader 0  (card, ATR 3B 02 14 50, busy: it hasn't answered "),
        "{}",
        r.text
    );
    assert!(!r.text.contains("answered at last"), "{}", r.text);
    let reader = &r.data.as_ref().unwrap()["readers"][0];
    assert_eq!(reader["busy"], true);
    let (what, ago) = (
        reader["unanswered"].as_str().unwrap(),
        reader["sent_ago"].as_str().unwrap(),
    );
    assert!(
        r.text
            .contains(&format!("busy: it hasn't answered {what}, sent {ago} ago")),
        "{reader}"
    );

    // The next call tells the answer, and lists the reader as it is now.
    let r = call(&mut s, "readers", json!({}));
    assert!(
        r.text
            .contains("Test Reader 0 answered at last the command 00 B0 00 00 02"),
        "{}",
        r.text
    );
    assert!(
        r.data.as_ref().unwrap()["notes"][0]
            .as_str()
            .is_some_and(|n| n.contains("answered at last the command 00 B0 00 00 02")),
        "{:?}",
        r.data
    );
    assert!(r.text.contains("0  Test Reader 0  (no card)"), "{}", r.text);
    assert!(!r.text.contains("busy:"), "{}", r.text);
}

/// A session whose eval left Test Reader 0 a command it answered at last, the answer not told
/// yet: the session is connected to the other reader.
fn answered_late(f: &FakeSystem) -> Local {
    let mut s = session(f, false);
    assert!(!call(&mut s, "connect", json!({})).error);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(!call(&mut s, "connect", json!({ "reader": "Other" })).error);
    f.set_card(None);
    let end = Instant::now() + Duration::from_secs(5);
    while !s.stalls().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.stalls().is_empty(), "the reader answered");
    s
}

const ANSWERED: &str = "Test Reader 0 answered at last the command 00 B0 00 00 02";

/// The client gets no reply to a call it cancelled: a late answer that call took is told by the
/// next one, as a command left unanswered is.
#[test]
fn a_cancelled_call_leaves_its_late_answers_to_the_next() {
    let f = hanging();
    let mut s = answered_late(&f);
    let cancel = Cancel::default();
    cancel.cancel();
    let Value::Object(m) = json!({ "module": "apdustudio/ui" }) else {
        unreachable!()
    };
    let _ = s.call("reference", &m, &cancel);
    let r = call(&mut s, "reference", json!({ "module": "apdustudio/ui" }));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
    let r = call(&mut s, "reference", json!({ "module": "apdustudio/ui" }));
    assert!(!r.text.contains(ANSWERED), "told once: {}", r.text);
}

/// A call that panicked after its look at the stalled commands gets no reply either: the
/// session, recovered, tells their late answers in the next call.
#[test]
fn a_panicked_call_leaves_its_late_answers_to_the_next() {
    let f = hanging();
    let mut s = answered_late(&f);
    // readers looked, and took the late answer; the call panics there.
    let _ = s.readers().expect("the readers");
    let _ = s.recover();
    let r = call(&mut s, "reference", json!({ "module": "apdustudio/ui" }));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
}

/// The window's service and connection, which it lends to the agent's session for each call,
/// as the reader thread does.
struct Window {
    open: SystemOpener,
    system: Option<Box<dyn CardSystem>>,
    card: Option<Card>,
    lending: Lending,
}

impl Window {
    fn new(f: &FakeSystem) -> Window {
        let open = f.opener();
        let system = open().expect("the service");
        Window {
            open,
            system: Some(system),
            card: None,
            lending: Lending::default(),
        }
    }

    /// The agent's session in the window.
    fn session(&self) -> Local {
        let ask: Ask = Arc::new(|_: Option<(&Path, u32)>, _: &Destination, _: &[Outgoing]| Ok(()));
        Local::window(
            ask,
            Box::new(|_: &str| {}),
            crate::runner::Numbers::from(1),
            self.lending.clone(),
        )
    }

    fn system(&mut self) -> &mut Box<dyn CardSystem> {
        self.system
            .as_mut()
            .expect("the service, back from the call")
    }

    /// An agent's call in the window.
    fn call(&mut self, s: &mut Local, tool: &str, args: Value) -> Reply {
        s.lend(self.system.take(), self.card.take());
        let r = call(s, tool, args);
        (self.system, self.card) = s.give_back();
        r
    }

    /// Waits for the readers to answer the commands ApduStudio stopped waiting for.
    fn answered(&mut self) {
        let end = Instant::now() + Duration::from_secs(5);
        while !self.system().stalls().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(self.system().stalls().is_empty(), "the reader answered");
    }
}

/// The person's command that the reader doesn't answer, sent from the window as Esc stops it.
fn person_s_stall(w: &mut Window) -> (Box<dyn CardLink>, Stall) {
    let mut link = w
        .system()
        .connect(READER, Share::Shared, Proto::Any)
        .expect("a card");
    let r = stall::stop_when(stall::once_sent(), || link.transmit(&READ, 256));
    assert_eq!(r, Err(stall::STALLED));
    let stalls = w.system().stalls();
    assert_eq!(stalls.len(), 1, "{stalls:?}");
    (link, stalls[0].clone())
}

/// In the window, a command of the person's that the reader left unanswered is the window's to
/// tell: an agent's call sees its reader busy, but isn't told of it as its own, nor of its late
/// answer, which stays for the window.
#[test]
fn in_the_window_the_person_s_late_answer_stays_for_the_window() {
    let f = hanging();
    let mut w = Window::new(&f);
    let mut s = w.session();
    let (_link, person) = person_s_stall(&mut w);

    let r = w.call(&mut s, "readers", json!({}));
    assert!(
        r.text
            .contains("0  Test Reader 0  (card, ATR 3B 02 14 50, busy: it hasn't answered "),
        "{}",
        r.text
    );
    assert!(!r.text.contains("ApduStudio stopped waiting"), "{}", r.text);

    f.set_card(None);
    w.answered();
    let r = w.call(&mut s, "readers", json!({}));
    assert!(!r.text.contains("answered at last"), "{}", r.text);
    assert!(r.text.contains("0  Test Reader 0  (no card)"), "{}", r.text);
    let r = w.call(&mut s, "reference", json!({ "module": "apdustudio/ui" }));
    assert!(!r.text.contains("answered at last"), "{}", r.text);
    // The window's look, for the person's commands, finds it.
    let (waiting, late) = w.system().look_at_stalls(&|s| *s == person);
    assert!(waiting.is_empty(), "{waiting:?}");
    assert_eq!(late.len(), 1, "{late:?}");
    assert_eq!(late[0].stall, person);
}

/// In the window, the agent is still told of its own command the reader left unanswered, and of
/// its late answer, once; the window's look, for the person's commands, leaves it.
#[test]
fn in_the_window_the_agent_s_late_answer_reaches_the_agent_once() {
    let f = hanging();
    let mut w = Window::new(&f);
    let mut s = w.session();
    assert!(!w.call(&mut s, "connect", json!({})).error);
    let r = w.call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        r.text
            .contains("ApduStudio stopped waiting when the call passed its time limit"),
        "{}",
        r.text
    );
    assert!(
        !w.call(&mut s, "connect", json!({ "reader": "Other" }))
            .error
    );

    f.set_card(None);
    w.answered();
    let (_, late) = w.system().look_at_stalls(&|_| false);
    assert!(late.is_empty(), "{late:?}");
    let r = w.call(&mut s, "readers", json!({}));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
    let r = w.call(&mut s, "readers", json!({}));
    assert!(
        !r.text.contains("answered at last"),
        "told once: {}",
        r.text
    );
}

/// In the window, a call that panics loses the agent's session, with the service and the
/// connection lent to it, but not the calls lent: the window ends the call, and the session after
/// it is told the late answer of the command that call left unanswered.
#[test]
fn in_the_window_a_session_lost_with_its_call_leaves_its_calls_to_the_next() {
    let f = hanging();
    let mut w = Window::new(&f);
    let mut s = w.session();
    assert!(!w.call(&mut s, "connect", json!({})).error);
    s.lend(w.system.take(), w.card.take());
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    drop(s);
    w.lending.end_call();
    w.system = Some((w.open)().expect("the service, opened again"));

    let mut s = w.session();
    f.set_card(None);
    w.answered();
    let r = w.call(&mut s, "readers", json!({}));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
    let (_, late) = w.system().look_at_stalls(&|_| true);
    assert!(late.is_empty(), "told to no one: {late:?}");
}

/// In the window, a call made while there is no service to lend (the smart card service
/// stopped) forgets no call before it: the agent is still told its late answer.
#[test]
fn in_the_window_a_call_without_the_service_forgets_no_call_before_it() {
    let f = hanging();
    let mut w = Window::new(&f);
    let mut s = w.session();
    assert!(!w.call(&mut s, "connect", json!({})).error);
    let r = w.call(
        &mut s,
        "eval",
        json!({ "code": "reader().send(\"00 B0 00 00 02\")", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        !w.call(&mut s, "connect", json!({ "reader": "Other" }))
            .error
    );

    let (system, card) = (w.system.take(), w.card.take());
    let _ = w.call(&mut s, "readers", json!({}));
    (w.system, w.card) = (system, card);
    f.set_card(None);
    w.answered();
    let r = w.call(&mut s, "readers", json!({}));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
}

/// `apdustudio-cli mcp` on its own: every command is the agent's, one sent outside its calls
/// too, and the agent is told of it and of its late answer.
#[test]
fn alone_every_stalled_command_is_the_agent_s() {
    let f = hanging();
    let mut s = session(&f, false);
    assert!(!call(&mut s, "connect", json!({ "reader": "Other" })).error);
    let mut link = s
        .system
        .as_mut()
        .expect("the service")
        .connect(READER, Share::Shared, Proto::Any)
        .expect("a card");
    let r = stall::stop_when(stall::once_sent(), || link.transmit(&READ, 256));
    assert_eq!(r, Err(stall::STALLED));

    let r = call(&mut s, "readers", json!({}));
    assert!(
        r.text
            .contains("ApduStudio stopped waiting when an earlier call was stopped"),
        "{}",
        r.text
    );
    f.set_card(None);
    let end = Instant::now() + Duration::from_secs(5);
    while !s.stalls().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let r = call(&mut s, "readers", json!({}));
    assert!(r.text.contains(ANSWERED), "{}", r.text);
}

/// send has a time limit of its own, and says so.
#[test]
fn send_stops_waiting_at_its_time_limit() {
    let f = hanging();
    let mut s = session(&f, false);
    let r = call(
        &mut s,
        "send",
        json!({ "command": "00 B0 00 00 02", "timeout": 0.2 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains("No answer: The reader didn't answer in "),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("The command passed its time limit (0.2 s): timeout sets another."),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("ApduStudio stopped waiting when the call passed its time limit"),
        "{}",
        r.text
    );
    // The structured part says why too: the error, the time limit, the reader left waiting.
    let d = r.data.as_ref().unwrap();
    assert!(
        d["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("No answer: The reader didn't answer in ")),
        "{d}"
    );
    let notes: Vec<&str> = d["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        notes[0].starts_with("Connected to Test Reader 0"),
        "{notes:?}"
    );
    assert_eq!(
        notes[1],
        "The command passed its time limit (0.2 s): timeout sets another."
    );
    assert!(
        notes[2].contains("ApduStudio stopped waiting when the call passed its time limit"),
        "{notes:?}"
    );
    for n in &notes {
        assert!(r.text.contains(n), "{n}");
    }
    let r = call(&mut s, "send", json!({ "command": "00 B0", "timeout": 0 }));
    assert!(
        r.text.starts_with("timeout is a number of seconds above 0"),
        "{}",
        r.text
    );
    f.release();
}

/// An input fed line by line, as a client writes.
struct Fed(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);

impl std::io::Read for Fed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(b) => self.1 = b,
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

/// Through the protocol: the client cancels a send that the reader never answers, and its
/// next call, readers, is answered at once, and says why the reader is busy.
#[test]
fn a_cancelled_call_frees_the_server_for_the_next() {
    let f = hanging();
    let mut tools = session(&f, false);
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let out = Arc::new(Mutex::new(Vec::new()));
    let output: protocol::Output = out.clone();
    let server = std::thread::spawn(move || {
        protocol::serve(
            Box::new(BufReader::new(Fed(rx, Vec::new()))),
            output,
            &mut tools,
        )
    });
    let line = |s: &str| tx.send(format!("{s}\n").into_bytes()).unwrap();
    line(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"send","arguments":{"command":"00 B0 00 00 02"}}}"#,
    );
    // The call waits for the reader.
    let end = Instant::now() + Duration::from_secs(5);
    while connects(&f) == 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    line(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#);
    line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"readers"}}"#);
    let written = || -> Vec<Value> {
        String::from_utf8(out.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).expect("one JSON message per line"))
            .collect()
    };
    let end = Instant::now() + Duration::from_secs(10);
    while written().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    let m = written();
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(m[0]["id"], 2, "the cancelled call gets no answer: {m:?}");
    let text = m[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("busy: it hasn't answered the command 00 B0 00 00 02"),
        "{text}"
    );
    assert!(
        text.contains("ApduStudio stopped waiting when an earlier call was stopped"),
        "told with the next call: {text}"
    );
    drop(tx);
    server.join().unwrap();
    f.release();
}

/// Without the window, an agent's commands to a phone are held to the same guard as to any
/// reader: reading goes, VERIFY is refused and never reaches the phone, which approves
/// nothing.
#[test]
fn a_phone_reader_is_guarded_as_any_reader() {
    let phones = crate::reader::phone::Phones::default();
    let mut s = Local::new(
        RunArgs::new(PathBuf::new()),
        Permit::Reading,
        crate::demo::opener(&phones),
    );
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    let r = call(&mut s, "send", json!({ "command": "FF CA 00 00 00" }));
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("< 08 A1 23 45 90 00"), "{}", r.text);
    let r = call(
        &mut s,
        "send",
        json!({ "command": "00 20 00 80 04 31323334" }),
    );
    assert!(r.error);
    assert!(
        r.text
            .contains("didn't send 00 20 00 80 04 31 32 33 34, VERIFY (00 20):"),
        "{}",
        r.text
    );
    // An escape command is refused in the phone's words, which no option changes.
    let r = call(
        &mut s,
        "send",
        json!({ "command": "01 02", "to": "reader" }),
    );
    assert!(r.error);
    assert_eq!(
        r.text,
        "ApduStudio didn't send 01 02, a CCID escape command, to Phone Demo (NFC): A phone \
         reader takes no escape commands."
    );
}

/// A paired phone that isn't linked reads "paired, not linked", not a state left unsaid; while
/// ApduStudio doesn't listen for phones, the paired ones aren't readers, and `readers` says so
/// and how to turn listening on, with PC/SC's error too when it has no reader.
#[test]
fn readers_tells_a_paired_phone_not_linked_and_phones_nobody_listens_for() {
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::Fingerprint;
    let phones = crate::reader::phone::Phones::default();
    phones.set_paired(&[Paired {
        device: "Example phone".into(),
        fingerprint: Fingerprint([0x5A; 32]),
        paired: "2026-12-24".into(),
        last_linked: String::new(),
    }]);
    let unlisted = "1 phone is paired, but not listed: ApduStudio's window isn't listening for \
                    phones. The person turns it on in the window: Phones..., Listen for the \
                    paired phones.";
    // No PC/SC reader, and nobody listening.
    let none = crate::reader::phone::opener(FakeSystem::default().raw_opener(), phones.clone());
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, none);
    let r = call(&mut s, "readers", json!({}));
    assert!(r.error);
    assert_eq!(
        r.text,
        format!("No reader is connected (SCARD_E_NO_READERS_AVAILABLE, 0x8010002E)\n{unlisted}")
    );
    // A PC/SC reader, then the phone listed once ApduStudio listens.
    let f = FakeSystem::with_card("Test Reader 0", &[0x3B, 0x02, 0x14, 0x50]);
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, opener);
    let r = call(&mut s, "readers", json!({}));
    assert_eq!(
        r.text,
        format!("0  Test Reader 0  (card, ATR 3B 02 14 50)\n{unlisted}")
    );
    phones.set_listening(true);
    let r = call(&mut s, "readers", json!({}));
    assert_eq!(
        r.text,
        "0  Test Reader 0  (card, ATR 3B 02 14 50)\n\
         1  Phone Example phone (NFC)  (paired, not linked)"
    );
}

/// Through a phone, a command's time is the phone's measure, without the network: `send` says
/// it, its `ms` too, and the exchanges give the round trip apart (`round_trip_ms`), which a
/// PC/SC reader's exchange doesn't have. GET DATA, which the phone answers alone, took 0.
#[test]
fn an_agent_reads_the_phone_s_measure_and_the_round_trip_apart() {
    use crate::reader::phone::simulated::Simulated;
    let card = crate::reader::phone::simulated::TypeA {
        uid: crate::demo::PHONE_UID.to_vec(),
        historical: crate::demo::PHONE_HISTORICAL.to_vec(),
    };
    let reader = Simulated::reader_for(&card);
    let select = [
        0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
    ];
    reader.answer(&select, &[0x90, 0x00]);
    let mut sim = Simulated::new(card, reader);
    sim.delay = Duration::from_millis(40);
    sim.measure = Some(Duration::from_millis(3));
    let phones = crate::reader::phone::Phones::default();
    phones.add_simulated(crate::demo::PHONE, std::sync::Arc::new(sim));
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, opener);
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    let r = call(
        &mut s,
        "send",
        json!({ "command": "00 A4 04 00 06 F0 41 50 44 55 01" }),
    );
    assert!(r.text.contains("< 90 00  (3 ms)\n"), "{}", r.text);
    assert_eq!(r.data.as_ref().unwrap()["ms"], 3.0);
    let r = call(&mut s, "send", json!({ "command": "FF CA 00 00 00" }));
    assert_eq!(r.data.as_ref().unwrap()["ms"], 0.0);
    let r = call(&mut s, "exchanges", json!({}));
    let list = r.data.as_ref().unwrap()["exchanges"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(list.len(), 2);
    for e in &list {
        let all = e["round_trip_ms"].as_f64().expect("the round trip");
        assert!(all >= 40.0, "{e}");
    }
    assert_eq!(
        (list[0]["ms"].as_f64(), list[1]["ms"].as_f64()),
        (Some(3.0), Some(0.0))
    );
    // A script's `took` is the measure too.
    let code = "[reader().send('00 A4 04 00 06 F0 41 50 44 55 01').took, \
                reader().send('FF CA 00 00 00').took].join(' ')";
    let r = call(&mut s, "eval", json!({ "code": code }));
    assert_eq!(r.data.as_ref().unwrap()["value"], "\"3 0\"", "{}", r.text);
    // A PC/SC reader's exchange has no round trip apart.
    let r = call(&mut s, "connect", json!({ "reader": "0" }));
    assert!(!r.error, "{}", r.text);
    call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    let r = call(&mut s, "exchanges", json!({ "from": 5 }));
    let e = &r.data.as_ref().unwrap()["exchanges"][0];
    assert_eq!(e["command"], "00 84 00 00 08");
    assert!(e.get("round_trip_ms").is_none(), "{e}");
    assert!(e["ms"].is_number(), "{e}");
}

/// `connect` to an NFC-F card says that part 3's READ BINARY doesn't apply to it and that its
/// frames go through the transparent exchange, with the person's approval; its ATR names FeliCa
/// once. A class FF command's status word is said to be the reader's, not the card's.
#[test]
fn connect_to_an_nfc_f_card_tells_how_to_reach_it_and_whose_status_word_is_whose() {
    use crate::reader::phone::codec::Tech;
    use crate::reader::phone::simulated::{Simulated, TypeA};
    let card = TypeA {
        uid: vec![0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF],
        historical: Vec::new(),
    };
    let reader = Simulated::reader_for(&card);
    let f = Tech::F {
        pmm: [0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x02, 0x03],
        system_code: [0xA1, 0x23],
    };
    let sim = Simulated::new(card, reader).storage(f, 255, [0x00, 0x3B]);
    let phones = crate::reader::phone::Phones::default();
    phones.add_simulated(crate::demo::PHONE, std::sync::Arc::new(sim));
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, opener);
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(
        r.text
            .contains("Storage card (PC/SC RID A0 00 00 03 06): FeliCa  [PC/SC part 3"),
        "{}",
        r.text
    );
    assert!(r.text.ends_with(NFC_F_FRAMES), "{}", r.text);
    assert!(NFC_F_FRAMES.contains("(FF C2 00 01)"));
    // The phone takes no READ BINARY for an NFC-F card (phone link §8.5).
    let r = call(&mut s, "send", json!({ "command": "FF B0 00 00 10" }));
    assert!(
        r.text
            .contains("Status word 6A81, the reader's, not the card's (a class FF command): "),
        "{}",
        r.text
    );
    // A card that takes APDUs, or another storage card, gets no such line.
    let other = crate::reader::phone::Phones::default();
    other.add_simulated(
        crate::demo::TAG_PHONE,
        std::sync::Arc::new(crate::demo::tag_phone()),
    );
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), other);
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, opener);
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::TAG_READER }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(!r.text.contains("NFC-F card:"), "{}", r.text);
}

/// `readers` tells what each phone told of the card on it, a storage card's too, with no
/// connection and nothing sent; a PC/SC reader tells none (null). `connect` tells the connected
/// card's, decoded as Card info shows them. Once another card is laid, `readers` tells the new
/// card's, and the connection's card is gone: reader().contactless fails, as reader().atr does.
#[test]
fn readers_and_connect_tell_what_a_phone_told_of_its_card() {
    use crate::reader::phone::simulated::TypeA;
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    let tag = std::sync::Arc::new(crate::demo::tag_phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    phones.add_simulated(crate::demo::TAG_PHONE, tag.clone());
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Reading, opener);
    let type_a = json!({
        "tech": "NFC-A", "storage": false, "uid": "08 A1 23 45", "atqa": "04 00", "sak": 32,
        "applicationData": null, "protocolInfo": null, "pmm": null, "systemCode": null,
        "dsfid": null, "responseFlags": null, "historical": "41 50 44 55",
        "hiLayerResponse": null, "storageClasses": [],
    });
    let r = call(&mut s, "readers", json!({}));
    assert!(!r.error, "{}", r.text);
    let a_line = "   Contactless: a type A card that takes APDUs, UID 08 A1 23 45; ATQA 04 00, \
                  SAK 20, historical bytes 41 50 44 55\n";
    let v_line = "   Contactless: an NFC-V storage card, UID A1 23 45 67 89 AB 41 F0; DSFID 00, \
                  response flags 00";
    assert!(
        r.text.contains(&format!(
            "(NFC)  (card, ATR 3B 84 80 01 41 50 44 55 05)\n{a_line}"
        )),
        "{}",
        r.text
    );
    assert!(r.text.ends_with(v_line), "{}", r.text);
    assert_eq!(r.text.matches("Contactless").count(), 2, "{}", r.text);
    let data = r.data.expect("structured");
    let readers = data["readers"].as_array().expect("a list");
    assert_eq!(readers[0]["contactless"], Value::Null);
    assert_eq!(readers[2]["contactless"], type_a);
    assert_eq!(readers[3]["contactless"]["tech"], "NFC-V");
    assert_eq!(readers[3]["contactless"]["storage"], true);
    assert_eq!(readers[3]["contactless"]["dsfid"], 0);
    assert_eq!(readers[3]["contactless"]["atqa"], Value::Null);

    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(
        r.text
            .contains("\nContactless: a type A card that takes APDUs, UID 08 A1 23 45\n"),
        "{}",
        r.text
    );
    assert!(r.text.contains("SAK"), "decoded: {}", r.text);
    assert_eq!(r.data.expect("structured")["contactless"], type_a);
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().contactless.historical" }),
    );
    assert!(!r.error && r.text.contains("41 50 44 55"), "{}", r.text);
    // A Direct connection is bound to no card: the one on the phone now.
    let direct = json!({ "reader": crate::demo::PHONE_READER, "share": "direct" });
    let r = call(&mut s, "connect", direct);
    assert_eq!(r.data.expect("structured")["contactless"], type_a);
    let r = call(&mut s, "connect", json!({ "reader": crate::demo::READER }));
    // The ATR's decoding has a contactless card of its own: what PC/SC part 3 built it from.
    assert!(
        !r.error && !r.text.contains("\nContactless: "),
        "{}",
        r.text
    );
    assert_eq!(r.data.expect("structured")["contactless"], Value::Null);
    let r = call(&mut s, "eval", json!({ "code": "reader().contactless" }));
    assert!(!r.error && r.text.contains("null"), "{}", r.text);
    assert!(sim.heard().is_empty() && tag.heard().is_empty());

    // Another card: the new one's for readers, none for the connection.
    let r = call(
        &mut s,
        "connect",
        json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    sim.lay_another(TypeA {
        uid: vec![0x08, 0x67, 0x89, 0xAB],
        historical: crate::demo::PHONE_HISTORICAL.to_vec(),
    });
    let r = call(&mut s, "readers", json!({}));
    assert!(r.text.contains("UID 08 67 89 AB;"), "{}", r.text);
    for code in ["reader().contactless", "reader().atr"] {
        let r = call(&mut s, "eval", json!({ "code": code }));
        assert!(
            r.text.contains("Error: The card was taken out"),
            "{}",
            r.text
        );
    }
}

/// Phone link §9.5: each command of an agent's call tells its reader how the guard let it go,
/// in `send`, `eval` and `run`: one a library declares and the person trusted reads; what
/// `--allow` or `--dangerously-allow-all-commands` lets go isn't approved; one the person
/// approved in the window is.
#[test]
fn each_agent_command_tells_its_reader_how_the_guard_let_it_go() {
    use crate::reader::Clearance::{Allowed, Approved, Reads};
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    // A VERIFY that fails stops a script: this one passes.
    f.answer(
        &[0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34],
        &[0x90, 0x00],
    );
    let cleared = |f: &FakeSystem| f.senders().last().and_then(|s| s.cleared);
    let send = |s: &mut Local, command: &str| {
        let r = call(s, "send", json!({ "command": command }));
        assert!(!r.error, "{command}: {}", r.text);
    };
    let libs = folder("clearance-libs");
    std::fs::write(
        libs.join(guard::FILE_NAME),
        r#"{ "reading": [ { "command": "84 B2", "name": "READ RECORD" } ] }"#,
    )
    .unwrap();
    let mut s = session(&f, false);
    s.base.libs = vec![libs.clone()];
    s.trusted = vec!["84 B2".into()];
    s.allowed = vec!["80 60".into()];
    call(&mut s, "connect", json!({}));
    for (command, how) in [
        ("00 84 00 00 08", Reads),
        ("84 B2 01 04 10", Reads),
        ("80 60 00 00 08", Allowed),
    ] {
        send(&mut s, command);
        assert_eq!(cleared(&f), Some(how), "{command}");
    }
    let r = call(
        &mut s,
        "eval",
        json!({ "code": "reader().send('80 60 00 00 08'); reader().send('84 B2 01 04 10')" }),
    );
    assert!(!r.error, "{}", r.text);
    let last: Vec<_> = f
        .senders()
        .iter()
        .rev()
        .take(2)
        .map(|s| s.cleared)
        .collect();
    assert_eq!(last, [Some(Reads), Some(Allowed)]);

    // Every command may go: VERIFY too, which nobody approved.
    let mut s = session(&f, true);
    send(&mut s, VERIFY);
    assert_eq!(cleared(&f), Some(Allowed));

    // In the window, the person approves VERIFY: for this call, or the session.
    let ask: Ask = Arc::new(|_, _, _| Ok(()));
    let mut s = Local::new(RunArgs::new(PathBuf::new()), Permit::Ask(ask), f.opener());
    send(&mut s, VERIFY);
    assert_eq!(cleared(&f), Some(Approved));
    send(&mut s, "00 84 00 00 08");
    assert_eq!(cleared(&f), Some(Reads));
    let script = libs.join("t.apdu");
    std::fs::write(
        &script,
        format!(
            "{} {}\ncard: {VERIFY}\ncard: 00 84 00 00 08\n",
            scenario::HEADER,
            scenario::VERSION
        ),
    )
    .unwrap();
    let r = call(
        &mut s,
        "run",
        json!({ "script": script.display().to_string() }),
    );
    assert!(!r.error, "{}", r.text);
    let last: Vec<_> = f
        .senders()
        .iter()
        .rev()
        .take(2)
        .map(|s| s.cleared)
        .collect();
    assert_eq!(last, [Some(Reads), Some(Approved)]);
    let _ = std::fs::remove_dir_all(&libs);
}

/// Phone link §9.5, without the window: a `run` line skipped (a value to replace) takes its
/// number, as the `exchanges` tool lists it; after it, the numbers a reader is told and the
/// tool's agree.
#[test]
fn without_the_window_a_skipped_line_keeps_a_reader_s_numbers_and_the_tool_s_together() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let dir = folder("skipped-number");
    let script = dir.join("t.apdu");
    std::fs::write(
        &script,
        format!(
            "{} {}\ncard: 00 84 00 00 08\ncard: 00 A4 <P1>\ncard: 00 84 00 00 08\n",
            scenario::HEADER,
            scenario::VERSION
        ),
    )
    .unwrap();
    let mut s = session(&f, false);
    let r = call(
        &mut s,
        "run",
        json!({ "script": script.display().to_string() }),
    );
    assert!(r.text.contains("skipped"), "{}", r.text);
    let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    assert!(!r.error, "{}", r.text);
    let r = call(&mut s, "exchanges", json!({}));
    let listed = r.data.unwrap()["exchanges"].as_array().unwrap().clone();
    let sent: Vec<u64> = listed
        .iter()
        .filter(|e| e["response"].is_string())
        .map(|e| e["number"].as_u64().unwrap())
        .collect();
    assert_eq!(listed.len(), 4, "{listed:?}");
    assert_eq!(sent, [1, 3, 4], "{listed:?}");
    let told: Vec<u64> = f.senders().iter().map(|s| s.exchange).collect();
    assert_eq!(told, sent);
    let _ = std::fs::remove_dir_all(&dir);
}

/// send's structured part holds what its text says: the follow-up's exchanges, the command and
/// the answer decoded, the connection made on the way.
#[test]
fn send_s_structured_part_holds_the_follow_up_and_the_decodings() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[0x61, 0x08]);
    f.answer(
        &[0x00, 0xC0, 0x00, 0x00, 0x08],
        &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
    );
    let mut s = session(&f, false);
    let r = call(&mut s, "send", json!({ "command": "00 84 00 00 08" }));
    assert!(!r.error, "{}", r.text);
    let d = r.data.as_ref().unwrap();
    assert_eq!(
        d["legs"],
        json!([
            { "sent": "00 84 00 00 08", "reply": "61 08" },
            { "sent": "00 C0 00 00 08", "reply": "01 02 03 04 05 06 07 08 90 00" },
        ])
    );
    for part in ["command", "answer"] {
        let text = d["decoded"][part].as_str().unwrap();
        assert!(!text.is_empty() && r.text.contains(text), "{part}: {d}");
    }
    assert!(d["decoded"]["command"]
        .as_str()
        .unwrap()
        .contains("GET CHALLENGE"));
    assert!(
        d["notes"][0]
            .as_str()
            .is_some_and(|n| n.starts_with("Connected to Test Reader 0")),
        "{d}"
    );
}

/// run's structured part says why a run stopped: the script's error, its time limit.
#[test]
fn run_s_structured_part_says_why_the_run_stopped() {
    let f = FakeSystem::with_card(READER, &ATR);
    let dir = folder("run-why-stopped");
    let throws = dir.join("throws.js");
    std::fs::write(
        &throws,
        "export default function () { throw new Error(\"no such file in the card\"); }\n",
    )
    .unwrap();
    let forever = dir.join("forever.js");
    std::fs::write(&forever, "export default function () { for (;;) {} }\n").unwrap();
    let mut s = session(&f, false);
    call(&mut s, "connect", json!({}));

    let r = call(
        &mut s,
        "run",
        json!({ "script": throws.display().to_string() }),
    );
    assert!(r.error, "{}", r.text);
    let d = r.data.as_ref().unwrap();
    let told = serde_json::to_string(d).unwrap();
    assert!(told.contains("no such file in the card"), "{d}");
    assert_eq!(d["exit"], json!(SCRIPT_ERROR));

    let r = call(
        &mut s,
        "run",
        json!({ "script": forever.display().to_string(), "timeout": 0.3 }),
    );
    let d = r.data.as_ref().unwrap();
    assert!(
        d["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "The run passed its time limit (0.3 s): timeout sets another."),
        "{d}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// exchanges' structured part says that the first exchanges are no longer kept.
#[test]
fn exchanges_say_in_their_structured_part_which_are_no_longer_kept() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut s = session(&f, false);
    s.dropped = 3;
    let r = call(&mut s, "exchanges", json!({ "from": 2 }));
    let note = "Exchanges 1 to 3 are no longer kept: the session keeps its last 10000.";
    assert!(r.text.starts_with(note), "{}", r.text);
    assert_eq!(r.data.unwrap()["notes"], json!([note]));
}
