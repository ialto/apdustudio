// @ts-check
// A registered decoder for the demo card: add it under Decoders in the window, or with
// --decoder in a terminal. It decodes every exchange, those typed by hand too: the records of
// SFI 2 and the transaction counter, by the demo card's tags.
import { tlv } from "apdustudio/decode";
import { DEMO_TAGS } from "./tags.js";
import { RECORDS } from "./card.js";

/**
 * @param {import("apdustudio/decode").Exchange} exchange
 * @param {import("apdustudio/decode").Context} context
 * @returns {import("apdustudio/decode").Decoded}
 */
export function decode(exchange, context) {
  if (exchange.target !== "card" || exchange.sw !== 0x9000 || !exchange.data.length) return null;
  const ins = exchange.command[1];
  // READ RECORD of the records' file (the context says which file the command reads), or GET
  // DATA (its answer comes whole, after GET RESPONSE).
  const ours = (ins === 0xb2 && context.sfi === RECORDS) || (ins === 0xca && exchange.command[0] === 0x80);
  if (!ours) return null;
  return tlv(exchange.data, DEMO_TAGS);
}
