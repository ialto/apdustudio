// @ts-check
// Uses a library, examples/js/lib/demo, imported as "demo/card.js": run it with
//   apdustudio-cli run examples/js/use-library.js --demo --lib examples/js/lib
// In the window, add examples/js/lib under Library folders first. With the library's decoder
// (--decoder examples/js/lib/demo/decoder.js, or Decoders in the window), the records are
// decoded by its tags wherever they come from: typed by hand too.
import { reader, expect, toText } from "apdustudio";
import { selectApplication, readRecords, transactionCounter } from "demo/card.js";

export const meta = {
  description: "Reads the demo card's records and counter through a library",
  api: 1,
};

export default function () {
  const card = reader();
  selectApplication(card);
  const labels = readRecords(card).map((r) => toText(r["Record template"]["Record label"]));
  expect(labels).toEqual(["Record 1", "Record 2"]);
  const counter = transactionCounter(card);
  expect(counter).toBe(42);
  console.log(`Records: ${labels.join(", ")}; transaction counter: ${counter}`);
}
