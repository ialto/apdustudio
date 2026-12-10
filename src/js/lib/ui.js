// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio/ui" module: questions during the run and its progress. The script says what
// to ask; the window opens a dialog, the terminal asks a question, and a run without a
// terminal takes the answer from --param NAME=VALUE. See docs/js-api.md.

import * as native from "apdustudio:native";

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
