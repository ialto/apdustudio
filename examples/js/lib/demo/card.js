// @ts-check
// The demo card's commands (--demo), as a library gives them to its scripts. Scripts import it
// as "demo/card.js" once examples/js/lib is a library folder: --lib examples/js/lib in a
// terminal, Library folders in the window (the Script panel, or Decoders).
import { apdu, hex, toNumber } from "apdustudio";
import { tlv } from "apdustudio/decode";
import { DEMO_TAGS } from "./tags.js";

/** @typedef {import("apdustudio").Reader} Reader */

/** The demo application's name (AID). */
export const AID = "A0 00 00 00 04 10 10";

/** The file of records, by its short identifier (SFI). */
export const RECORDS = 2;

/** SELECT the demo application by its name: the answer holds its FCI. @param {Reader} card */
export function selectApplication(card) {
  return card.send(apdu(0x00, 0xa4, 0x04, 0x00, AID), {
    step: "Select the demo application",
    expect: "90 00",
  });
}

/**
 * READ RECORD of every record of a file, until the card has no more (6A 83): their values, by
 * the demo card's tags.
 * @param {Reader} card
 * @param {number} sfi
 */
export function readRecords(card, sfi = RECORDS) {
  const records = [];
  for (let n = 1; n <= 255; n++) {
    // P2: the SFI, and 4 for "P1 is a record number". Any answer: 6A 83 ends the file.
    const r = card.send(apdu(0x00, 0xb2, n, (sfi << 3) | 4, null, 256), {
      step: `Read record ${n} of SFI ${sfi}`,
      expect: "*",
      decode: (data) => tlv(data, DEMO_TAGS),
    });
    if (r.sw === 0x6a83) break;
    if (r.sw !== 0x9000) throw new Error(`record ${n}: the card said ${hex(r.bytes.slice(-2))}`);
    records.push(r.values ?? {});
  }
  return records;
}

/**
 * GET DATA of the application transaction counter (9F36): the card says 61 05, and GET
 * RESPONSE brings it.
 * @param {Reader} card
 */
export function transactionCounter(card) {
  const r = card.send(apdu(0x80, 0xca, 0x9f, 0x36, null, 0), {
    step: "Get the transaction counter",
    expect: "90 00",
    followUp: true,
    decode: (data) => tlv(data, DEMO_TAGS),
  });
  return toNumber(r.values?.["Application transaction counter"]);
}
