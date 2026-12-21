// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! JSON as the phone link writes it (`docs/phone-link.md`, §5.1 and §5.2): RFC 8259's, read
//! strictly. A key written twice in one object, at any depth, a `\u` escape of a surrogate that
//! isn't half of a pair, and values nested more than `DEPTH_MAX` deep make no value. A number
//! is an integer only in its plain form, decimal digits alone: `-0`, `1.0` and `1e3` aren't.
//! Between tokens, spaces and tabs only: a line feed ends the line, a carriage return has no
//! place in it, and no other space (a form feed, a no-break space) is JSON's.
//! The depth is checked before going deeper, so no line, however written, runs out of stack.

use std::collections::HashSet;

/// How deep values may nest; the message's own object is at depth 1.
pub const DEPTH_MAX: usize = 16;

/// The largest integer the link carries, 2^53 − 1: the largest that every JSON reader keeps
/// exact (§5.2).
pub const INT_MAX: u64 = (1 << 53) - 1;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// A number of decimal digits alone, with no sign, fraction or exponent, that fits in 64
    /// bits.
    Int(u64),
    /// Any other number: with a sign, a fraction or an exponent, or over 2^64 − 1.
    Number,
    Str(String),
    Array(Vec<Value>),
    /// The members, in the order written; no key is there twice.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// What the value is, for the words of an error: "an integer", "a text".
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "a boolean",
            Value::Int(_) => "an integer",
            Value::Number => "a number that isn't a plain integer",
            Value::Str(_) => "a text",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
        }
    }
}

/// Reads one JSON value, the whole of `text`, spaces around it allowed. The error says what
/// is wrong, and where, in bytes from 1.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser {
        text,
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = p.value(0)?;
    p.spaces();
    if p.at < p.bytes.len() {
        return Err(p.wrong("more after the JSON value"));
    }
    Ok(value)
}

/// `text` as a JSON string, quoted, its quotes, backslashes and controls escaped.
pub fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The first characters of a text a peer wrote, quoted, for the words of an error: enough to
/// find it, never the whole of a long line.
pub fn shown(text: &str) -> String {
    const MAX: usize = 32;
    let cut: String = text.chars().take(MAX).collect();
    if text.chars().nth(MAX).is_some() {
        format!("{cut:?}...")
    } else {
        format!("{cut:?}")
    }
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn wrong(&self, what: &str) -> String {
        format!("{what}, at byte {}", self.at + 1)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        let here = self.peek() == Some(b);
        self.at += usize::from(here);
        here
    }

    /// The link's white space between tokens: space and tab. RFC 8259's line feed and
    /// carriage return have no place inside a line (§5.1).
    fn spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }

    /// A value inside `depth` arrays and objects.
    fn value(&mut self, depth: usize) -> Result<Value, String> {
        self.spaces();
        match self.peek() {
            None => Err(self.wrong("the line ends where a value belongs")),
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.wrong("no JSON value")),
        }
    }

    fn deep(&self, depth: usize) -> Result<(), String> {
        if depth > DEPTH_MAX {
            Err(self.wrong(&format!("values nested more than {DEPTH_MAX} deep")))
        } else {
            Ok(())
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, String> {
        self.deep(depth)?;
        self.at += 1;
        let mut members = Vec::new();
        let mut keys = HashSet::new();
        self.spaces();
        if self.eat(b'}') {
            return Ok(Value::Object(members));
        }
        loop {
            self.spaces();
            if self.peek() != Some(b'"') {
                return Err(self.wrong("an object's key that isn't a string"));
            }
            let key = self.string()?;
            if !keys.insert(key.clone()) {
                return Err(self.wrong(&format!("the key {} written twice", shown(&key))));
            }
            self.spaces();
            if !self.eat(b':') {
                return Err(self.wrong("no colon after an object's key"));
            }
            let value = self.value(depth)?;
            members.push((key, value));
            self.spaces();
            if self.eat(b'}') {
                return Ok(Value::Object(members));
            }
            if !self.eat(b',') {
                return Err(self.wrong("an object without its comma or its closing brace"));
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, String> {
        self.deep(depth)?;
        self.at += 1;
        let mut items = Vec::new();
        self.spaces();
        if self.eat(b']') {
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.spaces();
            if self.eat(b']') {
                return Ok(Value::Array(items));
            }
            if !self.eat(b',') {
                return Err(self.wrong("an array without its comma or its closing bracket"));
            }
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.wrong("no JSON value"))
        }
    }

    /// RFC 8259's number: `-`, digits without a leading zero, a fraction, an exponent.
    fn number(&mut self) -> Result<Value, String> {
        let negative = self.eat(b'-');
        let first = self.at;
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.wrong("a minus sign without digits")),
        }
        let last = self.at;
        let mut plain = !negative;
        if self.eat(b'.') {
            plain = false;
            self.some_digits("a decimal point without digits after it")?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            plain = false;
            let _ = self.eat(b'+') || self.eat(b'-');
            self.some_digits("an exponent without digits")?;
        }
        Ok(match self.text[first..last].parse() {
            Ok(n) if plain => Value::Int(n),
            _ => Value::Number,
        })
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
    }

    fn some_digits(&mut self, missing: &str) -> Result<(), String> {
        let first = self.at;
        self.digits();
        if self.at == first {
            Err(self.wrong(missing))
        } else {
            Ok(())
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let first = self.at;
            while matches!(self.peek(), Some(b) if b != b'"' && b != b'\\' && b >= 0x20) {
                self.at += 1;
            }
            // Both ends are at an ASCII byte, or the text's end: character boundaries.
            out.push_str(&self.text[first..self.at]);
            match self.peek() {
                None => return Err(self.wrong("a string that isn't closed")),
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let c = self.escape()?;
                    out.push(c);
                }
                Some(_) => {
                    return Err(self.wrong("a control character in a string, where JSON escapes it"))
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        let c = match self.peek() {
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{C}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                self.at += 1;
                return self.unicode();
            }
            _ => return Err(self.wrong("an escape that JSON doesn't have")),
        };
        self.at += 1;
        Ok(c)
    }

    /// The four hex digits after `\u`, and for a high surrogate the `\u` of its low half.
    fn unicode(&mut self) -> Result<char, String> {
        let lone = |p: &Self| Err(p.wrong("a \\u escape of a surrogate that isn't half of a pair"));
        let high = self.hex4()?;
        let code = match high {
            0xD800..=0xDBFF => {
                if !(self.eat(b'\\') && self.eat(b'u')) {
                    return lone(self);
                }
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return lone(self);
                }
                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
            }
            0xDC00..=0xDFFF => return lone(self),
            code => code,
        };
        char::from_u32(code).ok_or_else(|| self.wrong("a \\u escape of no character"))
    }

    /// Four ASCII hex digits, of either case: no other script's digits.
    fn hex4(&mut self) -> Result<u32, String> {
        let mut code = 0;
        for _ in 0..4 {
            let digit = match self.peek() {
                Some(b @ b'0'..=b'9') => b - b'0',
                Some(b @ b'a'..=b'f') => b - b'a' + 10,
                Some(b @ b'A'..=b'F') => b - b'A' + 10,
                _ => return Err(self.wrong("a \\u escape without its four hex digits")),
            };
            code = code << 4 | u32::from(digit);
            self.at += 1;
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_as_rfc_8259_writes_them() {
        assert_eq!(
            parse(" {\"a\" : [1, true, null, \"x\\u00e9\\n\"],\t\"b\":{}} "),
            Ok(Value::Object(vec![
                (
                    "a".into(),
                    Value::Array(vec![
                        Value::Int(1),
                        Value::Bool(true),
                        Value::Null,
                        Value::Str("x\u{E9}\n".into())
                    ])
                ),
                ("b".into(), Value::Object(Vec::new())),
            ]))
        );
        assert_eq!(
            parse("\"\\uD83D\\uDCF1 \\\"\\\\\\/\\b\\f\\r\\t\""),
            Ok(Value::Str("\u{1F4F1} \"\\/\u{8}\u{C}\r\t".into()))
        );
        assert_eq!(parse("[]"), Ok(Value::Array(Vec::new())));
    }

    #[test]
    fn an_integer_is_digits_alone() {
        for (text, int) in [
            ("0", Some(0)),
            ("9007199254740991", Some(INT_MAX)),
            ("18446744073709551615", Some(u64::MAX)),
            ("18446744073709551616", None),
            ("-0", None),
            ("-1", None),
            ("1.0", None),
            ("1e3", None),
            ("1E+3", None),
            ("0.5e-2", None),
        ] {
            let value = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(value, int.map_or(Value::Number, Value::Int), "{text}");
        }
        for bad in ["01", "-", "1.", ".5", "1e", "+1", "0x10", "1 2", "NaN"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_twice_a_lone_surrogate_or_a_raw_control_is_no_value() {
        for bad in [
            "{\"a\":1,\"a\":1}",
            "{\"x\":[{\"a\":1,\"b\":{\"c\":1,\"c\":2}}]}",
            "\"\\uD800\"",
            "\"\\uD800x\"",
            "\"\\uD800\\u0041\"",
            "\"\\uDCF1\"",
            "\"\\uDCF1\\uD83D\"",
            "\"a\tb\"",
            "\"a\u{1}b\"",
            "\"\\x41\"",
            "\"\\u00G1\"",
            "\"open",
            "{\"a\" 1}",
            "{\"a\":1,}",
            "[1,]",
            "{1:2}",
            "tru",
            "",
            "   ",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        // The same key in two objects is no repeat.
        assert!(parse("{\"a\":{\"a\":1},\"b\":{\"a\":2}}").is_ok());
        // A \u escape takes ASCII hex digits only, of either case.
        assert_eq!(
            parse("\"\\u00e9\\u00E9\""),
            Ok(Value::Str("\u{E9}\u{E9}".into()))
        );
        for digits in [
            "\u{FF10}041",
            "\u{0660}\u{0660}\u{0664}\u{0661}",
            "00\u{E9}9",
            "00 9",
            "+041",
            "004",
        ] {
            assert!(parse(&format!("\"\\u{digits}\"")).is_err(), "{digits:?}");
        }
        let e = parse("{\"type\":\"pong\",\"type\":\"pong\"}").unwrap_err();
        assert!(e.contains("\"type\" written twice"), "{e}");
    }

    #[test]
    fn between_tokens_only_spaces_and_tabs() {
        assert!(parse(" \t{ \"a\" :\t[ 1 , 2 ] }\t ").is_ok());
        for space in [
            "\n", "\r", "\u{C}", "\u{B}", "\u{A0}", "\u{3000}", "\u{2028}", "\u{FEFF}", "\u{85}",
        ] {
            for line in [
                format!("{space}{{\"a\":1}}"),
                format!("{{{space}\"a\":1}}"),
                format!("{{\"a\":{space}1}}"),
                format!("{{\"a\":1}}{space}"),
            ] {
                assert!(parse(&line).is_err(), "{line:?}");
            }
        }
    }

    #[test]
    fn values_nest_16_deep_at_most_and_deeper_lines_end_without_recursing() {
        let nested = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(&nested(DEPTH_MAX)).is_ok());
        assert!(parse(&nested(DEPTH_MAX + 1)).is_err());
        assert!(parse(&format!("{{\"a\":{}}}", nested(DEPTH_MAX - 1))).is_ok());
        assert!(parse(&format!("{{\"a\":{}}}", nested(DEPTH_MAX))).is_err());
        // A line of brackets alone, as long as the link allows: refused at the 17th.
        let e = parse(&"[".repeat(262_143)).unwrap_err();
        assert!(e.contains("byte 17"), "{e}");
        assert!(parse(&"{\"a\":".repeat(100_000)).is_err());
    }

    #[test]
    fn texts_are_quoted_so_they_read_back() {
        let text = "a\"b\\c\n\r\t\u{1}\u{1F}\u{7F} é 📱 \u{2028}";
        let mut quoted = String::new();
        quote(&mut quoted, text);
        assert_eq!(
            quoted,
            "\"a\\\"b\\\\c\\n\\r\\t\\u0001\\u001F\u{7F} é 📱 \u{2028}\""
        );
        assert_eq!(parse(&quoted), Ok(Value::Str(text.into())));
        assert_eq!(shown("type"), "\"type\"");
        assert_eq!(shown(&"x".repeat(40)), format!("\"{}\"...", "x".repeat(32)));
    }
}
