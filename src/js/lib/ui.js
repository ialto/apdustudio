// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio/ui" module: questions during the run, its progress and the values it shows.
// The script says what to ask; the window opens a dialog, the terminal asks a question, and a
// run without a terminal takes the answer from --param NAME=VALUE. See docs/js-api.md.

import * as native from "apdustudio:native";
import { bytes, checkTree, format, hex } from "apdustudio";

function ask(label, options, extra) {
  if (typeof label !== "string") throw new TypeError("a question's first argument is its label, as text");
  const spec = { ...(options ?? {}), ...extra, label };
  return native.ask(spec.name ?? label, spec);
}

/**
 * Asks for a value: prompt("PIN", { type: "hex", bytes: 4 }). Options: name (for --param),
 * type (text, hex, number, file), default, and the type's limits: bytes, minBytes, maxBytes,
 * min, max.
 */
export function prompt(label, options) {
  return ask(label, options, {});
}

/** Asks yes or no: confirm("Erase the file?"). Options: name, default. */
export function confirm(label, options) {
  return ask(label, options, { type: "boolean" });
}

/** Asks for one of `choices` (texts), and returns it: choose("Application", ["A", "B"]). */
export function choose(label, choices, options) {
  if (!Array.isArray(choices) || choices.length === 0) throw new TypeError("choose(label, choices): choices is a list of texts");
  return ask(label, options, { type: "choice", choices: choices.map(String) });
}

/** Says how far the script is: progress(3, 10, "Reading the records"). */
export function progress(done, total, text) {
  native.progress(Number(done), Number(total), text === undefined ? undefined : String(text));
}

/**
 * Asks several values at once, in one dialog: form("Holder", { name: { label: "Name" },
 * pin: { type: "hex", bytes: 4 } }) returns { name, pin }. Each field is described as a
 * parameter is; a run without a terminal takes them from --param NAME=VALUE.
 */
export function form(title, fields) {
  if (typeof title !== "string") throw new TypeError("form(title, fields): title is text");
  if (!fields || typeof fields !== "object" || Array.isArray(fields)) {
    throw new TypeError("form(title, fields): fields is an object, by name: { pin: { type: \"hex\" } }");
  }
  return native.form(title, fields);
}

// A table's cell as text: bytes in hex, other values as messages show them.
function cell(v) {
  if (v === undefined || v === null) return "";
  if (v instanceof Uint8Array) return hex(v);
  if (typeof v === "string") return v;
  return format(v, 1);
}

function isField(v) {
  return v && typeof v === "object" && !Array.isArray(v) && typeof v.name === "string" &&
    ("children" in v || "bytes" in v || "bits" in v || "value" in v || "meaning" in v);
}

/**
 * Shows a value: bytes as a hex dump, a decoded tree (a field) with its bytes when given,
 * a list of objects as a table, another object as its names and values, the rest as text.
 * In the window it is an entry of the exchanges, shown in the detail.
 * show(r.decoded, { title: "Environment", bytes: r.data })
 */
export function show(value, options) {
  const o = typeof options === "string" ? { title: options } : (options ?? {});
  const title = o.title === undefined ? "" : String(o.title);
  let spec;
  if (value instanceof Uint8Array) spec = { kind: "bytes", bytes: value };
  else if (isField(value)) {
    const source = o.bytes === undefined ? new Uint8Array(0) : bytes(o.bytes);
    // Without its bytes, a tree's positions can't be checked against them.
    const tree = checkTree(value, o.bytes === undefined ? { length: Infinity } : source);
    spec = { kind: "tree", tree, bytes: source };
  } else if (Array.isArray(value) && value.length && value.every((r) => r && typeof r === "object" && !Array.isArray(r) && !(r instanceof Uint8Array))) {
    const columns = [];
    for (const r of value) for (const k of Object.keys(r)) if (!columns.includes(k)) columns.push(k);
    spec = { kind: "table", columns, rows: value.map((r) => columns.map((k) => cell(r[k]))) };
  } else if (value && typeof value === "object" && !Array.isArray(value) && !(value instanceof Error)) {
    spec = { kind: "table", columns: ["Name", "Value"], rows: Object.entries(value).map(([k, v]) => [k, cell(v)]) };
  } else {
    spec = { kind: "text", text: typeof value === "string" ? value : format(value) };
  }
  native.show(title, spec);
}
