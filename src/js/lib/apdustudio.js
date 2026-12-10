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
  if (!/^[0-9A-Fa-f]*$/.test(t)) throw new TypeError(`not hexadecimal: "${s}"`);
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
  constructor(number, target, command, reply, took) {
    /** Its number in the run (the report's [n]). */
    this.number = number;
    this.command = command;
    /** The whole answer, status word included. */
    this.bytes = reply;
    /** How long it took, in milliseconds. */
    this.took = took;
    this.target = target;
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

const OPTIONS = ["step", "expect", "followUp"];

function sendTo(target, command, options = {}) {
  for (const k of Object.keys(options)) {
    if (!OPTIONS.includes(k)) throw new TypeError(`send: unknown option "${k}" (this version knows ${OPTIONS.join(", ")})`);
  }
  if (options.step !== undefined) step(options.step);
  const cmd = bytes(command);
  const expected = options.expect === undefined ? null : String(options.expect);
  const followUp = options.followUp === undefined ? null : Boolean(options.followUp);
  const r = native.send(target, cmd, expected, followUp);
  if (r.error !== undefined) throw new ExchangeError(`[${r.number}] no answer: ${r.error}`);
  const response = new Response(r.number, target, cmd, r.reply, r.took);
  if (r.mismatch) throw new ExpectationError(`[${r.number}] expected ${expected}: ${r.mismatch}`);
  return response;
}

class Reader {
  /** Sends a command to the card; options: step, expect. */
  send(command, options) {
    return sendTo("card", command, options);
  }

  /** Sends a CCID escape command to the reader. */
  control(command, options) {
    return sendTo("reader", command, options);
  }

  /** The card's ATR. */
  get atr() {
    return native.reader().atr;
  }

  /** The reader's name. */
  get name() {
    return native.reader().name;
  }
}

const connected = new Reader();

/** The connected card. */
export function reader(alias) {
  if (alias !== undefined) throw new TypeError("this version has one reader: reader() is the connected card");
  return connected;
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
