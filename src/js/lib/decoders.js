// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// ApduStudio's own: runs a registered decoder on an exchange, keeps each decoder's state for
// each reader, and checks what it returns. See "Registered decoders" in docs/js-api.md.

import { checkTree } from "apdustudio";

const states = new Map();

function key(reader, index) {
  return `${reader}\u0000${index}`;
}

/** A card connected in `reader`: its decoders' states start again. */
export function reset(reader) {
  for (const k of [...states.keys()]) if (k.startsWith(`${reader}\u0000`)) states.delete(k);
}

/**
 * Runs decoder `index` on an exchange. Returns null, or { command, answer }: the trees in
 * ApduStudio's form, the command's positions in the command, the answer's in its data.
 */
export function run(index, decode, target, command, answer, context) {
  const n = answer.length;
  const card = target === "card";
  const data = card ? answer.slice(0, Math.max(0, n - 2)) : answer.slice();
  const exchange = {
    target,
    command,
    answer,
    data,
    sw: card && n >= 2 ? (answer[n - 2] << 8) | answer[n - 1] : undefined,
  };
  const k = key(context.reader, index);
  if (!states.has(k)) states.set(k, {});
  const out = decode(exchange, { ...context, state: states.get(k) });
  if (out === null || out === undefined) return null;
  if (typeof out !== "object" || Array.isArray(out)) {
    throw new TypeError("decode returns a field ({ name, ... }), { command, answer } or null");
  }
  if (typeof out.name === "string") return { command: null, answer: checkTree(out, data) };
  if (!("command" in out) && !("answer" in out)) {
    throw new TypeError("decode returns a field ({ name, ... }), { command, answer } or null");
  }
  return {
    command: out.command ? checkTree(out.command, command) : null,
    answer: out.answer ? checkTree(out.answer, data) : null,
  };
}
