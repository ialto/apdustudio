// @ts-check
// Selects an application, reads its FCI and saves what it found: run it with
//   apdustudio-cli run examples/js/read-application.js --demo
// The demo card (--demo) answers these commands; ISO/IEC 7816-4 only, so any card may.
import { reader, apdu, step, expect, hex, tlv } from "apdustudio";
import { writeJson, output } from "apdustudio/fs";

export const meta = {
  description: "Selects an application and saves its FCI",
  api: 1,
};

export const params = {
  aid: { label: "Application identifier (AID)", type: "hex", minBytes: 5, maxBytes: 16, default: "A0 00 00 00 04 10 10" },
};

/** @param {{ aid: Uint8Array }} params */
export default function ({ aid }) {
  const card = reader();
  console.info("Card", hex(card.atr));

  step("Select the master file");
  card.send(apdu(0x00, 0xA4, 0x00, 0x00, "3F 00")).expect("90 00");

  step("Select the application");
  const r = card.send(apdu(0x00, 0xA4, 0x04, 0x00, aid)).expect("90 00");

  // The FCI template (6F) holds the DF name (84) and the proprietary template (A5).
  const fci = tlv.find(r.data, 0x6f);
  expect(fci).toBeDefined();
  const name = tlv.find(r.data, 0x84);
  expect(name?.value).toEqual(aid);
  const label = tlv.find(r.data, 0x50);
  console.log("Label", label ? String.fromCharCode(...label.value) : "(none)");

  const file = writeJson(output("application.json"), {
    aid,
    fci: r.data,
    label: label && String.fromCharCode(...label.value),
  });
  console.log("Saved in", file);
}
