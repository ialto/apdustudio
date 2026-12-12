// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Decoded trees between JavaScript and Rust: a library's `Field` (an object the JavaScript
//! side has already checked, see `checkField` in `lib/apdustudio.js`) becomes a
//! `decode::Field`, and the decoders built into ApduStudio give theirs to scripts in the same
//! form.

use std::borrow::Cow;

use rquickjs::{Array, Ctx, Object, TypedArray, Value};

use super::native::bytes_of;
use crate::decode::{self, Span};

/// Most fields in a tree a script hands over, and how deep it may nest: past them, the tree
/// is refused rather than shown in part.
pub const MAX_FIELDS: usize = 10_000;
pub const MAX_DEPTH: usize = 64;

/// The tree a script decoded, from its checked JavaScript form.
pub fn from_js(v: &Value) -> Result<decode::Field, String> {
    let mut count = 0;
    field_from(v, 0, &mut count)
}

fn text(o: &Object, key: &str) -> Result<Option<String>, String> {
    o.get::<_, Option<String>>(key)
        .map_err(|_| format!("{key} is text"))
}

/// The largest first byte or bit, or length, a field may give.
const MAX_PLACE: f64 = 4_294_967_296.0;

fn pair(o: &Object, key: &str) -> Result<Option<(usize, usize)>, String> {
    let v: Value = o.get(key).map_err(|e| e.to_string())?;
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    let a: Vec<f64> = v.get().map_err(|_| format!("{key} is [first, length]"))?;
    match a[..] {
        // Past 2^32, no answer has such a place: a mistake, not a field.
        [f, n]
            if (0.0..=MAX_PLACE).contains(&f)
                && (0.0..=MAX_PLACE).contains(&n)
                && f.fract() == 0.0
                && n.fract() == 0.0 =>
        {
            Ok(Some((f as usize, n as usize)))
        }
        _ => Err(format!(
            "{key} is [first, length], two whole numbers from 0 to 2^32"
        )),
    }
}

fn field_from(v: &Value, depth: usize, count: &mut usize) -> Result<decode::Field, String> {
    *count += 1;
    if *count > MAX_FIELDS {
        return Err(format!("a tree has at most {MAX_FIELDS} fields"));
    }
    if depth > MAX_DEPTH {
        return Err(format!("a tree nests at most {MAX_DEPTH} levels deep"));
    }
    let o = v.as_object().ok_or("a field is an object")?;
    let name = text(o, "name")?.ok_or("a field has a name")?;
    let at = match (pair(o, "bytes")?, pair(o, "bits")?) {
        (Some((first, len)), None) => Span::Bytes { first, len },
        (None, Some((first, len))) => Span::Bits { first, len },
        (None, None) => Span::None,
        (Some(_), Some(_)) => return Err(format!("{name}: bytes or bits, not both")),
    };
    let value = if let Some(b) = text(o, "bigint")? {
        Some(decode::Value::Integer(b))
    } else {
        let v: Value = o.get("value").map_err(|e| e.to_string())?;
        if v.is_undefined() || v.is_null() {
            None
        } else if let Some(b) = v.as_bool() {
            Some(decode::Value::Bool(b))
        } else if let Some(n) = v.as_number() {
            Some(decode::Value::Number(n))
        } else if let Some(s) = v.as_string() {
            Some(decode::Value::Text(
                s.to_string().map_err(|e| e.to_string())?,
            ))
        } else if let Some(t) = v
            .as_object()
            .and_then(|x| TypedArray::<u8>::from_object(x.clone()).ok())
        {
            Some(decode::Value::Bytes(bytes_of(&t)))
        } else {
            return Err(format!(
                "{name}: value is a number, a BigInt, text, a boolean or bytes"
            ));
        }
    };
    let mut children = Vec::new();
    let kids: Value = o.get("children").map_err(|e| e.to_string())?;
    if let Some(a) = kids.as_array() {
        for c in a.iter::<Value>() {
            children.push(field_from(
                &c.map_err(|e| e.to_string())?,
                depth + 1,
                count,
            )?);
        }
    }
    Ok(decode::Field {
        name,
        value,
        meaning: text(o, "meaning")?.unwrap_or_default(),
        at,
        reference: Cow::Owned(text(o, "reference")?.unwrap_or_default()),
        problem: text(o, "problem")?,
        children,
    })
}

/// A field in JavaScript's form: `{ name, value?, meaning?, bytes?, bits?, reference?,
/// problem?, children? }`.
pub fn to_js<'js>(ctx: &Ctx<'js>, f: &decode::Field) -> rquickjs::Result<Object<'js>> {
    let o = Object::new(ctx.clone())?;
    o.set("name", f.name.as_str())?;
    match &f.value {
        None => {}
        Some(decode::Value::Number(n)) => o.set("value", *n)?,
        Some(decode::Value::Integer(i)) => match i.parse::<i64>() {
            Ok(n) => o.set("value", rquickjs::BigInt::from_i64(ctx.clone(), n)?)?,
            Err(_) => o.set("value", i.as_str())?,
        },
        Some(decode::Value::Text(t)) => o.set("value", t.as_str())?,
        Some(decode::Value::Bool(b)) => o.set("value", *b)?,
        Some(decode::Value::Bytes(b)) => o.set("value", TypedArray::new_copy(ctx.clone(), b)?)?,
    }
    if !f.meaning.is_empty() {
        o.set("meaning", f.meaning.as_str())?;
    }
    match f.at {
        Span::None => {}
        Span::Bytes { first, len } => o.set("bytes", vec![first as f64, len as f64])?,
        Span::Bits { first, len } => o.set("bits", vec![first as f64, len as f64])?,
    }
    if !f.reference.is_empty() {
        o.set("reference", f.reference.as_ref())?;
    }
    if let Some(p) = &f.problem {
        o.set("problem", p.as_str())?;
    }
    if !f.children.is_empty() {
        let a = Array::new(ctx.clone())?;
        for (i, c) in f.children.iter().enumerate() {
            a.set(i, to_js(ctx, c)?)?;
        }
        o.set("children", a)?;
    }
    Ok(o)
}

/// The decoders built into ApduStudio, by name, each giving one tree: its root holds the
/// fields. None for a name it doesn't know, and for `tlv` when the bytes aren't BER-TLV.
/// `command` is the command an answer answers, when known.
pub fn builtin(name: &str, b: &[u8], command: Option<&[u8]>) -> Option<decode::Field> {
    let (title, fields) = match name {
        "atr" => ("ATR", decode::atr(b)),
        "command" => ("Command", decode::command(b)),
        "response" => ("Answer", decode::response_to(command, b)),
        "tlv" => ("BER-TLV", crate::tlv::decode_any(b)?),
        _ => return None,
    };
    let mut root = decode::field(Span::bytes(0, b.len()), title, "", "");
    root.children = fields;
    Some(root)
}
