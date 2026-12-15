// @ts-check
// Authenticates the card with a SAM in a second reader: the card's challenge goes to the SAM,
// whose cryptogram goes back to the card. Run it with
//   apdustudio-cli run examples/js/card-and-sam.js --demo --reader sam=SAM
// In the window, Run asks which reader the SAM is in. The demo's SAM and card answer made-up
// values: no cryptography happens here.
import { reader, apdu, step, hex } from "apdustudio";

export const meta = {
  description: "Authenticates the card with a SAM",
  api: 1,
  readers: ["card", "sam"],
};

export default function () {
  const card = reader("card");
  const sam = reader("sam");
  console.log("SAM in", sam.name, "ATR", hex(sam.atr));

  step("Get the card's challenge");
  const challenge = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;

  step("Have the SAM compute the cryptogram");
  const cryptogram = sam.send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00").data;

  step("Authenticate to the card");
  card.send(apdu(0x00, 0x82, 0x00, 0x00, cryptogram)).expect("90 00");
}
