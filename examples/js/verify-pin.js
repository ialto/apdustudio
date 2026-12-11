// @ts-check
// Asks for a PIN and presents it, stopping before the card blocks it: run it with
//   apdustudio-cli run examples/js/verify-pin.js --demo --param pin=31323335
// The demo card refuses every PIN, with two tries left (63C2).
import { reader, apdu, step } from "apdustudio";
import { prompt, confirm } from "apdustudio/ui";

export const meta = {
  description: "Presents a PIN, and tells the tries left",
  api: 1,
};

export default function () {
  const card = reader();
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
  if (r.check("63 C?")) {
    const left = (r.sw2 ?? 0) & 0x0f;
    console.warn(`Wrong PIN: ${left} tr${left === 1 ? "y" : "ies"} left.`);
    if (left <= 1 && !confirm("One try left: go on?", { name: "goOn", default: false })) return;
  } else {
    r.expect("90 00");
  }
}
