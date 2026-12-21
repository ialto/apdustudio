// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `--json`'s lines: one JSON object per line, every field `null` when it has no value.

use super::*;

/// A value of `--json`'s lines.
pub(super) enum J {
    S(String),
    I(i64),
    /// A number as it is (a decoded tree's).
    N(f64),
    B(bool),
    Null,
    /// JSON already written: an object or an array.
    Raw(String),
}

impl J {
    pub(super) fn s(t: &str) -> J {
        J::S(t.to_string())
    }

    pub(super) fn opt(t: Option<&str>) -> J {
        t.map(J::s).unwrap_or(J::Null)
    }
}

/// Text as a JSON string, escaped as serde_json does.
pub(super) fn json_text(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// One JSON object, on one line.
pub(super) fn json(fields: &[(&str, J)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(k, v)| {
            let v = match v {
                J::S(t) => json_text(t),
                J::I(n) => n.to_string(),
                J::N(x) if x.is_finite() => format!("{x}"),
                J::N(_) | J::Null => "null".into(),
                J::B(b) => b.to_string(),
                J::Raw(r) => r.clone(),
            };
            format!("{}:{v}", json_text(k))
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// A decoded tree as JSON, in the form scripts see it (`Field` in `apdustudio.d.ts`): name,
/// value, meaning, bytes or bits (`[first, length]`), reference, problem, children.
pub(super) fn tree_json(f: &decode::Field) -> String {
    let mut o: Vec<(&str, J)> = vec![("name", J::s(&f.name))];
    match &f.value {
        None => {}
        Some(decode::Value::Number(n)) => o.push(("value", J::N(*n))),
        // A BigInt, whole: JSON numbers lose digits past 2^53.
        Some(decode::Value::Integer(i)) => o.push(("value", J::s(i))),
        Some(decode::Value::Text(t)) => o.push(("value", J::s(t))),
        Some(decode::Value::Bool(b)) => o.push(("value", J::B(*b))),
        Some(decode::Value::Bytes(b)) => o.push(("value", J::S(hex(b)))),
    }
    if !f.meaning.is_empty() {
        o.push(("meaning", J::s(&f.meaning)));
    }
    match f.at {
        decode::Span::None => {}
        decode::Span::Bytes { first, len } => o.push(("bytes", J::Raw(format!("[{first},{len}]")))),
        decode::Span::Bits { first, len } => o.push(("bits", J::Raw(format!("[{first},{len}]")))),
    }
    if !f.reference.is_empty() {
        o.push(("reference", J::s(&f.reference)));
    }
    if let Some(p) = &f.problem {
        o.push(("problem", J::s(p)));
    }
    if !f.children.is_empty() {
        let kids: Vec<String> = f.children.iter().map(tree_json).collect();
        o.push(("children", J::Raw(format!("[{}]", kids.join(",")))));
    }
    json(&o)
}

/// An exchange's line: every field, `null` when it has no value (`runner::ExchangeRecord`).
#[derive(serde::Serialize)]
pub(super) struct ExchangeLine<'a> {
    #[serde(rename = "type")]
    pub(super) kind: &'static str,
    pub(super) iteration: u32,
    pub(super) number: usize,
    pub(super) step: Option<&'a str>,
    #[serde(flatten)]
    pub(super) record: ExchangeRecord,
    /// The exchange's number (`runner::Numbers`), for the window whose agent's session wrote
    /// the line only: the window lists the exchange by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) exchange: Option<u64>,
}

/// An exchange's JSON line; `plain` is the clear command it wraps, if a script gave it.
/// `written`: the command as the script writes it, for one that wasn't sent (it holds a
/// placeholder). `hosted`: the window's agent's session wrote it, and the line says the
/// number the window lists the exchange by.
pub(super) fn exchange_json(
    iteration: u32,
    done: &Done,
    step: &str,
    expected: Option<&str>,
    plain: Option<&[u8]>,
    written: Option<(Target, &str)>,
    hosted: bool,
) -> String {
    let line = ExchangeLine {
        kind: "exchange",
        iteration,
        number: done.index + 1,
        step: (!step.is_empty()).then_some(step),
        record: ExchangeRecord::of(done, expected, plain, written),
        exchange: done.exchange.filter(|_| hosted),
    };
    serde_json::to_string(&line).expect("an exchange is JSON")
}

pub(super) fn summary_json(s: &Summary, stopped: Option<&str>, exit: u8) -> String {
    json(&[
        ("type", J::s("summary")),
        ("commands", J::I((s.passed + s.warnings + s.failed) as i64)),
        ("passed", J::I(s.passed as i64)),
        ("warnings", J::I(s.warnings as i64)),
        ("failed", J::I(s.failed as i64)),
        ("checks_failed", J::I(s.checks_failed as i64)),
        ("stopped", J::opt(stopped)),
        ("exit", J::I(exit as i64)),
    ])
}

/// A registered decoder's tree as a JSON line.
pub(super) fn decoded_json(
    iteration: u32,
    number: u32,
    by: &str,
    of: &str,
    tree: &decode::Field,
) -> String {
    json(&[
        ("type", J::s("decoded")),
        ("iteration", J::I(iteration as i64)),
        ("number", J::I(number as i64)),
        ("by", J::s(by)),
        ("of", J::s(of)),
        ("tree", J::Raw(tree_json(tree))),
    ])
}
