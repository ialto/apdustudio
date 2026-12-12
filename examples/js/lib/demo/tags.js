// @ts-check
// The demo card's tags, as a library names its sector's: a dictionary for tlv() (see
// "Tag dictionaries" in docs/js-api.md). ISO/IEC 7816-4 names the others.
import { toNumber, toText } from "apdustudio";

/** @type {import("apdustudio/decode").TlvOptions} */
export const DEMO_TAGS = {
  tags: {
    "E1": "Record template",
    "E1/50": { name: "Record label", meaning: (v) => `"${toText(v)}"` },
    "DF20": {
      name: "Counter",
      meaning: (v) => String(toNumber(v)),
    },
  },
  reference: "ApduStudio's demo card",
};
