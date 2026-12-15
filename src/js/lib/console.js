// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The console global: its messages go to the exchanges and the report, bytes in hex. And
// TextEncoder and TextDecoder, UTF-8 only, as the web has them: code written for the web, and
// agents, reach for them before fromText and toText.

import * as native from "apdustudio:native";
import { format, fromText, toText } from "apdustudio";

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

const UTF8 = ["utf-8", "utf8", "unicode-1-1-utf-8"];

globalThis.TextEncoder = class TextEncoder {
  get encoding() {
    return "utf-8";
  }
  encode(text = "") {
    return fromText(String(text));
  }
};

globalThis.TextDecoder = class TextDecoder {
  constructor(label = "utf-8") {
    if (!UTF8.includes(String(label).trim().toLowerCase())) {
      throw new RangeError(`TextDecoder reads UTF-8 only, not ${label}: decode other encodings byte by byte`);
    }
  }
  get encoding() {
    return "utf-8";
  }
  decode(b = new Uint8Array(0)) {
    return toText(ArrayBuffer.isView(b) ? new Uint8Array(b.buffer, b.byteOffset, b.byteLength) : b);
  }
};
