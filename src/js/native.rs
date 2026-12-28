// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The bindings to Rust: the module "apdustudio:native", which only ApduStudio's own modules
//! import. Each function is small; the API's shape (classes, options, messages) is in the
//! JavaScript modules of `lib/`.

use std::path::{Path, PathBuf};

use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Array, Ctx, Exception, Function, Object, TypedArray, Value};

use super::engine::{with_state, State, API};
use super::fs::size_text;
use super::host::{Field, Kind, Note, Outgoing, Reconnect, Request, Value as Given, View};
use super::session::hex;
use super::tree;
use crate::crypto::{self, Cipher, Hash, Mode};
use crate::pk;
use crate::reader::phone::card_info;
use crate::reader::phone::codec::{StorageClass, Tag, Tech};
use crate::reader::phone::link::Facts;
use crate::reader::{Contactless, Disp, Proto, Share};
use crate::scenario::{self, Target};

pub struct Native;

const NAMES: [&str; 40] = [
    "version",
    "api",
    "send",
    "decoded",
    "builtin",
    "contactless",
    "amend",
    "reader",
    "readers",
    "reconnect",
    "disconnect",
    "ctlCode",
    "step",
    "note",
    "check",
    "compare",
    "display",
    "sleep",
    "ask",
    "form",
    "show",
    "progress",
    "cipher",
    "cbcMac",
    "retailMac",
    "cmac",
    "digest",
    "hmac",
    "random",
    "pk",
    "readFile",
    "readText",
    "writeFile",
    "writeText",
    "exists",
    "list",
    "output",
    "resolve",
    "remove",
    "makeDir",
];

type R<T> = rquickjs::Result<T>;

/// "leave", "reset", "unpower" (checked in JavaScript).
fn disposition_of(name: &str) -> Disp {
    name.parse().unwrap_or(Disp::Leave)
}

fn throw(ctx: &Ctx, msg: impl AsRef<str>) -> rquickjs::Error {
    Exception::throw_message(ctx, msg.as_ref())
}

/// A copy of the bytes of `t`.
pub(super) fn bytes_of(t: &TypedArray<'_, u8>) -> Vec<u8> {
    // SAFETY: the bytes are copied at once, before any JavaScript runs.
    t.as_raw()
        .map(|p| unsafe { p.as_ref() }.to_vec())
        .unwrap_or_default()
}

/// Bytes for the script, copied into the engine's memory: they count in its limit, and too
/// many are an error the script sees, not the end of the program.
fn new_bytes<'js>(ctx: &Ctx<'js>, b: Vec<u8>) -> R<TypedArray<'js, u8>> {
    TypedArray::new_copy(ctx.clone(), b)
}

/// What a reader told of a card, as `reader().contactless` gives it: every field there, null
/// where the card's technology gives none; null for a PC/SC reader.
fn contactless_to_js<'js>(ctx: &Ctx<'js>, c: Option<Contactless>) -> R<Value<'js>> {
    let Some(c) = c else {
        return Ok(Value::new_null(ctx.clone()));
    };
    let o = Object::new(ctx.clone())?;
    let Tag {
        uid,
        tech,
        storage_classes,
    } = c.facts.tag;
    o.set("tech", tech.name())?;
    o.set("storage", c.storage)?;
    o.set("uid", new_bytes(ctx, uid)?)?;
    // In this order whatever the technology: those of the others stay null.
    for k in [
        "atqa",
        "sak",
        "applicationData",
        "protocolInfo",
        "pmm",
        "systemCode",
        "dsfid",
        "responseFlags",
    ] {
        o.set(k, Value::new_null(ctx.clone()))?;
    }
    match tech {
        Tech::A { atqa, sak } => {
            o.set("atqa", new_bytes(ctx, atqa.to_vec())?)?;
            o.set("sak", u32::from(sak))?;
        }
        Tech::B {
            application_data,
            protocol_info,
        } => {
            o.set(
                "applicationData",
                new_bytes(ctx, application_data.to_vec())?,
            )?;
            o.set("protocolInfo", new_bytes(ctx, protocol_info)?)?;
        }
        Tech::F { pmm, system_code } => {
            o.set("pmm", new_bytes(ctx, pmm.to_vec())?)?;
            o.set("systemCode", new_bytes(ctx, system_code.to_vec())?)?;
        }
        Tech::V {
            dsfid,
            response_flags,
        } => {
            o.set("dsfid", u32::from(dsfid))?;
            o.set("responseFlags", u32::from(response_flags))?;
        }
    }
    let optional = |b: Option<Vec<u8>>| -> R<Value<'js>> {
        match b {
            Some(b) => Ok(new_bytes(ctx, b)?.into_value()),
            None => Ok(Value::new_null(ctx.clone())),
        }
    };
    o.set("historical", optional(c.facts.historical)?)?;
    o.set("hiLayerResponse", optional(c.facts.hi_layer_response)?)?;
    let classes = Array::new(ctx.clone())?;
    for (i, s) in storage_classes.iter().enumerate() {
        classes.set(i, s.name())?;
    }
    o.set("storageClasses", classes)?;
    Ok(o.into_value())
}

/// `decode.contactless`'s object, which decode.js checked, as a reader tells it.
fn contactless_from_js(ctx: &Ctx, o: &Object) -> R<Contactless> {
    let bytes = |k: &str| -> R<Vec<u8>> { Ok(bytes_of(&o.get::<_, TypedArray<u8>>(k)?)) };
    let optional = |k: &str| -> R<Option<Vec<u8>>> {
        Ok(o.get::<_, Option<TypedArray<u8>>>(k)?
            .as_ref()
            .map(bytes_of))
    };
    let fixed = |k: &str, n: usize| -> R<Vec<u8>> {
        let b = bytes(k)?;
        if b.len() == n {
            Ok(b)
        } else {
            Err(throw(ctx, format!("contactless: {k} is {n} bytes")))
        }
    };
    let byte = |k: &str| -> R<u8> {
        u8::try_from(o.get::<_, u32>(k)?)
            .map_err(|_| throw(ctx, format!("contactless: {k} is a byte, from 0 to 255")))
    };
    let tech = match o.get::<_, String>("tech")?.as_str() {
        "NFC-A" => Tech::A {
            atqa: fixed("atqa", 2)?.try_into().expect("2 bytes"),
            sak: byte("sak")?,
        },
        "NFC-B" => Tech::B {
            application_data: fixed("applicationData", 4)?.try_into().expect("4 bytes"),
            protocol_info: bytes("protocolInfo")?,
        },
        "NFC-F" => Tech::F {
            pmm: fixed("pmm", 8)?.try_into().expect("8 bytes"),
            system_code: fixed("systemCode", 2)?.try_into().expect("2 bytes"),
        },
        "NFC-V" => Tech::V {
            dsfid: byte("dsfid")?,
            response_flags: byte("responseFlags")?,
        },
        t => return Err(throw(ctx, format!("contactless: no technology {t}"))),
    };
    let storage_classes = o
        .get::<_, Vec<String>>("storageClasses")?
        .iter()
        .map(|n| {
            StorageClass::named(n)
                .ok_or_else(|| throw(ctx, format!("contactless: no storage class {n}")))
        })
        .collect::<R<Vec<_>>>()?;
    Ok(Contactless {
        facts: Facts {
            tag: Tag {
                uid: bytes("uid")?,
                tech,
                storage_classes,
            },
            historical: optional("historical")?,
            hi_layer_response: optional("hiLayerResponse")?,
        },
        storage: o.get("storage")?,
    })
}

/// A file read whole: none larger than a run's memory, which couldn't hold it.
fn read_whole(ctx: &Ctx, p: &Path) -> R<Vec<u8>> {
    let size = std::fs::metadata(p)
        .map_err(|e| io_error(ctx, "read", p, e))?
        .len();
    if size > super::engine::MEMORY as u64 {
        return Err(throw(
            ctx,
            format!(
                "can't read {}: {}, more than a script's memory ({})",
                p.display(),
                size_text(size),
                size_text(super::engine::MEMORY as u64)
            ),
        ));
    }
    std::fs::read(p).map_err(|e| io_error(ctx, "read", p, e))
}

/// A JavaScript value as text, for an error that isn't an Error.
pub fn text_of<'js>(ctx: &Ctx<'js>, v: &Value<'js>) -> String {
    if let Some(s) = v.as_string() {
        return s.to_string().unwrap_or_default();
    }
    ctx.json_stringify(v.clone())
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| format!("{v:?}"))
}

/// A value given for a parameter or a question, as the script receives it.
pub fn value_to_js<'js>(ctx: &Ctx<'js>, v: &Given) -> R<Value<'js>> {
    Ok(match v {
        Given::Text(s) => rquickjs::String::from_str(ctx.clone(), s)?.into_value(),
        Given::Bytes(b) => new_bytes(ctx, b.clone())?.into_value(),
        Given::Number(n) => Value::new_float(ctx.clone(), *n),
        Given::Bool(b) => Value::new_bool(ctx.clone(), *b),
        Given::Choice(_, label) => rquickjs::String::from_str(ctx.clone(), label)?.into_value(),
        Given::File(p) => {
            let path = with_state(ctx, |s| {
                let mut places = s.places.borrow_mut();
                let full = places.resolve(&p.to_string_lossy());
                places.grant(false, &full);
                full
            });
            rquickjs::String::from_str(ctx.clone(), &path.to_string_lossy())?.into_value()
        }
        Given::UnchosenFile(p) => {
            let path = with_state(ctx, |s| s.places.borrow().resolve(&p.to_string_lossy()));
            rquickjs::String::from_str(ctx.clone(), &path.to_string_lossy())?.into_value()
        }
    })
}

/// The arguments of a `pk` operation: bytes, text, numbers and booleans by name; `undefined`
/// and `null` are left out.
fn pk_args(o: &Object) -> Result<pk::Args, String> {
    let mut a = pk::Args::default();
    for k in o.keys::<String>() {
        let name = k.map_err(|e| e.to_string())?;
        let v: Value = o.get(name.as_str()).map_err(|e| e.to_string())?;
        let arg = if v.is_undefined() || v.is_null() {
            continue;
        } else if let Some(b) = v.as_bool() {
            pk::Arg::Bool(b)
        } else if let Some(n) = v.as_number() {
            pk::Arg::Number(n)
        } else if let Some(s) = v.as_string() {
            pk::Arg::Text(s.to_string().map_err(|e| e.to_string())?)
        } else if let Some(t) = v
            .as_object()
            .and_then(|x| TypedArray::<u8>::from_object(x.clone()).ok())
        {
            pk::Arg::Bytes(bytes_of(&t))
        } else {
            return Err(format!("{name} is bytes, text, a number or a boolean"));
        };
        a = a.with(&name, arg);
    }
    Ok(a)
}

fn pk_out<'js>(ctx: &Ctx<'js>, out: pk::Out) -> R<Value<'js>> {
    Ok(match out {
        pk::Out::Bytes(b) => new_bytes(ctx, b)?.into_value(),
        pk::Out::Bool(b) => Value::new_bool(ctx.clone(), b),
        pk::Out::Key(parts) => {
            let o = Object::new(ctx.clone())?;
            for (name, p) in parts {
                match p {
                    pk::Part::Bytes(b) => o.set(name, new_bytes(ctx, b)?)?,
                    pk::Part::Text(t) => o.set(name, t)?,
                }
            }
            o.into_value()
        }
    })
}

fn opt_f64(o: &Object, key: &str) -> Result<Option<f64>, String> {
    let v: Value = o.get(key).map_err(|e| e.to_string())?;
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    v.as_number()
        .map(Some)
        .ok_or_else(|| format!("{key} is a number"))
}

fn opt_count(o: &Object, key: &str) -> Result<Option<usize>, String> {
    match opt_f64(o, key)? {
        Some(n) if n >= 0.0 && n.fract() == 0.0 => Ok(Some(n as usize)),
        Some(_) => Err(format!("{key} is a whole number from 0")),
        None => Ok(None),
    }
}

/// A parameter or a question, from its JavaScript description:
/// `{ label, type, default, bytes, minBytes, maxBytes, min, max, choices }`.
pub fn field_of(name: &str, spec: &Object) -> Result<Field, String> {
    let label: Option<String> = spec.get("label").map_err(|_| "label is text".to_string())?;
    let ty: Option<String> = spec.get("type").map_err(|_| "type is text".to_string())?;
    let choices: Option<Vec<String>> = spec
        .get("choices")
        .map_err(|_| "choices is a list of texts".to_string())?;
    let default: Value = spec.get("default").map_err(|e| e.to_string())?;
    let default_text = if default.is_undefined() || default.is_null() {
        None
    } else if let Some(s) = default.as_string() {
        Some(s.to_string().map_err(|e| e.to_string())?)
    } else if let Some(b) = default.as_bool() {
        Some(if b { "yes" } else { "no" }.to_string())
    } else if let Some(n) = default.as_number() {
        Some(if n.fract() == 0.0 && n.abs() < 1e15 {
            format!("{}", n as i64)
        } else {
            n.to_string()
        })
    } else if let Some(t) = default
        .as_object()
        .and_then(|o| TypedArray::<u8>::from_object(o.clone()).ok())
    {
        Some(hex(&bytes_of(&t)))
    } else {
        return Err("default is text, a number, a boolean or bytes".into());
    };
    // Without a type, the default or the choices tell it.
    let ty = ty.unwrap_or_else(|| {
        if choices.is_some() {
            "choice"
        } else if default.is_bool() {
            "boolean"
        } else if default.is_number() {
            "number"
        } else if default.is_object() {
            "hex"
        } else {
            "text"
        }
        .to_string()
    });
    let kind = match ty.as_str() {
        "text" => Kind::Text,
        "hex" => Kind::Hex {
            bytes: opt_count(spec, "bytes")?,
            min: opt_count(spec, "minBytes")?,
            max: opt_count(spec, "maxBytes")?,
        },
        "number" => Kind::Number {
            min: opt_f64(spec, "min")?,
            max: opt_f64(spec, "max")?,
        },
        "boolean" => Kind::Boolean,
        "choice" => match choices {
            Some(c) if !c.is_empty() => Kind::Choice(c),
            _ => return Err("a choice needs its choices: [\"A\", \"B\"]".into()),
        },
        "file" => Kind::File,
        other => {
            return Err(format!(
                "type is text, hex, number, boolean, choice or file, not \"{other}\""
            ))
        }
    };
    let field = Field {
        name: name.to_string(),
        label: label.unwrap_or_else(|| name.to_string()),
        kind,
        default: default_text,
    };
    let mut field = field;
    if let Some(d) = &field.default {
        let v = field
            .parse(d)
            .map_err(|e| format!("the default \"{d}\" doesn't fit: {e}"))?;
        // Bytes are shown spaced, as everywhere else.
        if let Given::Bytes(b) = v {
            field.default = Some(hex(&b));
        }
    }
    Ok(field)
}

/// Runs `f` with the run's state; its Err becomes an exception.
fn state<'js, T>(ctx: &Ctx<'js>, f: impl FnOnce(&State) -> Result<T, String>) -> R<T> {
    with_state(ctx, f).map_err(|e| throw(ctx, e))
}

/// The path a script gives, after checking it may read (or write) it.
fn allowed(ctx: &Ctx, path: &str, write: bool) -> R<PathBuf> {
    state(ctx, |s| {
        if write && s.decoder {
            return Err(super::engine::FOR_SCRIPTS.into());
        }
        // Opening a script (in the window, at each save; an agent's describe) runs its top
        // level: it writes nothing then.
        if write {
            s.need_run("Writing a file")?;
        }
        let p = s.places.borrow().resolve(path);
        let ok = if write {
            s.places.borrow().may_write(&p)
        } else {
            s.places.borrow().may_read(&p)
        };
        if ok {
            return Ok(p);
        }
        let asked = s
            .call(|reply| Request::Allow {
                write,
                path: p.clone(),
                reply,
            })
            .unwrap_or(false);
        if asked {
            s.places.borrow_mut().grant(write, &p);
            return Ok(p);
        }
        let (verb, option) = if write {
            ("writing", "--allow-write")
        } else {
            ("reading", "--allow-read")
        };
        Err(format!(
            "{verb} {} isn't allowed: a script reads in its folder and the library folders, and writes in its output folder; {option} PATH allows more",
            p.display()
        ))
    })
}

/// Notes a file access in the exchanges.
fn note_file(ctx: &Ctx, verb: &str, p: &Path, size: u64) {
    with_state(ctx, |s| {
        let shown = s.places.borrow().display(p);
        s.tell(Request::Note(
            Note::File,
            format!("{verb} {shown} ({})", size_text(size)),
        ));
    });
}

fn io_error(ctx: &Ctx, verb: &str, p: &Path, e: std::io::Error) -> rquickjs::Error {
    throw(ctx, format!("can't {verb} {}: {e}", p.display()))
}

impl ModuleDef for Native {
    fn declare(d: &Declarations) -> R<()> {
        for n in NAMES {
            d.declare(n)?;
        }
        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, e: &Exports<'js>) -> R<()> {
        macro_rules! export {
            ($name:literal, $f:expr) => {
                e.export($name, Function::new(ctx.clone(), $f)?)?;
            };
        }

        export!("version", || env!("CARGO_PKG_VERSION"));
        export!("api", || API);

        // ---------------------------------------------------------------- the card
        // options: expected, followUp, plain, reader (an alias), code (a control code), each
        // checked in JavaScript first.
        export!("send", |ctx: Ctx<'js>,
                         target: String,
                         apdu: TypedArray<'js, u8>,
                         options: Object<'js>|
         -> R<Object<'js>> {
            let target = match target.as_str() {
                "reader" => Target::Reader,
                _ => Target::Card,
            };
            let expected: Option<String> = options.get("expected")?;
            let follow_up: Option<bool> = options.get("followUp")?;
            let plain: Option<TypedArray<'js, u8>> = options.get("plain")?;
            let reader: Option<String> = options.get("reader")?;
            let code: Option<f64> = options.get("code")?;
            if let Some(x) = &expected {
                scenario::check_expected(x)
                    .map_err(|m| throw(&ctx, format!("expected answer \"{x}\": {m}")))?;
            }
            let cmd = Outgoing {
                target,
                apdu: bytes_of(&apdu),
                expected,
                follow_up,
                plain: plain.as_ref().map(bytes_of),
                reader,
                code: code.map(|c| c as u32),
            };
            let ex = state(&ctx, |s| {
                s.need_run("The card")?;
                s.call(|reply| Request::Send { cmd, reply })?
            })?;
            let o = Object::new(ctx.clone())?;
            o.set("number", ex.number)?;
            o.set("took", ex.took.as_secs_f64() * 1000.0)?;
            match ex.reply {
                Ok(r) => o.set("reply", new_bytes(&ctx, r)?)?,
                Err(e) => o.set("error", e)?,
            }
            o.set("mismatch", ex.mismatch)?;
            Ok(o)
        });
        export!("decoded", |ctx: Ctx<'js>,
                            number: u32,
                            source: TypedArray<'js, u8>,
                            field: Value<'js>|
         -> R<()> {
            let tree = tree::from_js(&field).map_err(|e| throw(&ctx, format!("decode: {e}")))?;
            let source = bytes_of(&source);
            with_state(&ctx, |s| {
                s.tell(Request::Decoded {
                    number,
                    source,
                    tree,
                })
            });
            Ok(())
        });
        export!("builtin", |ctx: Ctx<'js>,
                            name: String,
                            b: TypedArray<'js, u8>,
                            command: Option<TypedArray<'js, u8>>|
         -> R<Value<'js>> {
            let command = command.as_ref().map(bytes_of);
            match tree::builtin(&name, &bytes_of(&b), command.as_deref()) {
                Some(f) => Ok(tree::to_js(&ctx, &f)?.into_value()),
                None => Ok(Value::new_null(ctx.clone())),
            }
        });
        export!("contactless", |ctx: Ctx<'js>,
                                o: Object<'js>|
         -> R<Object<'js>> {
            let c = contactless_from_js(&ctx, &o)?;
            tree::to_js(&ctx, &card_info::tree(&c))
        });
        export!("amend", |ctx: Ctx<'js>,
                          number: u32,
                          expected: String|
         -> R<Option<String>> {
            scenario::check_expected(&expected)
                .map_err(|m| throw(&ctx, format!("expected answer \"{expected}\": {m}")))?;
            state(&ctx, |s| {
                s.call(|reply| Request::Amend {
                    number,
                    expected,
                    reply,
                })?
            })
        });
        export!("reader", |ctx: Ctx<'js>,
                           alias: Option<String>|
         -> R<Object<'js>> {
            let info = state(&ctx, |s| {
                s.need_run("The card")?;
                s.call(|reply| Request::Reader { alias, reply })?
            })?;
            let o = Object::new(ctx.clone())?;
            o.set("name", info.name)?;
            o.set("atr", new_bytes(&ctx, info.atr)?)?;
            o.set("contactless", contactless_to_js(&ctx, info.contactless)?)?;
            Ok(o)
        });
        // The aliases once the script runs; null while it loads, when they aren't read yet.
        export!("readers", |ctx: Ctx<'js>| -> Option<Vec<String>> {
            with_state(&ctx, |s| {
                s.running.get().then(|| s.aliases.borrow().clone())
            })
        });
        export!("ctlCode", |n: u32| crate::card::ctl_code(n));
        export!("reconnect", |ctx: Ctx<'js>,
                              alias: Option<String>,
                              disposition: String,
                              share: Option<String>,
                              protocol: Option<String>|
         -> R<Object<'js>> {
            let how = Reconnect {
                disposition: disposition_of(&disposition),
                // Checked in JavaScript.
                share: share.as_deref().map(|s| s.parse().unwrap_or(Share::Shared)),
                proto: protocol.as_deref().map(|p| p.parse().unwrap_or(Proto::Any)),
            };
            let info = state(&ctx, |s| {
                s.need_run("The card")?;
                s.call(|reply| Request::Reconnect { alias, how, reply })?
            })?;
            let o = Object::new(ctx.clone())?;
            o.set("name", info.name)?;
            o.set("atr", new_bytes(&ctx, info.atr)?)?;
            o.set("contactless", contactless_to_js(&ctx, info.contactless)?)?;
            Ok(o)
        });
        export!("disconnect", |ctx: Ctx<'js>,
                               alias: Option<String>,
                               disposition: String|
         -> R<()> {
            let disposition = disposition_of(&disposition);
            state(&ctx, |s| {
                s.need_run("The card")?;
                s.call(|reply| Request::Disconnect {
                    alias,
                    disposition,
                    reply,
                })?
            })
        });
        export!("step", |ctx: Ctx<'js>, text: String| {
            with_state(&ctx, |s| s.tell(Request::Step(text)));
        });
        export!("note", |ctx: Ctx<'js>, level: String, text: String| {
            let note = match level.as_str() {
                "info" => Note::Info,
                "warn" => Note::Warn,
                "error" => Note::Error,
                _ => Note::Log,
            };
            with_state(&ctx, |s| s.tell(Request::Note(note, text)));
        });
        export!("check", |ctx: Ctx<'js>, passed: bool, text: String| {
            with_state(&ctx, |s| s.tell(Request::Check { passed, text }));
        });
        export!("compare", |ctx: Ctx<'js>,
                            pattern: String,
                            b: TypedArray<'js, u8>|
         -> R<Option<String>> {
            scenario::check_expected(&pattern)
                .map_err(|m| throw(&ctx, format!("pattern \"{pattern}\": {m}")))?;
            Ok(scenario::compare(&pattern, &bytes_of(&b)))
        });
        export!("display", |ctx: Ctx<'js>, file: String| -> String {
            with_state(&ctx, |s| s.places.borrow().display(Path::new(&file)))
        });
        export!("sleep", |ctx: Ctx<'js>, ms: f64| {
            with_state(&ctx, |s| s.sleep(ms));
        });

        // ---------------------------------------------------------------- the user
        export!("ask", |ctx: Ctx<'js>,
                        name: String,
                        spec: Object<'js>|
         -> R<Value<'js>> {
            let field = field_of(&name, &spec).map_err(|e| throw(&ctx, e))?;
            let v = state(&ctx, |s| {
                s.need_run("A question")?;
                s.call(|reply| Request::Ask { field, reply })?
            })?;
            value_to_js(&ctx, &v)
        });
        export!("form", |ctx: Ctx<'js>,
                         title: String,
                         specs: Object<'js>|
         -> R<Object<'js>> {
            let mut fields = Vec::new();
            for k in specs.keys::<String>() {
                let name = k?;
                let spec: Object = specs
                    .get(name.as_str())
                    .map_err(|_| throw(&ctx, format!("form: {name} is an object")))?;
                fields.push(
                    field_of(&name, &spec)
                        .map_err(|e| throw(&ctx, format!("form: {name}: {e}")))?,
                );
            }
            if fields.is_empty() {
                return Err(throw(&ctx, "form: no field to ask"));
            }
            let names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
            let values = state(&ctx, |s| {
                s.need_run("A question")?;
                s.call(|reply| Request::Form {
                    title,
                    fields,
                    reply,
                })?
            })?;
            let o = Object::new(ctx.clone())?;
            for (name, v) in names.iter().zip(&values) {
                o.set(name.as_str(), value_to_js(&ctx, v)?)?;
            }
            Ok(o)
        });
        export!("show", |ctx: Ctx<'js>,
                         title: String,
                         spec: Object<'js>|
         -> R<()> {
            let kind: String = spec.get("kind")?;
            let bytes = |key: &str| -> R<Vec<u8>> {
                let t: Option<TypedArray<'js, u8>> = spec.get(key)?;
                Ok(t.as_ref().map(bytes_of).unwrap_or_default())
            };
            let view = match kind.as_str() {
                "bytes" => View::Bytes(bytes("bytes")?),
                "tree" => {
                    let tree: Value = spec.get("tree")?;
                    View::Tree {
                        source: bytes("bytes")?,
                        tree: tree::from_js(&tree)
                            .map_err(|e| throw(&ctx, format!("show: {e}")))?,
                    }
                }
                "table" => View::Table {
                    columns: spec.get("columns")?,
                    rows: spec.get("rows")?,
                },
                _ => View::Text(spec.get("text")?),
            };
            with_state(&ctx, |s| s.tell(Request::Show { title, view }));
            Ok(())
        });
        export!(
            "progress",
            |ctx: Ctx<'js>, done: f64, total: f64, text: Option<String>| {
                with_state(&ctx, |s| {
                    s.tell(Request::Progress {
                        done,
                        total,
                        text: text.unwrap_or_default(),
                    })
                });
            }
        );

        // ---------------------------------------------------------------- cryptography
        export!("cipher", |ctx: Ctx<'js>,
                           name: String,
                           mode: String,
                           encrypt: bool,
                           key: TypedArray<'js, u8>,
                           iv: Option<TypedArray<'js, u8>>,
                           data: TypedArray<'js, u8>|
         -> R<TypedArray<'js, u8>> {
            let c = Cipher::parse(&name).map_err(|e| throw(&ctx, e))?;
            let mode = if mode == "cbc" { Mode::Cbc } else { Mode::Ecb };
            let iv = iv.map(|v| bytes_of(&v));
            let out = crypto::cipher(
                c,
                mode,
                encrypt,
                &bytes_of(&key),
                iv.as_deref(),
                &bytes_of(&data),
            )
            .map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, out)
        });
        export!("cbcMac", |ctx: Ctx<'js>,
                           name: String,
                           key: TypedArray<'js, u8>,
                           data: TypedArray<'js, u8>,
                           iv: Option<TypedArray<'js, u8>>|
         -> R<TypedArray<'js, u8>> {
            let c = Cipher::parse(&name).map_err(|e| throw(&ctx, e))?;
            let iv = iv.map(|v| bytes_of(&v));
            let out = crypto::cbc_mac(c, &bytes_of(&key), &bytes_of(&data), iv.as_deref())
                .map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, out)
        });
        export!("retailMac", |ctx: Ctx<'js>,
                              key: TypedArray<'js, u8>,
                              data: TypedArray<'js, u8>,
                              iv: Option<TypedArray<'js, u8>>|
         -> R<TypedArray<'js, u8>> {
            let iv = iv.map(|v| bytes_of(&v));
            let out = crypto::retail_mac(&bytes_of(&key), &bytes_of(&data), iv.as_deref())
                .map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, out)
        });
        export!("cmac", |ctx: Ctx<'js>,
                         name: String,
                         key: TypedArray<'js, u8>,
                         data: TypedArray<'js, u8>|
         -> R<TypedArray<'js, u8>> {
            let c = Cipher::parse(&name).map_err(|e| throw(&ctx, e))?;
            let out =
                crypto::cmac(c, &bytes_of(&key), &bytes_of(&data)).map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, out)
        });
        export!("digest", |ctx: Ctx<'js>,
                           name: String,
                           data: TypedArray<'js, u8>|
         -> R<TypedArray<'js, u8>> {
            let h = Hash::parse(&name).map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, crypto::digest(h, &bytes_of(&data)))
        });
        export!("hmac", |ctx: Ctx<'js>,
                         name: String,
                         key: TypedArray<'js, u8>,
                         data: TypedArray<'js, u8>|
         -> R<TypedArray<'js, u8>> {
            let h = Hash::parse(&name).map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, crypto::hmac(h, &bytes_of(&key), &bytes_of(&data)))
        });
        export!("random", |ctx: Ctx<'js>,
                           n: f64|
         -> R<TypedArray<'js, u8>> {
            if !(0.0..=65536.0).contains(&n) || n.fract() != 0.0 {
                return Err(throw(
                    &ctx,
                    format!("random(n): n is from 0 to 65536, not {n}"),
                ));
            }
            let b = crypto::random(n as usize).map_err(|e| throw(&ctx, e))?;
            new_bytes(&ctx, b)
        });
        // RSA and elliptic curves: an operation's name and its arguments by name (see pk).
        export!("pk", |ctx: Ctx<'js>,
                       op: String,
                       args: Object<'js>|
         -> R<Value<'js>> {
            let a = pk_args(&args).map_err(|e| throw(&ctx, format!("{op}: {e}")))?;
            let out = pk::call(&op, &a).map_err(|e| throw(&ctx, e))?;
            pk_out(&ctx, out)
        });

        // ---------------------------------------------------------------- files
        export!("readFile", |ctx: Ctx<'js>,
                             path: String|
         -> R<TypedArray<'js, u8>> {
            let p = allowed(&ctx, &path, false)?;
            let b = read_whole(&ctx, &p)?;
            note_file(&ctx, "read", &p, b.len() as u64);
            new_bytes(&ctx, b)
        });
        export!("readText", |ctx: Ctx<'js>, path: String| -> R<String> {
            let p = allowed(&ctx, &path, false)?;
            let t = String::from_utf8(read_whole(&ctx, &p)?).map_err(|_| {
                throw(
                    &ctx,
                    format!("can't read {}: it isn't UTF-8 text", p.display()),
                )
            })?;
            note_file(&ctx, "read", &p, t.len() as u64);
            // A byte order mark isn't part of the text.
            Ok(t.strip_prefix('\u{FEFF}').map(str::to_string).unwrap_or(t))
        });
        export!("writeFile", |ctx: Ctx<'js>,
                              path: String,
                              data: TypedArray<'js, u8>,
                              append: Option<bool>|
         -> R<String> {
            write(&ctx, &path, &bytes_of(&data), append.unwrap_or(false))
        });
        export!("writeText", |ctx: Ctx<'js>,
                              path: String,
                              text: String,
                              append: Option<bool>|
         -> R<String> {
            write(&ctx, &path, text.as_bytes(), append.unwrap_or(false))
        });
        export!("exists", |ctx: Ctx<'js>, path: String| -> R<bool> {
            let p = allowed(&ctx, &path, false)?;
            Ok(p.exists())
        });
        export!("list", |ctx: Ctx<'js>, path: String| -> R<Array<'js>> {
            let p = allowed(&ctx, &path, false)?;
            let mut entries: Vec<_> = std::fs::read_dir(&p)
                .map_err(|e| io_error(&ctx, "list", &p, e))?
                .filter_map(Result::ok)
                .collect();
            entries.sort_by_key(|e| e.file_name());
            let out = Array::new(ctx.clone())?;
            for (i, e) in entries.iter().enumerate() {
                let o = Object::new(ctx.clone())?;
                let meta = e.metadata().ok();
                o.set("name", e.file_name().to_string_lossy().into_owned())?;
                o.set("dir", meta.as_ref().is_some_and(|m| m.is_dir()))?;
                o.set("size", meta.map(|m| m.len() as f64).unwrap_or(0.0))?;
                out.set(i, o)?;
            }
            Ok(out)
        });
        export!("output", |ctx: Ctx<'js>, name: Option<String>| -> String {
            with_state(&ctx, |s| {
                let dir = s.places.borrow().out_dir.clone();
                let p = match name {
                    Some(n) if !n.is_empty() => super::fs::normalize(&dir.join(n)),
                    _ => dir,
                };
                p.to_string_lossy().into_owned()
            })
        });
        export!("resolve", |ctx: Ctx<'js>, path: String| -> String {
            with_state(&ctx, |s| {
                s.places
                    .borrow()
                    .resolve(&path)
                    .to_string_lossy()
                    .into_owned()
            })
        });
        export!("remove", |ctx: Ctx<'js>, path: String| -> R<()> {
            let p = allowed(&ctx, &path, true)?;
            let r = if p.is_dir() {
                std::fs::remove_dir_all(&p)
            } else {
                std::fs::remove_file(&p)
            };
            r.map_err(|e| io_error(&ctx, "remove", &p, e))?;
            with_state(&ctx, |s| {
                let shown = s.places.borrow().display(&p);
                s.tell(Request::Note(Note::File, format!("removed {shown}")));
            });
            Ok(())
        });
        export!("makeDir", |ctx: Ctx<'js>, path: String| -> R<()> {
            let p = allowed(&ctx, &path, true)?;
            std::fs::create_dir_all(&p).map_err(|e| io_error(&ctx, "create", &p, e))
        });
        Ok(())
    }
}

/// Writes (or appends) `data` to `path`, its folder created if needed.
fn write(ctx: &Ctx, path: &str, data: &[u8], append: bool) -> R<String> {
    let p = allowed(ctx, path, true)?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io_error(ctx, "create", dir, e))?;
    }
    let r = if append {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&p)
            .and_then(|mut f| f.write_all(data))
    } else {
        std::fs::write(&p, data)
    };
    r.map_err(|e| io_error(ctx, "write", &p, e))?;
    note_file(
        ctx,
        if append { "appended to" } else { "wrote" },
        &p,
        data.len() as u64,
    );
    Ok(p.to_string_lossy().into_owned())
}
