// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio/fs" module: files. A relative path is taken from the script's folder. A
// script reads in its folder, the library folders and the output folder, and writes in the
// output folder; elsewhere, --allow-read and --allow-write (or the user, in the window) allow
// it. Each access is noted in the exchanges. See docs/js-api.md.

import * as native from "apdustudio:native";
import { bytes, hex } from "apdustudio";

/** A file's bytes. */
export function readFile(path) {
  return native.readFile(String(path));
}

/** A text file's text (UTF-8). */
export function readText(path) {
  return native.readText(String(path));
}

/** A JSON file's value. */
export function readJson(path) {
  const p = String(path);
  const text = native.readText(p);
  try {
    return JSON.parse(text);
  } catch (e) {
    throw new SyntaxError(`${p} isn't JSON: ${e.message}`);
  }
}

/** Writes bytes; returns the file's full path. */
export function writeFile(path, data) {
  return native.writeFile(String(path), bytes(data), false);
}

/** Writes text (UTF-8); returns the file's full path. */
export function writeText(path, text) {
  return native.writeText(String(path), String(text), false);
}

/** Adds text at the end of a file; returns the file's full path. */
export function appendText(path, text) {
  return native.writeText(String(path), String(text), true);
}

// Bytes in JSON: their hex text. BigInts: their digits.
function replacer(_key, value) {
  if (value instanceof Uint8Array) return hex(value);
  if (typeof value === "bigint") return value.toString();
  return value;
}

/** Writes a value as JSON (bytes as hex text), indented by 2; returns the file's full path. */
export function writeJson(path, value, indent = 2) {
  return native.writeText(String(path), `${JSON.stringify(value, replacer, indent)}\n`, false);
}

/** Whether the path exists. */
export function exists(path) {
  return native.exists(String(path));
}

/** A folder's entries: [{ name, dir, size }], sorted by name. */
export function list(path = ".") {
  return native.list(String(path));
}

/** Removes a file, or a folder and what it holds. */
export function remove(path) {
  native.remove(String(path));
}

/** Creates a folder, and those above it. */
export function makeDir(path) {
  native.makeDir(String(path));
}

/** A path in the output folder (`--out`, by default `out/` beside the script). */
export function output(name) {
  return native.output(name === undefined ? undefined : String(name));
}

/** A path as the script's file functions read it: full, from the script's folder. */
export function resolve(path) {
  return native.resolve(String(path));
}
