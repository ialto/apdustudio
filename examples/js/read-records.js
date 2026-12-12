// @ts-check
// Reads the records of a file until the card says there are no more: run it with
//   apdustudio-cli run examples/js/read-records.js --demo
// Probing: { expect: "*" } takes any answer, so the card's "record not found" (6A 83), which
// ends the loop, doesn't fail the run. The script reads the status word itself.
import { reader, apdu, step, hex } from "apdustudio";

export const meta = {
  description: "Reads a file's records until there are no more",
  api: 1,
};

export const params = {
  sfi: { label: "Short file identifier (SFI)", type: "number", min: 1, max: 30, default: 2 },
};

/** @param {{ sfi: number }} params */
export default function ({ sfi }) {
  const card = reader();
  for (let record = 1; record <= 255; record++) {
    step(`Read record ${record} of SFI ${sfi}`);
    // READ RECORD (B2): P1 the record's number, P2 the SFI and 4 ("P1 is a record number").
    const r = card.send(apdu(0x00, 0xb2, record, (sfi << 3) | 4, null, 256), { expect: "*" });
    if (r.sw === 0x6a83) {
      console.info(`SFI ${sfi} holds ${record - 1} record(s)`);
      return;
    }
    if (!r.ok) {
      console.warn(`The card said ${hex(r.bytes.slice(-2))}: stopped at record ${record}`);
      return;
    }
    console.log(`Record ${record}:`, hex(r.data));
  }
}
