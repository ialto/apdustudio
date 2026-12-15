// @ts-check
// Gets a challenge from the card and computes MACs over it with a test key: run it with
//   apdustudio-cli run examples/js/challenge-mac.js --demo
// A test key only: ApduStudio is for test cards, and shows the key in clear.
import { reader, apdu, step, expect, hex, bytes } from "apdustudio";
import { cmac, mac, pad, tdes, aes } from "apdustudio/crypto";

export const meta = {
  description: "Computes MACs over a card's challenge",
  api: 1,
};

export const params = {
  key: { label: "Test key (16 bytes)", type: "hex", bytes: 16, default: "00112233445566778899AABBCCDDEEFF" },
};

/** @param {{ key: Uint8Array }} params */
export default function ({ key }) {
  const card = reader();
  step("Get a challenge");
  const challenge = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  expect(challenge).toHaveLength(8);

  console.log("AES-CMAC", hex(cmac.aes(key, challenge)));
  console.log("TDES-CMAC", hex(cmac.tdes(key, challenge)));
  console.log("Retail MAC", hex(mac.alg3(key, pad.iso9797m2(challenge))));

  // The card would encrypt the challenge; here the host checks its own round trip.
  const encrypted = tdes.cbc.encrypt(key, challenge);
  expect(tdes.cbc.decrypt(key, encrypted)).toEqual(challenge);
  const block = pad.iso9797m2(challenge, 16);
  expect(aes.ecb.decrypt(key, aes.ecb.encrypt(key, block))).toEqual(block);
  console.log("Encrypted", hex(encrypted), "from", hex(bytes(challenge)));
}
