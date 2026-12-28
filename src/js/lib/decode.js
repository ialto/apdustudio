// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio/decode" module: decoded structures. A decoder is a function from bytes to a
// field ({ name, value, meaning, bytes or bits, reference, problem, children }); the decoders
// built into ApduStudio give theirs in the same form. See docs/js-api.md.

import * as native from "apdustudio:native";
import { bytes, Bits, BitWriter, checkTree, values } from "apdustudio";

export { Bits, BitWriter, checkTree, values };

function builtin(name, b, command) {
  const tree = native.builtin(name, bytes(b), command === undefined || command === null ? null : bytes(command));
  if (tree === null) {
    throw new TypeError(`${name}: the bytes aren't wholly BER-TLV (tags of 1 to 3 bytes, definite lengths of up to 3 bytes, 512 objects at most)`);
  }
  return tree;
}

/** An ATR, decoded as the detail shows it (ISO/IEC 7816-3, PC/SC part 3). */
export function atr(b) {
  return builtin("atr", b);
}

/** The technologies of `reader().contactless`, with their own fields: a length in bytes, else a byte. */
const TECHS = {
  "NFC-A": { atqa: 2, sak: "byte" },
  "NFC-B": { applicationData: 4, protocolInfo: "bytes" },
  "NFC-F": { pmm: 8, systemCode: 2 },
  "NFC-V": { dsfid: "byte", responseFlags: "byte" },
};
const STORAGE_CLASSES = ["MifareClassic", "MifareUltralight"];

/**
 * What a reader told of a contactless card (`reader().contactless`), decoded as Card info shows
 * it: a type A or B card's values by ISO/IEC 14443-3, an NFC-F or NFC-V card's as they are. The
 * root's value holds the bytes its fields lie in, one after another.
 */
export function contactless(c) {
  if (c === null || typeof c !== "object" || Array.isArray(c) || c instanceof Uint8Array) {
    throw new TypeError(`contactless: takes reader().contactless, not ${kind(c)}`);
  }
  const own = TECHS[c.tech];
  if (!own) throw new TypeError(`contactless: tech is "NFC-A", "NFC-B", "NFC-F" or "NFC-V", not ${kind(c.tech)}`);
  if (typeof c.storage !== "boolean") throw new TypeError(`contactless: storage is true or false, not ${kind(c.storage)}`);
  const given = { tech: c.tech, storage: c.storage, uid: part(c, "uid", "bytes") };
  for (const [k, size] of Object.entries(own)) given[k] = part(c, k, size);
  for (const k of ["historical", "hiLayerResponse"]) given[k] = c[k] === null || c[k] === undefined ? null : part(c, k, "bytes");
  const classes = c.storageClasses ?? [];
  if (!Array.isArray(classes)) throw new TypeError(`contactless: storageClasses is a list, not ${kind(classes)}`);
  for (const s of classes) {
    if (!STORAGE_CLASSES.includes(s)) throw new TypeError(`contactless: storageClasses: ${kind(s)} isn't one of ${STORAGE_CLASSES.join(", ")}`);
  }
  given.storageClasses = [...classes];
  return native.contactless(given);
}

/** A field of `reader().contactless`, checked: bytes, `n` bytes, or a byte. */
function part(c, k, size) {
  const v = c[k];
  const what = size === "byte" ? "a byte" : size === "bytes" ? "bytes" : `${size} bytes`;
  if (v === null || v === undefined) throw new TypeError(`contactless: an ${c.tech} card's ${k} is ${what}, ${v === null ? "not null" : "and it is missing"}`);
  if (size === "byte") {
    if (!Number.isInteger(v) || v < 0 || v > 255) throw new TypeError(`contactless: ${k} is a byte, from 0 to 255, not ${kind(v)}`);
    return v;
  }
  const b = bytes(v);
  if (typeof size === "number" && b.length !== size) throw new RangeError(`contactless: ${k} is ${size} bytes, not ${b.length}`);
  return b;
}

/** A command APDU, decoded (ISO/IEC 7816-4 §5, PC/SC part 3 for class FF). */
export function command(b) {
  return builtin("command", b);
}

/**
 * An answer, status word included, decoded (ISO/IEC 7816-4). `command`, the command it answers,
 * tells what its data is when the data alone doesn't: the object GET DATA asked for.
 */
export function response(b, command) {
  return builtin("response", b, command);
}

/**
 * BER-TLV objects, decoded (ISO/IEC 8825-1); throws if the bytes aren't BER-TLV. Each primitive
 * object has its value bytes as `value`. `options.tags` names the tags ISO/IEC 7816-4 doesn't,
 * by tag or by template and tag, and says what their values mean:
 *
 *   decode.tlv(data, { tags: { "DF20": "Counter",
 *                              "E1/50": "Record label",
 *                              "DF21": { name: "Options", fields: (v) => [...] } },
 *                      reference: "My card's specification, section 4" })
 */
export function tlv(b, options = {}) {
  const data = bytes(b);
  if (options === null || typeof options !== "object") throw new TypeError(`tlv: options are an object, not ${kind(options)}`);
  for (const k of Object.keys(options)) {
    if (k !== "tags" && k !== "reference") throw new TypeError(`tlv: unknown option "${k}" (it takes tags and reference)`);
  }
  if (options.reference !== undefined && typeof options.reference !== "string") {
    throw new TypeError(`tlv: reference is ${kind(options.reference)}, not text`);
  }
  const tags = dictionary(options.tags);
  const tree = builtin("tlv", data);
  name(tree.children ?? [], data, null, tags, options.reference);
  return tree;
}

const ENTRY_KEYS = ["name", "meaning", "fields", "reference"];

function kind(v) {
  if (v === null) return "null";
  if (Array.isArray(v)) return "a list";
  if (v instanceof Uint8Array) return "bytes";
  return typeof v === "object" ? "an object" : typeof v === "string" ? `"${v}"` : String(v);
}

/** The tags' entries by "DF20" or "A5/88", checked. */
function dictionary(tags) {
  const out = new Map();
  if (tags === undefined) return out;
  if (tags === null || typeof tags !== "object" || Array.isArray(tags)) {
    throw new TypeError(`tlv: tags are an object, such as { "DF20": "Counter" }, not ${kind(tags)}`);
  }
  for (const [key, e] of Object.entries(tags)) {
    const k = key.replace(/\s+/g, "").toUpperCase();
    if (!/^(?:(?:[0-9A-F]{2}){1,3}\/)?(?:[0-9A-F]{2}){1,3}$/.test(k)) {
      throw new TypeError(`tlv: tags["${key}"]: a key is a tag in hex ("DF20"), or a template's and a tag ("A5/88")`);
    }
    const entry = typeof e === "string" ? { name: e } : e;
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
      throw new TypeError(`tlv: tags["${key}"] is ${kind(e)}: a name, or { name, meaning, fields, reference }`);
    }
    for (const p of Object.keys(entry)) {
      if (!ENTRY_KEYS.includes(p)) throw new TypeError(`tlv: tags["${key}"]: unknown key "${p}" (an entry has ${ENTRY_KEYS.join(", ")})`);
    }
    for (const p of ["name", "reference"]) {
      if (entry[p] !== undefined && typeof entry[p] !== "string") throw new TypeError(`tlv: tags["${key}"]: ${p} is ${kind(entry[p])}, not text`);
    }
    const m = entry.meaning;
    if (m !== undefined && typeof m !== "function" && (m === null || typeof m !== "object" || Array.isArray(m))) {
      throw new TypeError(`tlv: tags["${key}"]: meaning is ${kind(m)}: a function of the value, or the texts of known values ({ "01": "Yes" })`);
    }
    if (entry.fields !== undefined && typeof entry.fields !== "function") {
      throw new TypeError(`tlv: tags["${key}"]: fields is ${kind(entry.fields)}, not a function of the value`);
    }
    if (m !== undefined && typeof m === "object") {
      const known = {};
      for (const [v, text] of Object.entries(m)) known[v.replace(/\s+/g, "").toUpperCase()] = text;
      out.set(k, { ...entry, meaning: known });
    } else {
      out.set(k, entry);
    }
  }
  return out;
}

/** A tag in hex, as keys write it. */
function tagHex(t) {
  const h = t.toString(16).toUpperCase();
  return h.length % 2 ? "0" + h : h;
}

/** The tag of the object at `i`, and its header's length (tag and length bytes). */
function headerAt(d, i) {
  let tag = d[i];
  let n = 1;
  if ((d[i] & 0x1f) === 0x1f) {
    do {
      tag = tag * 256 + d[i + n];
    } while (d[i + n++] & 0x80);
  }
  const l = d[i + n];
  return { tag, header: n + (l & 0x80 ? 1 + (l & 0x7f) : 1) };
}

/** Gives the objects their values, and the names and meanings of `tags`. */
function name(fields, data, parent, tags, reference) {
  for (const f of fields) {
    if (!f.bytes) continue;
    const { tag, header } = headerAt(data, f.bytes[0]);
    const key = tagHex(tag);
    const entry = (parent !== null && tags.get(`${tagHex(parent)}/${key}`)) || tags.get(key);
    if (entry) {
      if (entry.name !== undefined) f.name = entry.name;
      const ref = entry.reference ?? reference;
      if (ref !== undefined) f.reference = ref;
    }
    if (f.children) {
      name(f.children, data, tag, tags, reference);
      continue;
    }
    const first = f.bytes[0] + header;
    const value = data.slice(first, f.bytes[0] + f.bytes[1]);
    f.value = value;
    if (!entry) continue;
    const at = `tlv: ${key}`;
    if (entry.meaning !== undefined) {
      const m = typeof entry.meaning === "function" ? call(at, entry.meaning, value) : entry.meaning[hexOf(value)];
      if (m && typeof m === "object") {
        if (m.meaning !== undefined) f.meaning = String(m.meaning);
        if (m.problem !== undefined) f.problem = String(m.problem);
      } else if (m !== undefined && m !== null) {
        f.meaning = String(m);
      }
    }
    if (entry.fields !== undefined) {
      let kids = call(at, entry.fields, value);
      if (kids === null || kids === undefined) continue;
      if (!Array.isArray(kids)) kids = [kids];
      for (const k of kids) place(k, first, value.length, [at]);
      f.children = kids;
    }
  }
}

/** An entry's function, given a copy of the value; its error says which tag. */
function call(at, fn, value) {
  try {
    return fn(value.slice());
  } catch (e) {
    if (e instanceof Error) e.message = `${at}: ${e.message}`;
    throw e;
  }
}

function hexOf(v) {
  return Array.from(v, (x) => x.toString(16).toUpperCase().padStart(2, "0")).join("");
}

/** Moves a field given in its value's positions to the data's, checking it stays in the value. */
function place(f, first, size, path) {
  if (!f || typeof f !== "object" || Array.isArray(f)) throw new TypeError(`${path.join(" > ")}: fields returns fields ({ name, ... }), not ${kind(f)}`);
  const here = [...path, f.name];
  const at = here.join(" > ");
  if (Array.isArray(f.bytes) && f.bytes.length === 2) {
    if (f.bytes[0] + f.bytes[1] > size) {
      throw new RangeError(`${at}: bytes [${f.bytes.join(", ")}] go past the value's ${size === 1 ? "1 byte" : `${size} bytes`} (fields count from the value's first byte)`);
    }
    f.bytes = [f.bytes[0] + first, f.bytes[1]];
  }
  if (Array.isArray(f.bits) && f.bits.length === 2) {
    if (f.bits[0] + f.bits[1] > size * 8) {
      throw new RangeError(`${at}: bits [${f.bits.join(", ")}] go past the value's ${size * 8} bits (fields count from the value's first bit)`);
    }
    f.bits = [f.bits[0] + first * 8, f.bits[1]];
  }
  if (Array.isArray(f.children)) for (const c of f.children) place(c, first, size, here);
}
