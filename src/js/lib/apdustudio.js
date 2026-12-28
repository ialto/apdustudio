// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio" module: bytes, the connected card, steps and checks. See docs/js-api.md.

import * as native from "apdustudio:native";

/** ApduStudio's version, such as "1.2.0". */
export const version = native.version();
/** The version of this API: a script's `meta.api` may not be higher. */
export const api = native.api();

// ---------------------------------------------------------------- bytes

function hexText(s) {
  const t = s.replace(/\s+/g, "");
  if (!/^[0-9A-Fa-f]*$/.test(t)) throw new TypeError(`not hexadecimal: "${s}" (fromText gives a text's bytes)`);
  if (t.length % 2) throw new TypeError(`an odd number of hex digits: "${s}"`);
  const out = new Uint8Array(t.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(t.substr(2 * i, 2), 16);
  return out;
}

/**
 * Bytes from hex text (spaces ignored), numbers (0 to 255), arrays and other bytes, joined.
 * bytes("00 A4 04 00", aid.length, aid)
 */
export function bytes(...parts) {
  const chunks = [];
  for (const p of parts) {
    if (p instanceof Uint8Array) chunks.push(p);
    else if (typeof p === "string") chunks.push(hexText(p));
    else if (typeof p === "number") {
      if (!Number.isInteger(p) || p < 0 || p > 255) throw new RangeError(`not a byte: ${p}`);
      chunks.push(Uint8Array.of(p));
    } else if (Array.isArray(p) || ArrayBuffer.isView(p)) chunks.push(bytes(...p));
    else if (p instanceof ArrayBuffer) chunks.push(new Uint8Array(p));
    else throw new TypeError(`can't make bytes of ${format(p)}`);
  }
  return chunks.length === 1 ? chunks[0].slice() : join(chunks);
}

function join(chunks) {
  const out = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

/** Bytes joined: concat(a, b, "90 00"). */
export function concat(...parts) {
  return join(parts.map((p) => (p instanceof Uint8Array ? p : bytes(p))));
}

/** Bytes as hex: "00 A4 04 00" (`separator` between bytes, a space by default). */
export function hex(b, separator = " ") {
  const v = b instanceof Uint8Array ? b : bytes(b);
  return Array.from(v, (x) => x.toString(16).toUpperCase().padStart(2, "0")).join(separator);
}

/** `a` XOR `b`, of the same length. */
export function xor(a, b) {
  const x = bytes(a);
  const y = bytes(b);
  if (x.length !== y.length) throw new RangeError(`xor of ${x.length} and ${y.length} bytes`);
  return x.map((v, i) => v ^ y[i]);
}

/** Whether `a` and `b` hold the same bytes. */
export function equal(a, b) {
  const x = bytes(a);
  const y = bytes(b);
  return x.length === y.length && x.every((v, i) => v === y[i]);
}

/** `n` zero bytes. */
export function zeros(n) {
  return new Uint8Array(n);
}

/** Bytes read as an unsigned number, big-endian unless `littleEndian`; 6 bytes at most. */
export function toNumber(b, littleEndian = false) {
  const v = bytes(b);
  if (v.length > 6) throw new RangeError(`${v.length} bytes don't fit a number: use toBigInt`);
  return Number(toBigInt(v, littleEndian));
}

/** Bytes read as an unsigned BigInt, big-endian unless `littleEndian`. */
export function toBigInt(b, littleEndian = false) {
  const v = bytes(b);
  const order = littleEndian ? Array.from(v).reverse() : Array.from(v);
  return order.reduce((n, x) => (n << 8n) | BigInt(x), 0n);
}

/** `n` (a number or a BigInt, from 0) as `length` bytes, big-endian unless `littleEndian`. */
export function fromNumber(n, length, littleEndian = false) {
  let v = BigInt(n);
  if (v < 0n) throw new RangeError(`not from 0: ${n}`);
  const out = new Uint8Array(length);
  for (let i = length - 1; i >= 0; i--) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  if (v !== 0n) throw new RangeError(`${n} doesn't fit ${length} bytes`);
  return littleEndian ? out.reverse() : out;
}

const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** Bytes in base64. */
export function toBase64(b) {
  const v = bytes(b);
  let s = "";
  for (let i = 0; i < v.length; i += 3) {
    const n = (v[i] << 16) | ((v[i + 1] ?? 0) << 8) | (v[i + 2] ?? 0);
    s += B64[(n >> 18) & 63] + B64[(n >> 12) & 63];
    s += i + 1 < v.length ? B64[(n >> 6) & 63] : "=";
    s += i + 2 < v.length ? B64[n & 63] : "=";
  }
  return s;
}

/** Bytes from base64 (spaces and line breaks ignored, as in PEM). */
export function fromBase64(s) {
  const t = s.replace(/\s+/g, "").replace(/=+$/, "");
  const out = [];
  let n = 0;
  let bits = 0;
  for (const c of t) {
    const k = B64.indexOf(c);
    if (k < 0) throw new TypeError(`not base64: "${c}"`);
    n = (n << 6) | k;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((n >> bits) & 0xff);
    }
  }
  return Uint8Array.from(out);
}

/** A text's bytes, in UTF-8: fromText("APDUSTUDIO"). */
export function fromText(s) {
  if (typeof s !== "string") throw new TypeError(`fromText takes text, not ${format(s)}`);
  const out = [];
  for (const ch of s) {
    let c = ch.codePointAt(0);
    if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd; // a lone surrogate
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return Uint8Array.from(out);
}

/** Bytes read as UTF-8 text; a byte that isn't UTF-8 reads as U+FFFD. */
export function toText(b) {
  const v = bytes(b);
  let s = "";
  for (let i = 0; i < v.length; ) {
    const x = v[i];
    const n = x < 0x80 ? 0 : x >= 0xc2 && x <= 0xdf ? 1 : x >= 0xe0 && x <= 0xef ? 2 : x >= 0xf0 && x <= 0xf4 ? 3 : -1;
    let c = n === 0 ? x : x & (0x3f >> n);
    let ok = n >= 0 && i + n < v.length;
    for (let k = 1; ok && k <= n; k++) {
      if ((v[i + k] & 0xc0) !== 0x80) ok = false;
      else c = (c << 6) | (v[i + k] & 63);
    }
    // Overlong forms, surrogates and code points past U+10FFFF aren't UTF-8.
    if (ok && n === 2 && (c < 0x800 || (c >= 0xd800 && c <= 0xdfff))) ok = false;
    if (ok && n === 3 && (c < 0x10000 || c > 0x10ffff)) ok = false;
    if (ok) {
      s += String.fromCodePoint(c);
      i += n + 1;
    } else {
      s += "\ufffd";
      i += 1;
    }
  }
  return s;
}

// ---------------------------------------------------------------- BER-TLV

function readTlv(v, at, end) {
  const start = at;
  if (at >= end) throw new RangeError("a TLV ends early");
  let tag = v[at++];
  if ((tag & 0x1f) === 0x1f) {
    do {
      if (at >= end) throw new RangeError("a TLV's tag ends early");
      tag = tag * 256 + v[at];
    } while (v[at++] & 0x80);
  }
  const tagBytes = v.slice(start, at);
  if (at >= end) throw new RangeError(`tag ${hex(tagBytes, "")} has no length`);
  let length = v[at++];
  if (length & 0x80) {
    const n = length & 0x7f;
    if (n === 0 || n > 4 || at + n > end) throw new RangeError(`tag ${hex(tagBytes, "")}: a wrong length`);
    length = 0;
    for (let i = 0; i < n; i++) length = length * 256 + v[at++];
  }
  if (at + length > end) throw new RangeError(`tag ${hex(tagBytes, "")}: ${length} bytes announced, ${end - at} left`);
  const value = v.slice(at, at + length);
  const object = { tag, tagBytes, length, value };
  if (tagBytes[0] & 0x20) {
    try {
      object.children = parseAll(value);
    } catch {
      // Not TLV inside after all: the value stays as bytes.
    }
  }
  return [object, at + length];
}

function parseAll(v) {
  const out = [];
  let at = 0;
  while (at < v.length) {
    // Padding between objects (00 or FF) is skipped.
    if (v[at] === 0x00 || v[at] === 0xff) {
      at++;
      continue;
    }
    const [o, next] = readTlv(v, at, v.length);
    out.push(o);
    at = next;
  }
  return out;
}

function tagOf(t) {
  if (typeof t === "number") return t;
  const b = bytes(t);
  return b.reduce((n, x) => n * 256 + x, 0);
}

function lengthBytes(n) {
  if (n < 0x80) return Uint8Array.of(n);
  const out = [];
  for (let v = n; v > 0; v = Math.floor(v / 256)) out.unshift(v % 256);
  return Uint8Array.of(0x80 | out.length, ...out);
}

export const tlv = {
  /** The BER-TLV objects of `b`: { tag, tagBytes, length, value, children? }. */
  parse(b) {
    return parseAll(bytes(b));
  },
  /** The first object with `tag` (a number such as 0x84, or its bytes), at any depth. */
  find(b, tag) {
    const want = tagOf(tag);
    const walk = (list) => {
      for (const o of list) {
        if (o.tag === want) return o;
        const inner = o.children && walk(o.children);
        if (inner) return inner;
      }
      return undefined;
    };
    return walk(Array.isArray(b) ? b : parseAll(bytes(b)));
  },
  /** An object: `tag` (a number or its bytes) and `value`, bytes or objects built before. */
  build(tag, ...value) {
    const t = typeof tag === "number" ? fromNumber(tag, Math.max(1, Math.ceil(Math.log2(tag + 1) / 8))) : bytes(tag);
    const v = concat(...value);
    return concat(t, lengthBytes(v.length), v);
  },
};

// ---------------------------------------------------------------- commands

/**
 * A command: CLA, INS, P1, P2, then its data (bytes, or null) and Le (a number, or none),
 * short or extended as their lengths need.
 */
export function apdu(cla, ins, p1, p2, data, le) {
  for (const [name, v] of [["CLA", cla], ["INS", ins], ["P1", p1], ["P2", p2]]) {
    if (!Number.isInteger(v) || v < 0 || v > 255) throw new RangeError(`${name} isn't a byte: ${v}`);
  }
  const body = data === undefined || data === null ? new Uint8Array(0) : bytes(data);
  const hasLe = le !== undefined && le !== null;
  if (hasLe && (!Number.isInteger(le) || le < 0 || le > 65536)) throw new RangeError(`Le is from 0 to 65536: ${le}`);
  if (body.length > 65535) throw new RangeError(`${body.length} bytes of data: 65535 at most`);
  const extended = body.length > 255 || (hasLe && le > 256);
  const parts = [Uint8Array.of(cla, ins, p1, p2)];
  if (!extended) {
    if (body.length) parts.push(Uint8Array.of(body.length), body);
    if (hasLe) parts.push(Uint8Array.of(le === 256 ? 0 : le));
  } else {
    if (body.length) parts.push(Uint8Array.of(0, body.length >> 8, body.length & 0xff), body);
    if (hasLe) {
      const n = le === 65536 ? 0 : le;
      parts.push(body.length ? Uint8Array.of(n >> 8, n & 0xff) : Uint8Array.of(0, n >> 8, n & 0xff));
    }
  }
  return join(parts);
}

// ---------------------------------------------------------------- bits

/**
 * Reads a bit string field by field, from the first byte's most significant bit:
 * const b = new Bits(data); b.field("Version", 4).
 */
export class Bits {
  constructor(data, position = 0) {
    this.data = bytes(data);
    this.seek(position);
  }

  /** How many bits there are. */
  get length() {
    return this.data.length * 8;
  }

  /** How many bits are left after the position. */
  get remaining() {
    return this.length - this.position;
  }

  /** Moves to bit `position`. */
  seek(position) {
    if (!Number.isInteger(position) || position < 0 || position > this.length) {
      throw new RangeError(`Bits: no bit ${position} in ${this.length}`);
    }
    this.position = position;
    return this;
  }

  /** Skips `n` bits. */
  skip(n) {
    this.#need(n);
    this.position += n;
    return this;
  }

  #need(n) {
    if (!Number.isInteger(n) || n < 0) throw new RangeError(`Bits: ${n} isn't a number of bits`);
    if (n > this.remaining) {
      throw new RangeError(`Bits: ${n} bits asked at bit ${this.position}, ${this.remaining} left`);
    }
  }

  #bit(i) {
    return (this.data[i >> 3] >> (7 - (i & 7))) & 1;
  }

  /** The next `n` bits as a number (53 at most: readBigInt for more), without moving. */
  peek(n) {
    if (n > 53) throw new RangeError(`Bits: ${n} bits don't fit in a number: readBigInt(${n})`);
    this.#need(n);
    let v = 0;
    for (let i = 0; i < n; i++) v = v * 2 + this.#bit(this.position + i);
    return v;
  }

  /** The next `n` bits as a number (53 at most: readBigInt for more). */
  read(n) {
    const v = this.peek(n);
    this.position += n;
    return v;
  }

  /** The next `n` bits as a BigInt. */
  readBigInt(n) {
    this.#need(n);
    let v = 0n;
    for (let i = 0; i < n; i++) v = (v << 1n) | BigInt(this.#bit(this.position + i));
    this.position += n;
    return v;
  }

  /** The next `n` bytes, aligned on a byte or not. */
  readBytes(n) {
    this.#need(8 * n);
    if (this.position % 8 === 0) {
      const at = this.position / 8;
      this.position += 8 * n;
      return this.data.slice(at, at + n);
    }
    const out = new Uint8Array(n);
    for (let i = 0; i < n; i++) out[i] = this.read(8);
    return out;
  }

  /**
   * The next `n` bits as a field: { name, value, bits or bytes, meaning }. `meaning` is text,
   * a function of the value (returning text, or { meaning, problem }), or the texts of the
   * known values ({ 0: "Disabled", 1: "Enabled" }).
   */
  field(name, n, meaning) {
    const first = this.position;
    const value = n > 53 ? this.readBigInt(n) : this.read(n);
    return described({ name, value, ...span(first, n) }, value, meaning);
  }

  /** The next `n` bytes as a field, its value the bytes. */
  bytesField(name, n, meaning) {
    const first = this.position;
    const value = this.readBytes(n);
    return described({ name, value, ...span(first, 8 * n) }, value, meaning);
  }

  /**
   * A field that groups others: `read(bits)` reads them and returns them (a list of fields);
   * the group covers the bits they took.
   */
  group(name, read, meaning) {
    const first = this.position;
    const children = read(this);
    if (!Array.isArray(children)) throw new TypeError(`Bits.group("${name}"): its function returns a list of fields`);
    return described({ name, ...span(first, this.position - first), children }, undefined, meaning);
  }
}

/** A field's place: whole bytes when it starts and ends on a byte, else bits. */
function span(first, n) {
  return first % 8 === 0 && n % 8 === 0 && n > 0 ? { bytes: [first / 8, n / 8] } : { bits: [first, n] };
}

function described(f, value, meaning) {
  if (meaning === undefined || meaning === null) return f;
  let m = meaning;
  if (typeof meaning === "function") m = meaning(value);
  else if (typeof meaning === "object") m = meaning[String(value)];
  if (m && typeof m === "object") {
    if (m.meaning !== undefined) f.meaning = String(m.meaning);
    if (m.problem !== undefined) f.problem = String(m.problem);
  } else if (m !== undefined && m !== null) {
    f.meaning = String(m);
  }
  return f;
}

/** Writes a bit string field by field: new BitWriter().write(1, 6).write(250, 24).bytes(). */
export class BitWriter {
  #bits = [];

  /** How many bits are written. */
  get length() {
    return this.#bits.length;
  }

  /** Writes `value` (a number or a BigInt from 0) on `n` bits, most significant first. */
  write(value, n) {
    if (!Number.isInteger(n) || n < 0) throw new RangeError(`BitWriter: ${n} isn't a number of bits`);
    let v;
    try {
      v = BigInt(value);
    } catch {
      throw new TypeError(`BitWriter: ${format(value)} isn't a whole number`);
    }
    if (v < 0n || v >> BigInt(n) !== 0n) throw new RangeError(`BitWriter: ${value} doesn't fit in ${n} bits`);
    for (let i = n - 1; i >= 0; i--) this.#bits.push(Number((v >> BigInt(i)) & 1n));
    return this;
  }

  /** Writes bytes, aligned on a byte or not. */
  writeBytes(b) {
    for (const x of bytes(b)) this.write(x, 8);
    return this;
  }

  /** The bits written, the last byte filled with zeros. */
  bytes() {
    const out = new Uint8Array(Math.ceil(this.#bits.length / 8));
    this.#bits.forEach((bit, i) => {
      out[i >> 3] |= bit << (7 - (i & 7));
    });
    return out;
  }
}

// ---------------------------------------------------------------- decoded trees

const FIELD_KEYS = ["name", "value", "meaning", "bytes", "bits", "reference", "problem", "children"];

/** What a value is, for errors: "a number", "an object". */
function kind(v) {
  if (Array.isArray(v)) return "a list";
  if (v instanceof Uint8Array) return "bytes";
  const t = typeof v;
  return t === "object" ? "an object" : t === "string" ? "text" : `a ${t}`;
}

/**
 * A decoded tree, checked against the bytes it was decoded from, in the form ApduStudio keeps
 * (a BigInt as its digits): an error says which field is wrong and why.
 */
export function checkTree(tree, source) {
  const size = source.length;
  let count = 0;
  const check = (f, path) => {
    if (++count > 10000) throw new RangeError("decode: a tree has at most 10000 fields");
    if (path.length > 64) throw new RangeError("decode: a tree nests at most 64 levels deep");
    if (!f || typeof f !== "object" || Array.isArray(f)) throw new TypeError(`decode: ${path.join(" > ") || "the tree"} isn't a field ({ name, ... })`);
    if (typeof f.name !== "string") throw new TypeError(`decode: ${path.join(" > ") || "the tree"} has no name`);
    const here = [...path, f.name];
    const at = here.join(" > ");
    for (const k of Object.keys(f)) {
      if (!FIELD_KEYS.includes(k)) throw new TypeError(`decode: ${at}: unknown key "${k}" (a field has ${FIELD_KEYS.join(", ")})`);
    }
    const out = { name: f.name };
    const v = f.value;
    if (typeof v === "bigint") out.bigint = v.toString();
    else if (v === undefined || v === null || typeof v === "number" || typeof v === "string" || typeof v === "boolean" || v instanceof Uint8Array) {
      if (v !== undefined && v !== null) out.value = v;
    } else throw new TypeError(`decode: ${at}: value is ${kind(v)}; a field's value is a number, a BigInt, text, a boolean or bytes`);
    for (const k of ["meaning", "reference", "problem"]) {
      if (f[k] === undefined || f[k] === null) continue;
      if (typeof f[k] !== "string") {
        const hint = k === "meaning" && typeof f[k] !== "number" ? " (Bits.field takes a function or the texts of known values, and makes the text)" : "";
        throw new TypeError(`decode: ${at}: ${k} is ${kind(f[k])}, not text${hint}`);
      }
      out[k] = f[k];
    }
    if (f.bytes !== undefined && f.bits !== undefined) throw new TypeError(`decode: ${at}: bytes or bits, not both`);
    for (const [k, unit, total] of [["bytes", "bytes", size], ["bits", "bits", 8 * size]]) {
      const p = f[k];
      if (p === undefined || p === null) continue;
      if (!Array.isArray(p) || p.length !== 2 || !p.every((x) => Number.isInteger(x) && x >= 0)) {
        throw new TypeError(`decode: ${at}: ${k} is ${Array.isArray(p) ? `[${p.join(", ")}]` : kind(p)}; it is [first, length], two whole numbers from 0`);
      }
      if (p[0] + p[1] > total) {
        throw new RangeError(`decode: ${at}: ${k} [${p[0]}, ${p[1]}] go past the ${total} ${unit} decoded`);
      }
      out[k] = [p[0], p[1]];
    }
    if (f.children !== undefined && f.children !== null) {
      if (!Array.isArray(f.children)) throw new TypeError(`decode: ${at}: children is ${kind(f.children)}, not a list of fields`);
      out.children = f.children.map((c) => check(c, here));
    }
    return out;
  };
  return check(tree, []);
}

/**
 * A tree's values as a plain object by name: a field with children gives an object of
 * theirs, another its value. A name met twice gives a list.
 */
export function values(tree) {
  const kids = tree?.children;
  if (!kids || kids.length === 0) return tree && tree.name ? { [tree.name]: tree.value } : {};
  const out = {};
  const lists = new Set();
  for (const c of kids) {
    const v = c.children && c.children.length ? values(c) : c.value;
    if (!Object.hasOwn(out, c.name)) {
      out[c.name] = v;
    } else {
      if (!lists.has(c.name)) out[c.name] = [out[c.name]];
      lists.add(c.name);
      out[c.name].push(v);
    }
  }
  return out;
}

// ---------------------------------------------------------------- the card

/** A check failed: the run stops there and counts it. */
export class ExpectationError extends Error {
  constructor(message) {
    super(message);
    this.name = "ExpectationError";
  }
}

/** A command got no answer: the run stops there. */
export class ExchangeError extends Error {
  constructor(message) {
    super(message);
    this.name = "ExchangeError";
  }
}

/** An answer to a command. */
export class Response {
  constructor(number, target, command, reply, took, reader) {
    /** Its number in the run (the report's [n]). */
    this.number = number;
    /** The alias of its reader, in a script with several readers (meta.readers). */
    this.reader = reader ?? undefined;
    this.command = command;
    /** The whole answer, status word included. */
    this.bytes = reply;
    /** How long it took, in milliseconds. */
    this.took = took;
    this.target = target;
    /** The tree `send`'s `decode` gave, if it was asked and the answer has data. */
    this.decoded = undefined;
    /** The decoded tree's values by name (`values(decoded)`). */
    this.values = undefined;
  }

  /** The data, without the status word (a reader's whole answer). */
  get data() {
    return this.target === "reader" ? this.bytes : this.bytes.subarray(0, Math.max(0, this.bytes.length - 2));
  }

  /** The status word, such as 0x9000 (undefined for a reader's answer). */
  get sw() {
    const n = this.bytes.length;
    return this.target === "reader" || n < 2 ? undefined : (this.bytes[n - 2] << 8) | this.bytes[n - 1];
  }

  get sw1() {
    return this.sw === undefined ? undefined : this.sw >> 8;
  }

  get sw2() {
    return this.sw === undefined ? undefined : this.sw & 0xff;
  }

  /** The status word is in ISO/IEC 7816-4's normal processing category (9000, 61xx). */
  get ok() {
    const s = this.sw;
    return s === 0x9000 || (s !== undefined && s >> 8 === 0x61);
  }

  /** Its expected answer ("90 00", "6F *"): a mismatch fails the command and stops the run. */
  expect(pattern) {
    const why = native.amend(this.number, String(pattern));
    if (why) throw new ExpectationError(`[${this.number}] expected ${pattern}: ${why}`);
    return this;
  }

  /** Its expected answer: a mismatch fails the command, and the run goes on. Returns whether it matched. */
  check(pattern) {
    return !native.amend(this.number, String(pattern));
  }

  toString() {
    return hex(this.bytes);
  }
}

const OPTIONS = ["step", "expect", "followUp", "plain", "decode"];

function sendTo(target, command, options = {}, alias = null, code = null) {
  if (options === null || typeof options !== "object") {
    throw new TypeError("send: the options are an object, such as { expect: \"90 00\" }");
  }
  for (const k of Object.keys(options)) {
    if (!OPTIONS.includes(k)) throw new TypeError(`send: unknown option "${k}" (this version knows ${OPTIONS.join(", ")})`);
  }
  const decode = options.decode;
  if (decode !== undefined && typeof decode !== "function") {
    throw new TypeError("send: decode is a function of the answer's data that returns a field ({ name, ... })");
  }
  if (options.step !== undefined) step(options.step);
  const cmd = bytes(command);
  const expected = options.expect === undefined ? null : String(options.expect);
  const followUp = options.followUp === undefined ? null : Boolean(options.followUp);
  const plain = options.plain === undefined || options.plain === null ? null : bytes(options.plain);
  const r = native.send(target, cmd, { expected, followUp, plain, reader: alias, code });
  if (r.error !== undefined) throw new ExchangeError(`[${r.number}] no answer: ${r.error}`);
  const response = new Response(r.number, target, cmd, r.reply, r.took, alias);
  if (r.mismatch) throw new ExpectationError(`[${r.number}] expected ${expected}: ${r.mismatch}`);
  // An answer without data (6A 82, say) has nothing to decode.
  if (decode && response.data.length) {
    const data = response.data.slice();
    const tree = decode(data, response);
    native.decoded(r.number, data, checkTree(tree, data));
    response.decoded = tree;
    response.values = values(tree);
  }
  return response;
}

const DISPOSITIONS = ["leave", "reset", "unpower"];
const SHARES = ["shared", "exclusive", "direct"];
const PROTOCOLS = ["T0", "T1", "any"];

/** `value` among `allowed`, in any case (as the command line and agents write them): the
 * allowed spelling. */
function oneOf(what, value, allowed) {
  const found =
    typeof value === "string" ? allowed.find((a) => a.toLowerCase() === value.toLowerCase()) : undefined;
  if (found === undefined) {
    throw new TypeError(`${what} is ${allowed.map((a) => `"${a}"`).join(", ")}: not ${JSON.stringify(value)}`);
  }
  return found;
}

/** The script's aliases (meta.readers) once it runs; null while it loads. */
function aliases() {
  return native.readers() ?? null;
}

/** The alias a reader stands for: `given`, or the first of meta.readers; null for the only one. */
function aliasOf(given) {
  const all = aliases();
  if (all === null) return given ?? null;
  if (given === undefined) return all.length ? all[0] : null;
  if (!all.length) {
    throw new TypeError(
      `reader("${given}"): the script names no readers: add export const meta = { readers: ["card", "${given}"] }, ` +
        "or use reader() for the connected card",
    );
  }
  if (!all.includes(given)) {
    throw new TypeError(`reader("${given}"): the script's readers are ${all.join(", ")} (meta.readers)`);
  }
  return given;
}

class Reader {
  #given;

  constructor(given) {
    this.#given = given;
  }

  /** Its alias in meta.readers; undefined in a script that uses the connected card only. */
  get alias() {
    return aliasOf(this.#given) ?? undefined;
  }

  /** Sends a command to the card; options: step, expect, followUp, plain, decode. */
  send(command, options) {
    return sendTo("card", command, options, aliasOf(this.#given));
  }

  /**
   * Sends a CCID escape command to the reader, with the control code the reader lists (else the
   * system's IOCTL_CCID_ESCAPE), or `code`: control(command, code) or
   * control(command, { code, step, expect }).
   */
  control(command, options = {}) {
    const given = typeof options === "number" ? { code: options } : options;
    if (given === null || typeof given !== "object") {
      throw new TypeError("control: the second argument is a control code or the options");
    }
    const { code, ...rest } = given;
    if (code !== undefined && !(Number.isInteger(code) && code >= 0 && code <= 0xffffffff)) {
      throw new TypeError(
        `control: the code is a whole number from 0 to 0xFFFFFFFF, not ${JSON.stringify(code)} ` +
          "(controlCode(3500) gives SCARD_CTL_CODE(3500) on this system)",
      );
    }
    return sendTo("reader", command, rest, aliasOf(this.#given), code ?? null);
  }

  /** The card's ATR. */
  get atr() {
    return native.reader(aliasOf(this.#given)).atr;
  }

  /** The reader's name. */
  get name() {
    return native.reader(aliasOf(this.#given)).name;
  }

  /**
   * What the reader told of the card as it found it, nothing sent: a phone's reader tells it,
   * a PC/SC reader doesn't (null). The connection's card, as the ATR.
   */
  get contactless() {
    return native.reader(aliasOf(this.#given)).contactless;
  }

  /**
   * Connects again: the card reset (by default), unpowered or left as it is first; share and
   * protocol default to the connection's. A disconnected reader is connected anew.
   */
  reconnect(options = {}) {
    if (options === null || typeof options !== "object") {
      throw new TypeError('reconnect: the options are an object, such as { disposition: "unpower" }');
    }
    for (const k of Object.keys(options)) {
      if (!["share", "protocol", "disposition"].includes(k)) {
        throw new TypeError(`reconnect: unknown option "${k}" (it knows share, protocol, disposition)`);
      }
    }
    const disposition = oneOf("reconnect: disposition", options.disposition ?? "reset", DISPOSITIONS);
    const share = options.share === undefined ? null : oneOf("reconnect: share", options.share, SHARES);
    const protocol =
      options.protocol === undefined ? null : oneOf("reconnect: protocol", options.protocol, PROTOCOLS);
    native.reconnect(aliasOf(this.#given), disposition, share, protocol);
    return this;
  }

  /** Disconnects: the card left as it is (by default), reset or unpowered. */
  disconnect(disposition = "leave") {
    native.disconnect(aliasOf(this.#given), oneOf("disconnect: disposition", disposition, DISPOSITIONS));
  }
}

const readersByAlias = new Map();

/**
 * A reader: reader() is the connected card, or the first of meta.readers; reader(alias) one of
 * meta.readers.
 */
export function reader(alias) {
  if (alias !== undefined && typeof alias !== "string") {
    throw new TypeError("reader(alias): the alias is text, one of meta.readers");
  }
  // reader() and reader("card") are the same object once the aliases are known.
  const key = aliasOf(alias) ?? alias ?? "";
  if (!readersByAlias.has(key)) readersByAlias.set(key, new Reader(alias));
  return readersByAlias.get(key);
}

/** SCARD_CTL_CODE(n) on this system: 0x310000 | n << 2 on Windows, 0x42000000 + n elsewhere. */
export function controlCode(n) {
  if (!(Number.isInteger(n) && n >= 0 && n <= 0xfff)) {
    throw new TypeError(`controlCode: n is a whole number from 0 to 4095, not ${JSON.stringify(n)}`);
  }
  return native.ctlCode(n);
}

/** Describes the commands that follow, in the report and the exchanges. */
export function step(text) {
  native.step(String(text));
}

/** Waits `ms` milliseconds (Stop ends the wait). */
export function sleep(ms) {
  native.sleep(Number(ms));
}

// ---------------------------------------------------------------- checks

/** Where the script is: "read.js:12:5", from the first frame outside ApduStudio's modules. */
export function where() {
  const stack = new Error().stack || "";
  for (const line of stack.split("\n")) {
    const m = /\(?([^()\s]+):(\d+):(\d+)\)?\s*$/.exec(line.trim());
    if (m && !m[1].startsWith("apdustudio")) return `${native.display(m[1])}:${m[2]}:${m[3]}`;
  }
  return "";
}

function same(a, b) {
  if (Object.is(a, b)) return true;
  if (a instanceof Uint8Array || b instanceof Uint8Array) {
    try {
      return equal(a, b);
    } catch {
      return false;
    }
  }
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((v, i) => same(v, b[i]));
  if (a && b && typeof a === "object" && typeof b === "object") {
    const ka = Object.keys(a);
    const kb = Object.keys(b);
    return ka.length === kb.length && ka.every((k) => same(a[k], b[k]));
  }
  return false;
}

// A value in a check. Whole numbers from 10 on show their hex too, as a card's values are read:
// "toBe 111 (0x6F)".
function shown(v) {
  if (typeof v === "number" && Number.isInteger(v) && v >= 10) return `${v} (0x${v.toString(16).toUpperCase()})`;
  return format(v, 1);
}

function matchers(actual, soft, negated) {
  // `plain`: the expected value is a count (toHaveLength), shown in decimal only.
  const verify = (passed, what, expected, withExpected = true, plain = false) => {
    const ok = negated ? !passed : passed;
    const name = negated ? `not.${what}` : what;
    const exp = withExpected ? ` ${plain ? format(expected, 1) : shown(expected)}` : "";
    const got = ok ? "" : `, received ${plain ? format(actual?.length, 1) : shown(actual)}`;
    const at = where();
    const text = `${name}${exp}${got}${at ? ` (${at})` : ""}`;
    native.check(ok, text);
    if (!ok && !soft) throw new ExpectationError(`expected ${shown(actual)} ${name}${exp}${at ? ` (${at})` : ""}`);
  };
  const m = {
    toBe: (e) => verify(Object.is(actual, e), "toBe", e),
    toEqual: (e) => verify(same(actual, e), "toEqual", e),
    toMatch: (p) => {
      let passed;
      if (p instanceof RegExp) passed = p.test(String(actual));
      else if (actual instanceof Uint8Array) passed = !native.compare(String(p), actual);
      else passed = String(actual).includes(String(p));
      verify(passed, "toMatch", p instanceof RegExp ? String(p) : p);
    },
    toBeGreaterThan: (e) => verify(actual > e, "toBeGreaterThan", e),
    toBeGreaterThanOrEqual: (e) => verify(actual >= e, "toBeGreaterThanOrEqual", e),
    toBeLessThan: (e) => verify(actual < e, "toBeLessThan", e),
    toBeLessThanOrEqual: (e) => verify(actual <= e, "toBeLessThanOrEqual", e),
    toBeTruthy: () => verify(!!actual, "toBeTruthy", undefined, false),
    toBeFalsy: () => verify(!actual, "toBeFalsy", undefined, false),
    toBeDefined: () => verify(actual !== undefined, "toBeDefined", undefined, false),
    toBeUndefined: () => verify(actual === undefined, "toBeUndefined", undefined, false),
    toBeNull: () => verify(actual === null, "toBeNull", undefined, false),
    toContain: (e) => {
      let passed;
      if (actual instanceof Uint8Array) {
        const needle = bytes(e);
        passed = hex(actual, "").match(/../g)?.join(" ").includes(hex(needle)) ?? needle.length === 0;
      } else passed = actual?.includes?.(e) ?? false;
      verify(passed, "toContain", e);
    },
    toHaveLength: (n) => verify(actual?.length === n, "toHaveLength", n, true, true),
    // `actual` is a function: it throws, with a message holding `e` (text) or matching it.
    toThrow: (e) => {
      if (typeof actual !== "function") throw new TypeError("toThrow: expect(() => ...) takes a function");
      let thrown;
      try {
        actual();
      } catch (err) {
        thrown = err ?? new Error(String(err));
      }
      const message = thrown === undefined ? undefined : String(thrown?.message ?? thrown);
      let passed = thrown !== undefined;
      if (passed && e instanceof RegExp) passed = e.test(message);
      else if (passed && e !== undefined) passed = message.includes(String(e));
      const got = thrown === undefined ? "nothing thrown" : message;
      const ok = negated ? !passed : passed;
      const name = negated ? "not.toThrow" : "toThrow";
      const exp = e === undefined ? "" : ` ${e instanceof RegExp ? String(e) : format(e, 1)}`;
      const at = where();
      native.check(ok, `${name}${exp}${ok ? "" : `, received ${format(got, 1)}`}${at ? ` (${at})` : ""}`);
      if (!ok && !soft) throw new ExpectationError(`expected ${name}${exp}, received ${format(got, 1)}${at ? ` (${at})` : ""}`);
    },
  };
  if (!negated) Object.defineProperty(m, "not", { get: () => matchers(actual, soft, true) });
  return m;
}

/** A check, in the style of Jest: expect(x).toBe(1). A failure stops the run. */
export function expect(actual) {
  return matchers(actual, false, false);
}

/** A check that counts a failure and goes on: expect.soft(x).toBe(1). */
expect.soft = (actual) => matchers(actual, true, false);

// ---------------------------------------------------------------- text

/** A value as messages show it: bytes in hex, objects in JSON. */
export function format(v, depth = 0) {
  if (v instanceof Uint8Array) return depth ? `<${hex(v)}>` : hex(v);
  if (typeof v === "string") return depth ? JSON.stringify(v) : v;
  if (typeof v === "bigint") return `${v}n`;
  if (v === undefined) return "undefined";
  if (typeof v === "function") return `[function ${v.name || "anonymous"}]`;
  if (v instanceof Error) {
    const head = `${v.name}: ${v.message}`;
    return depth || !v.stack ? head : `${head}\n${v.stack.trimEnd()}`;
  }
  if (v instanceof RegExp) return String(v);
  if (v && typeof v === "object") {
    if (depth > 4) return "{…}";
    if (Array.isArray(v)) return `[${v.map((x) => format(x, depth + 1)).join(", ")}]`;
    const entries = Object.entries(v).map(([k, x]) => `${k}: ${format(x, depth + 1)}`);
    return entries.length ? `{ ${entries.join(", ")} }` : "{}";
  }
  return String(v);
}
