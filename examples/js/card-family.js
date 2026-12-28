// @ts-check
// Says what kind of contactless card is on a phone, from what the phone told of it as it found
// it (reader().contactless): nothing is sent to the card. Run it on the demo's phones with
//   apdustudio-cli run examples/js/card-family.js --demo --reader 2
// (--reader 3: the second, holding a storage card). A PC/SC reader tells nothing beyond the ATR:
// the script says so, and passes.
import { reader, hex } from "apdustudio";
import * as decode from "apdustudio/decode";
import { show } from "apdustudio/ui";

export const meta = {
  description: "Says what kind of contactless card is on a phone",
  api: 1,
};

export default function () {
  const card = reader();
  const c = card.contactless;
  if (c === null) {
    console.log(`${card.name} gives the card's ATR only, ${hex(card.atr)}: a phone's reader tells more of a contactless card.`);
    return;
  }
  console.log(`${card.name}: ${family(c)}, ${c.storage ? "a storage card" : "a card that takes APDUs"}`);
  if (c.storageClasses.length) console.log(`Android offers it the classes ${c.storageClasses.join(", ")}`);
  const tree = decode.contactless(c);
  show(tree, { title: "What the phone told of the card", bytes: tree.value });
}

/**
 * The family of standards the card's technology follows.
 * @param {import("apdustudio").Contactless} c
 */
function family(c) {
  switch (c.tech) {
    case "NFC-A": {
      // ISO/IEC 14443-3: the UID has 4, 7 or 10 bytes, single, double or triple size.
      const size = { 4: "single", 7: "double", 10: "triple" }[c.uid.length] ?? "unusual";
      return `ISO/IEC 14443 type A, with a UID of ${size} size`;
    }
    case "NFC-B":
      return "ISO/IEC 14443 type B";
    case "NFC-F":
      return "NFC-F, the FeliCa family (JIS X 6319-4)";
    case "NFC-V":
      return "ISO/IEC 15693, a vicinity card";
  }
}
