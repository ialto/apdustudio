// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The console global: its messages go to the exchanges and the report, bytes in hex.

import * as native from "apdustudio:native";
import { format } from "apdustudio";

function writer(level) {
  return (...args) => native.note(level, args.map((a) => format(a)).join(" "));
}

globalThis.console = Object.freeze({
  log: writer("log"),
  debug: writer("log"),
  info: writer("info"),
  warn: writer("warn"),
  error: writer("error"),
});
