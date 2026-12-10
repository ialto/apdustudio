// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

use std::io::{BufReader, Read};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use super::*;

/// Tools that say what they were called with; `wait` waits for its cancel.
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
    assert!(init["instructions"]
        .as_str()
        .unwrap()
        .contains("Test cards only"));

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
            "exchanges"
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
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);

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

    // Dropped in time: nothing happens.
    let calm = Cancel::default();
    drop(calm.after(Duration::from_millis(20)));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!calm.cancelled());

    let r = Reply::from_json(&Reply::error("no card").to_json());
    assert_eq!(r, Reply::error("no card"));
}
