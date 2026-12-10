// ApduStudio's JavaScript API, API version 1 (ApduStudio 1.2.0).
// `apdustudio-cli init` writes this file with a jsconfig.json, so an editor such as VS Code
// completes and checks scripts (add `// @ts-check` at the top of a script).
// Reference: https://github.com/ialto/apdustudio/blob/main/docs/js-api.md

/** Bytes are Uint8Arrays. Wherever bytes are taken, hex text ("00 A4"), numbers and arrays are taken too. */
type BytesLike = Uint8Array | string | number | ArrayLike<number> | ArrayBuffer | BytesLike[];

/** A script's own description: `export const meta = { description, api }`. */
interface ScriptMeta {
  description?: string;
  /** The API version the script is written for: a newer one than ApduStudio's is refused. */
  api?: number;
}

/** A parameter of a script (`export const params`) or a question (`prompt`): its type and limits. */
interface FieldSpec {
  /** Shown in the form; by default, the parameter's name. */
  label?: string;
  /** text (default), hex (bytes), number, boolean, choice or file (a path the script may read). */
  type?: "text" | "hex" | "number" | "boolean" | "choice" | "file";
  /** The value without an answer. */
  default?: string | number | boolean | Uint8Array;
  /** hex: exactly this many bytes. */
  bytes?: number;
  /** hex: at least this many bytes. */
  minBytes?: number;
  /** hex: at most this many bytes. */
  maxBytes?: number;
  /** number: the smallest value. */
  min?: number;
  /** number: the largest value. */
  max?: number;
  /** choice: the labels to choose from. */
  choices?: string[];
}

declare module "apdustudio" {
  /** ApduStudio's version, such as "1.2.0". */
  export const version: string;
  /** The API version: 1. */
  export const api: number;

  // ---------------------------------------------------------------- bytes

  /** Bytes from hex text (spaces ignored), numbers (0 to 255), arrays and bytes, joined: bytes("00 A4 04 00", aid.length, aid). */
  export function bytes(...parts: BytesLike[]): Uint8Array;
  /** Bytes joined. */
  export function concat(...parts: BytesLike[]): Uint8Array;
  /** Bytes as hex: "00 A4 04 00"; `separator` between bytes, a space by default. */
  export function hex(b: BytesLike, separator?: string): string;
  /** `a` XOR `b`, of the same length. */
  export function xor(a: BytesLike, b: BytesLike): Uint8Array;
  /** Whether `a` and `b` hold the same bytes. */
  export function equal(a: BytesLike, b: BytesLike): boolean;
  /** `n` zero bytes. */
  export function zeros(n: number): Uint8Array;
  /** Bytes read as an unsigned number (6 bytes at most), big-endian unless `littleEndian`. */
  export function toNumber(b: BytesLike, littleEndian?: boolean): number;
  /** Bytes read as an unsigned BigInt, big-endian unless `littleEndian`. */
  export function toBigInt(b: BytesLike, littleEndian?: boolean): bigint;
  /** `n` as `length` bytes, big-endian unless `littleEndian`. */
  export function fromNumber(n: number | bigint, length: number, littleEndian?: boolean): Uint8Array;
  /** Bytes in base64. */
  export function toBase64(b: BytesLike): string;
  /** Bytes from base64 (spaces and line breaks ignored, as in PEM). */
  export function fromBase64(s: string): Uint8Array;
  /** A value as messages show it: bytes in hex, objects in JSON-like text. */
  export function format(v: unknown): string;

  /** A BER-TLV object. */
  export interface Tlv {
    /** The tag as a number: 0x84, 0x9F38. */
    tag: number;
    tagBytes: Uint8Array;
    length: number;
    value: Uint8Array;
    /** The objects inside a constructed one. */
    children?: Tlv[];
  }

  /** BER-TLV (and DER). */
  export const tlv: {
    /** The objects of `b`; padding (00, FF) between them is skipped. */
    parse(b: BytesLike): Tlv[];
    /** The first object with `tag` (a number or its bytes), at any depth. */
    find(b: BytesLike | Tlv[], tag: number | BytesLike): Tlv | undefined;
    /** An object: `tag` and its value, bytes or objects built before. */
    build(tag: number | BytesLike, ...value: BytesLike[]): Uint8Array;
  };

  // ---------------------------------------------------------------- the card

  /** A command: CLA, INS, P1, P2, then data (or null) and Le; short or extended as the lengths need. */
  export function apdu(cla: number, ins: number, p1: number, p2: number, data?: BytesLike | null, le?: number | null): Uint8Array;

  export interface SendOptions {
    /** Describes the command, as step() does. */
    step?: string;
    /** Its expected answer, as `.expect()`: a mismatch fails the command and stops the run. */
    expect?: string;
    /** Send GET RESPONSE after 61xx and the command again after 6Cxx; by default, the window's box (--follow-up in a terminal). */
    followUp?: boolean;
  }

  /** An answer. */
  export class Response {
    /** Its number in this iteration, as the report's [n]. */
    readonly number: number;
    readonly command: Uint8Array;
    /** The whole answer, status word included. */
    readonly bytes: Uint8Array;
    /** How long it took, in milliseconds. */
    readonly took: number;
    /** The data, without the status word (a reader's whole answer). */
    readonly data: Uint8Array;
    /** The status word, such as 0x9000 (undefined for a reader's answer). */
    readonly sw: number | undefined;
    readonly sw1: number | undefined;
    readonly sw2: number | undefined;
    /** The status word is in ISO/IEC 7816-4's normal processing category (9000, 61xx). */
    readonly ok: boolean;
    /**
     * Its expected answer: a mismatch fails the command and stops the run (ExpectationError).
     * 2 bytes ("90 00", "63 C?") are the status word; longer patterns the whole answer, as in
     * .apdu scripts ("?" any hex digit, a final "*" ends the comparison). Returns this answer.
     */
    expect(pattern: string): this;
    /** Its expected answer: a mismatch fails the command, and the run goes on. Returns whether it matched. */
    check(pattern: string): boolean;
  }

  /** The connected card. */
  export interface Reader {
    /** Sends a command to the card. Throws ExchangeError when there is no answer. */
    send(command: BytesLike, options?: SendOptions): Response;
    /** Sends a CCID escape command to the reader. */
    control(command: BytesLike, options?: SendOptions): Response;
    /** The card's ATR. */
    readonly atr: Uint8Array;
    /** The reader's name. */
    readonly name: string;
  }

  /** The connected card (this version has one reader). */
  export function reader(): Reader;
  /** Describes the next command, in the report and the exchanges. */
  export function step(text: string): void;
  /** Waits `ms` milliseconds (Stop ends the wait). */
  export function sleep(ms: number): void;
  /** Where the script is: "read.js:12:5". */
  export function where(): string;

  /** A check failed: the run stops there and counts it. */
  export class ExpectationError extends Error {}
  /** A command got no answer: the run stops there. */
  export class ExchangeError extends Error {}

  // ---------------------------------------------------------------- checks

  export interface Matchers {
    /** Object.is. */
    toBe(expected: unknown): void;
    /** Deep equality; bytes compared byte by byte. */
    toEqual(expected: unknown): void;
    /** A RegExp, a text the value holds, or for bytes an expected answer's pattern ("6F ?? 84 *"). */
    toMatch(pattern: RegExp | string): void;
    toBeGreaterThan(n: number | bigint): void;
    toBeGreaterThanOrEqual(n: number | bigint): void;
    toBeLessThan(n: number | bigint): void;
    toBeLessThanOrEqual(n: number | bigint): void;
    toBeTruthy(): void;
    toBeFalsy(): void;
    toBeDefined(): void;
    toBeUndefined(): void;
    toBeNull(): void;
    /** An item of an array, a part of a text, or bytes within bytes. */
    toContain(item: unknown): void;
    toHaveLength(n: number): void;
    /** The opposite check. */
    readonly not: Matchers;
  }

  /** A check, as Jest's: expect(r.sw).toBe(0x9000). A failure stops the run. */
  export const expect: ((actual: unknown) => Matchers) & {
    /** A check that counts a failure and goes on. */
    soft(actual: unknown): Matchers;
  };
}

declare module "apdustudio/crypto" {
  /** `n` random bytes, from the system's generator. */
  export function random(n: number): Uint8Array;

  interface Mode {
    /** ECB: (key, data). CBC: (key, iv, data), or (key, data) with a zero IV. The data is whole blocks: pad it first. */
    encrypt(key: BytesLike, ivOrData: BytesLike, data?: BytesLike): Uint8Array;
    decrypt(key: BytesLike, ivOrData: BytesLike, data?: BytesLike): Uint8Array;
  }
  interface BlockCipher {
    ecb: Mode;
    cbc: Mode;
  }
  /** DES: 8-byte keys. */
  export const des: BlockCipher;
  /** TDES (EDE): 16-byte (two keys) or 24-byte (three keys) keys. */
  export const tdes: BlockCipher;
  /** AES: 16, 24 or 32-byte keys. */
  export const aes: BlockCipher;

  /** Padding to `block` bytes (8 by default; 16 for PKCS#7). */
  export const pad: {
    /** ISO/IEC 9797-1 method 1: zeros. */
    iso9797m1(data: BytesLike, block?: number): Uint8Array;
    /** ISO/IEC 9797-1 method 2 (ISO/IEC 7816-4): 80 then zeros. */
    iso9797m2(data: BytesLike, block?: number): Uint8Array;
    /** PKCS#7. */
    pkcs7(data: BytesLike, block?: number): Uint8Array;
  };
  /** Padding removed. */
  export const unpad: {
    iso9797m2(data: BytesLike): Uint8Array;
    pkcs7(data: BytesLike): Uint8Array;
  };

  /** CMAC (NIST SP 800-38B). */
  export const cmac: {
    /** 16 bytes. */
    aes(key: BytesLike, data: BytesLike): Uint8Array;
    /** 8 bytes, with a 16 or 24-byte key. */
    tdes(key: BytesLike, data: BytesLike): Uint8Array;
  };

  /** ISO/IEC 9797-1 MACs, over data already padded. */
  export const mac: {
    /** Algorithm 1 (CBC-MAC): the last block. */
    alg1(cipher: "des" | "tdes" | "aes", key: BytesLike, data: BytesLike, iv?: BytesLike): Uint8Array;
    /** Algorithm 3, the retail MAC: DES, then TDES on the last block; a 16 or 24-byte key. */
    alg3(key: BytesLike, data: BytesLike, iv?: BytesLike): Uint8Array;
  };

  export function sha1(data: BytesLike): Uint8Array;
  export function sha224(data: BytesLike): Uint8Array;
  export function sha256(data: BytesLike): Uint8Array;
  export function sha384(data: BytesLike): Uint8Array;
  export function sha512(data: BytesLike): Uint8Array;
  /** HMAC (RFC 2104). */
  export function hmac(hash: "sha1" | "sha224" | "sha256" | "sha384" | "sha512", key: BytesLike, data: BytesLike): Uint8Array;
}

declare module "apdustudio/ui" {
  /** Options of a question: `name` is what --param NAME=VALUE answers (by default, the label). */
  interface QuestionOptions extends FieldSpec {
    name?: string;
  }
  /** Asks for a value of `options.type` (text by default): bytes for hex, a number, a path for file. */
  export function prompt(label: string, options?: QuestionOptions): any;
  /** Asks yes or no. */
  export function confirm(label: string, options?: QuestionOptions): boolean;
  /** Asks for one of `choices`, and returns it. */
  export function choose(label: string, choices: string[], options?: QuestionOptions): string;
  /** Says how far the script is. */
  export function progress(done: number, total: number, text?: string): void;
}

declare module "apdustudio/fs" {
  /** A file's bytes. Relative paths start from the script's folder. */
  export function readFile(path: string): Uint8Array;
  /** A text file's text (UTF-8). */
  export function readText(path: string): string;
  /** A JSON file's value. */
  export function readJson(path: string): any;
  /** Writes bytes; returns the file's full path. Its folder is created if needed. */
  export function writeFile(path: string, data: BytesLike): string;
  /** Writes text (UTF-8); returns the file's full path. */
  export function writeText(path: string, text: string): string;
  /** Adds text at the end of a file; returns the file's full path. */
  export function appendText(path: string, text: string): string;
  /** Writes a value as JSON, bytes as hex text; returns the file's full path. */
  export function writeJson(path: string, value: unknown, indent?: number): string;
  export function exists(path: string): boolean;
  /** A folder's entries, sorted by name. */
  export function list(path?: string): { name: string; dir: boolean; size: number }[];
  /** Removes a file, or a folder and what it holds. */
  export function remove(path: string): void;
  /** Creates a folder, and those above it. */
  export function makeDir(path: string): void;
  /** A path in the output folder (--out; by default out/ beside the script). */
  export function output(name?: string): string;
  /** A path as the file functions read it: full, from the script's folder. */
  export function resolve(path: string): string;
}

/** Messages in the exchanges and the report; bytes in hex. */
declare var console: {
  log(...values: unknown[]): void;
  debug(...values: unknown[]): void;
  info(...values: unknown[]): void;
  warn(...values: unknown[]): void;
  error(...values: unknown[]): void;
};
