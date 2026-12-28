// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

use std::io::{BufReader, Read};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use super::*;

/// Tools that say what they were called with; `wait` waits for its cancel, `panic` panics.
#[derive(Default)]
struct Echo {
    client: String,
    started: Option<Sender<()>>,
}

impl Tools for Echo {
    fn client(&mut self, name: &str) {
        self.client = name.to_string();
    }

    fn call(&mut self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Reply {
        if name == "eval" && args.get("code").and_then(Value::as_str) == Some("panic") {
            panic!("a bug in the tool");
        }
        if name == "eval" && args.get("code").and_then(Value::as_str) == Some("wait") {
            if let Some(s) = &self.started {
                let _ = s.send(());
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            return Reply::text(if cancel.timed_out() {
                "timed out"
            } else {
                "cancelled"
            });
        }
        Reply {
            text: format!("{name} {} by {}", Value::Object(args.clone()), self.client),
            data: Some(json!({ "tool": name })),
            error: name == "disconnect",
        }
    }

    fn recover(&mut self) -> Option<String> {
        Some("Its state was dropped.".into())
    }
}

/// An input fed line by line, as a client writes.
struct Lines(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Lines {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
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

/// What a test serves with: the input's feed, the output, the server's thread.
type Served = (
    Sender<Vec<u8>>,
    Arc<Mutex<Vec<u8>>>,
    std::thread::JoinHandle<()>,
);

/// Serves `tools` on a thread; returns what feeds the input, and the output's messages.
fn start(mut tools: Echo) -> Served {
    let (tx, rx) = mpsc::channel();
    let out = Arc::new(Mutex::new(Vec::new()));
    let output: Output = out.clone();
    let t = std::thread::spawn(move || {
        serve(
            Box::new(BufReader::new(Lines(rx, Vec::new()))),
            output,
            &mut tools,
        )
    });
    (tx, out, t)
}

fn messages(out: &Arc<Mutex<Vec<u8>>>) -> Vec<Value> {
    let text = String::from_utf8(out.lock().unwrap().clone()).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).expect("one JSON message per line"))
        .collect()
}

/// Serves these lines, then the input ends; returns the messages written.
fn exchange(lines: &[&str]) -> Vec<Value> {
    let (tx, out, t) = start(Echo::default());
    for l in lines {
        tx.send(format!("{l}\n").into_bytes()).unwrap();
    }
    drop(tx);
    t.join().unwrap();
    messages(&out)
}

#[test]
fn initialize_lists_and_calls_the_tools() {
    let m = exchange(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":"three","method":"tools/call","params":{"name":"send","arguments":{"command":"00 84 00 00 08"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"readers"}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"disconnect","arguments":{}}}"#,
    ]);
    assert_eq!(m.len(), 5, "{m:?}");
    let init = &m[0]["result"];
    assert_eq!(m[0]["id"], 1);
    assert_eq!(init["protocolVersion"], "2025-06-18");
    assert_eq!(init["serverInfo"]["name"], "apdustudio");
    assert_eq!(init["serverInfo"]["version"], crate::app::APP_VERSION);
    assert!(init["capabilities"]["tools"].is_object());
    assert!(init["capabilities"]["prompts"].is_object());
    assert!(init["instructions"]
        .as_str()
        .unwrap()
        .contains("the person answers for the cards they use"));

    let tools = m[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "readers",
            "connect",
            "disconnect",
            "send",
            "describe",
            "run",
            "eval",
            "exchanges",
            "reference"
        ]
    );
    for t in tools {
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{t}");
        assert!(
            schema["properties"].is_object(),
            "{t}: its properties aren't JSON"
        );
        for r in schema["required"].as_array().unwrap() {
            assert!(schema["properties"][r.as_str().unwrap()].is_object(), "{t}");
        }
    }
    let send = &tools[3];
    assert_eq!(send["inputSchema"]["required"], json!(["command"]));
    assert_eq!(send["annotations"]["readOnlyHint"], false);
    assert_eq!(send["annotations"]["destructiveHint"], true);
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
    // Connecting writes nothing to the card: a client needn't warn of it.
    assert_eq!(tools[1]["name"], "connect");
    assert_eq!(tools[1]["annotations"]["destructiveHint"], false);

    assert_eq!(m[2]["id"], "three");
    let r = &m[2]["result"];
    assert_eq!(
        r["content"][0]["text"],
        r#"send {"command":"00 84 00 00 08"} by claude-code"#
    );
    assert_eq!(r["content"][0]["type"], "text");
    assert_eq!(r["structuredContent"]["tool"], "send");
    assert_eq!(r["isError"], false);
    assert_eq!(
        m[3]["result"]["content"][0]["text"],
        "readers {} by claude-code"
    );
    assert_eq!(m[4]["result"]["isError"], true);
}

#[test]
fn the_prompts_are_listed_and_filled_with_the_arguments_given_or_their_defaults() {
    let m = exchange(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"prompts/list"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"prompts/get","params":{"name":"explore_card","arguments":{"reader":"Identive 0"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"prompts/get","params":{"name":"write_library","arguments":{"card":"  ","folder":null}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"prompts/get","params":{"name":"explain_exchange"}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"haiku"}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"prompts/get","params":{"name":"explore_card","arguments":{"card":"x"}}}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"prompts/get","params":{"name":"explore_card","arguments":{"reader":1}}}"#,
        r#"{"jsonrpc":"2.0","id":8,"method":"prompts/get","params":{}}"#,
    ]);
    let by_id = |id: i64| m.iter().find(|x| x["id"] == id).unwrap();
    let list = by_id(1)["result"]["prompts"].as_array().unwrap();
    let names: Vec<&str> = list.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "explore_card",
            "write_library",
            "test_script",
            "explain_exchange"
        ]
    );
    for p in list {
        assert!(
            p["title"].is_string() && p["description"].is_string(),
            "{p}"
        );
        for a in p["arguments"].as_array().unwrap() {
            assert_eq!(a["required"], false, "{p}");
        }
    }
    let text = |id: i64| {
        let r = &by_id(id)["result"];
        assert_eq!(r["messages"][0]["role"], "user", "{r}");
        assert_eq!(r["messages"][0]["content"]["type"], "text", "{r}");
        r["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(text(2).starts_with("With ApduStudio's tools, explore the card in Identive 0, with"));
    // Blank or null: the default.
    let library = text(3);
    assert!(library
        .starts_with("Write an ApduStudio library for the card in the reader, in a new subfolder"));
    assert!(text(4).starts_with("Explain the last exchange of"));
    for id in 2..=4 {
        assert!(
            !text(id).contains('{'),
            "every argument replaced: {}",
            text(id)
        );
    }
    let error = |id: i64| {
        let e = &by_id(id)["error"];
        assert_eq!(e["code"], INVALID_PARAMS, "{e}");
        e["message"].as_str().unwrap().to_string()
    };
    assert_eq!(error(5), "unknown prompt: haiku");
    assert_eq!(
        error(6),
        "unknown argument of explore_card: card (its arguments: reader)"
    );
    assert_eq!(error(7), "reader is text");
    assert_eq!(error(8), "prompts/get needs a prompt's name");
}

#[test]
fn every_prompt_names_its_arguments_in_its_text_and_shows_without_braces() {
    for p in prompts::PROMPTS {
        for a in p.args {
            assert!(
                p.text.contains(&format!("{{{}}}", a.name)),
                "{}: {{{}}} in its text",
                p.name,
                a.name
            );
        }
        let shown = p.shown();
        assert!(
            !shown.contains('{') && !shown.contains('}'),
            "{}: {shown}",
            p.name
        );
        assert!(!shown.contains("  "), "{}: a double space", p.name);
    }
}

#[test]
fn an_exchange_s_time_is_to_the_microsecond() {
    assert_eq!(millis(Duration::from_nanos(20_084_999)), 20.085);
    assert_eq!(millis(Duration::from_micros(12_814)), 12.814);
    assert_eq!(
        json!(millis(Duration::from_nanos(20_084_999))).to_string(),
        "20.085"
    );
}

#[test]
fn a_tool_s_panic_is_an_error_for_the_agent_and_the_server_goes_on() {
    let out = exchange(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"eval","arguments":{"code":"panic"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"readers"}}"#,
    ]);
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0]["id"], 1);
    assert_eq!(out[0]["result"]["isError"], true);
    let text = out[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        text,
        format!(
            "eval failed on an internal error of ApduStudio: a bug in the tool. It goes on \
             serving. Its state was dropped. This is a bug: please report it at {ISSUES}."
        )
    );
    assert_eq!(out[1]["id"], 2);
    assert_eq!(out[1]["result"]["isError"], false, "{}", out[1]);
}

#[test]
fn mistakes_get_json_rpc_errors() {
    let m = exchange(&[
        "this isn't JSON",
        r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"format"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"eval","arguments":[1]}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/unknown"}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
    ]);
    let by_id = |id: Value| {
        m.iter()
            .find(|x| x["id"] == id)
            .unwrap_or_else(|| panic!("{id}: {m:?}"))
    };
    let code = |id: Value| by_id(id)["error"]["code"].as_i64();
    assert_eq!(code(Value::Null), Some(PARSE_ERROR));
    assert_eq!(code(json!(1)), Some(METHOD_NOT_FOUND));
    assert_eq!(code(json!(2)), Some(INVALID_PARAMS));
    assert_eq!(code(json!(3)), Some(INVALID_PARAMS));
    assert_eq!(code(json!(4)), Some(INVALID_PARAMS));
    assert_eq!(by_id(json!(2))["error"]["message"], "unknown tool: format");
    assert_eq!(by_id(json!(5))["result"], json!({}));
    // A version it doesn't know: its latest.
    assert_eq!(by_id(json!(6))["result"]["protocolVersion"], VERSIONS[0]);
    assert_eq!(m.len(), 7);
}

/// A line that isn't text, an empty batch and a message that isn't an object get errors, and
/// the server goes on.
#[test]
fn lines_that_are_no_messages_are_refused_and_the_server_goes_on() {
    let (tx, out, t) = start(Echo::default());
    for l in [
        &b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}\n"[..],
        b"[]\n",
        b"[1, {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}]\n",
        b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n",
    ] {
        tx.send(l.to_vec()).unwrap();
    }
    drop(tx);
    t.join().unwrap();
    let m = messages(&out);
    let codes: Vec<Option<i64>> = m.iter().map(|x| x["error"]["code"].as_i64()).collect();
    assert_eq!(
        codes,
        [
            Some(PARSE_ERROR),
            Some(INVALID_REQUEST),
            Some(INVALID_REQUEST),
            None,
            None
        ],
        "{m:?}"
    );
    assert_eq!(m[3]["id"], 2);
    assert_eq!(m[4]["id"], 3);
}

#[test]
fn a_cancel_stops_the_running_tool_and_a_ping_is_answered_meanwhile() {
    let (started, wait) = mpsc::channel();
    let (tx, out, t) = start(Echo {
        started: Some(started),
        ..Echo::default()
    });
    let line = |s: &str| tx.send(format!("{s}\n").into_bytes()).unwrap();
    line(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"eval","arguments":{"code":"wait"}}}"#,
    );
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    line(r#"{"jsonrpc":"2.0","id":8,"method":"ping"}"#);
    let deadline = Instant::now() + Duration::from_secs(5);
    while messages(&out).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        messages(&out),
        [json!({"jsonrpc":"2.0","id":8,"result":{}})]
    );
    line(
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7,"reason":"the user stopped it"}}"#,
    );
    // Cancelled before it starts: never run, never answered.
    line(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":9}}"#);
    line(r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"readers"}}"#);
    line(r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"readers"}}"#);
    drop(tx);
    t.join().unwrap();
    let m = messages(&out);
    // The cancelled call gets no answer.
    let ids: Vec<&Value> = m.iter().map(|x| &x["id"]).collect();
    assert_eq!(ids, [&json!(8), &json!(10)], "{m:?}");
}

#[test]
fn a_time_limit_cancels_and_says_so() {
    let cancel = Cancel::default();
    let stopped = Arc::new(AtomicBool::new(false));
    let s = stopped.clone();
    cancel.on_cancel(move || s.store(true, Ordering::Relaxed));
    let _watchdog = cancel.after(Duration::from_millis(20));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !stopped.load(Ordering::Relaxed) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(cancel.cancelled() && cancel.timed_out());

    // Dropped in time: nothing happens, even when the watchdog's thread runs past the limit only.
    let calm = Cancel::default();
    let (watchdog, ended) = mpsc::channel();
    drop(watchdog);
    calm.watch(&ended, Duration::ZERO, Instant::now(), Duration::ZERO);
    drop(calm.after(Duration::from_millis(250)));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!calm.cancelled());

    let r = Reply::from_json(&Reply::error("no card").to_json());
    assert_eq!(r, Reply::error("no card"));
}

/// The example library's declaration reads: GET DATA of its DFxx objects reads once trusted.
#[test]
fn the_example_library_declares_its_reading_command() {
    let lib = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/js/lib");
    let g = guard::Guard::load(std::slice::from_ref(&lib), &[]);
    assert!(g.problems.is_empty(), "{:?}", g.problems);
    assert_eq!(g.declared.len(), 1, "{:?}", g.declared);
    let pattern = g.declared[0].text();
    let g = guard::Guard::load(&[lib], &[pattern]);
    assert!(g
        .reading(
            crate::scenario::Target::Card,
            &[0x80, 0xCA, 0xDF, 0x20, 0x00]
        )
        .is_some());
}

/// The time a call's clock is stopped (an approval shows) doesn't count in its time limit, and
/// pauses nest.
#[test]
fn a_call_s_clock_stops_while_paused() {
    let c = Cancel::default();
    let _watchdog = c.after(Duration::from_millis(200));
    let p = c.pause();
    let inner = c.pause();
    std::thread::sleep(Duration::from_millis(300));
    drop(inner);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!c.cancelled(), "paused: the time doesn't count");
    drop(p);
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        !c.cancelled(),
        "the time out of the pauses is under the limit"
    );
    let end = Instant::now() + Duration::from_secs(5);
    while !c.timed_out() {
        assert!(Instant::now() < end, "the clock went again");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(c.cancelled());
}

/// A note goes to the text and, in the same place, to the structured part's notes: a client
/// that gives the agent that part alone tells it too. A reply without one keeps it in its text.
#[test]
fn a_note_goes_to_the_text_and_the_structured_part_alike() {
    let mut r = Reply {
        text: "the answer".into(),
        data: Some(json!({ "sw": "9000" })),
        error: false,
    };
    r.note("(the window is open)", true);
    r.note("a late answer", false);
    r.note("another", false);
    assert_eq!(
        r.text,
        "(the window is open)\nthe answer\n\na late answer\n\nanother"
    );
    assert_eq!(
        r.data,
        Some(json!({
            "sw": "9000",
            "notes": ["(the window is open)", "a late answer", "another"],
        }))
    );
    let json = r.to_json();
    assert_eq!(json["structuredContent"]["notes"][1], "a late answer");

    let mut r = Reply::error("refused");
    r.note("a late answer", false);
    assert_eq!(r.text, "refused\n\na late answer");
    assert!(r.data.is_none());
}
