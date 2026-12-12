// @ts-check
// Asks for a PIN and presents it, only when the card says it has two tries left or more: a
// wrong PIN then never blocks it, even run again (Iterations). Run it with
//   apdustudio-cli run examples/js/verify-pin.js --demo --param pin=31323335
// The demo card refuses every PIN, with two tries left (63C2), and never counts down.
import { reader, apdu, step, hex } from "apdustudio";
import { prompt } from "apdustudio/ui";

export const meta = {
  description: "Presents a PIN, and tells the tries left",
  api: 1,
};

/** The tries left in a 63Cx answer, or null. @param {import("apdustudio").Response} r */
function triesLeft(r) {
  return r.check("63 C?") ? (r.sw2 ?? 0) & 0x0f : null;
}

export default function () {
  const card = reader();
  // VERIFY without a PIN asks for the tries left (ISO/IEC 7816-4): nothing is presented.
  step("Ask for the tries left");
  const before = card.send(apdu(0x00, 0x20, 0x00, 0x80), { expect: "*" });
  if (before.sw === 0x9000) {
    console.info("The PIN is already verified.");
    return;
  }
  const left = triesLeft(before);
  if (left === null) {
    throw new Error(`The card doesn't say how many tries are left (${hex(before.bytes.slice(-2))}): no PIN presented.`);
  }
  if (left < 2) {
    throw new Error(`${left} tr${left === 1 ? "y" : "ies"} left: no PIN presented, so that a wrong one can't block the card.`);
  }
  // A question during the run: the window opens a dialog, a terminal asks, and
  // --param pin=... answers it elsewhere.
  const pin = prompt("PIN", { name: "pin", type: "hex", bytes: 4 });
  step("Verify the PIN");
  const r = card.send(apdu(0x00, 0x20, 0x00, 0x80, pin));
  if (r.sw === 0x9000) {
    console.info("The PIN is right.");
    return;
  }
  // 63Cx: wrong, x tries left. The command counts as passed: it answered as a card should.
  const after = triesLeft(r);
  if (after === null) r.expect("90 00");
  else console.warn(`Wrong PIN: ${after} tr${after === 1 ? "y" : "ies"} left.`);
}
