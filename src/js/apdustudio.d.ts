// ApduStudio's JavaScript API, API version 1 (ApduStudio 1.5.0).
// `apdustudio-cli init` writes this file with a jsconfig.json, so an editor such as VS Code
// completes and checks scripts (add `// @ts-check` at the top of a script).
// Reference: https://github.com/ialto/apdustudio/blob/main/docs/js-api.md

/** Bytes are Uint8Arrays. Wherever bytes are taken, hex text ("00 A4"), numbers and arrays are taken too. */
type BytesLike = Uint8Array | string | number | ArrayLike<number> | ArrayBuffer | BytesLike[];

/**
 * A decoded field: the tree the detail shows, the same for ApduStudio's decoders and the
 * libraries'. Positions count in the bytes decoded (the answer's data for `send`'s decode).
 */
interface Field {
  name: string;
  /** The raw value. */
  value?: number | bigint | string | boolean | Uint8Array;
  /** What it means, as shown; without one, the detail shows the value. */
  meaning?: string;
  /** Where it lies: first byte and length. */
  bytes?: [number, number];
  /** Or, for a bit field, first bit (from the first byte's most significant bit) and length. */
  bits?: [number, number];
  /** The clause of the standard that defines it. */
  reference?: string;
  /** Why the bytes break the standard: shown in red. */
  problem?: string;
  children?: Field[];
}

/** A field's meaning: text, a function of the value, or the texts of the known values. */
type Meaning =
  | string
  | ((value: any) => string | { meaning?: string; problem?: string } | undefined)
  | Record<number | string, string>;

/** A script's own description: `export const meta = { description, api, readers }`. */
interface ScriptMeta {
  description?: string;
  /** The API version the script is written for: a newer one than ApduStudio's is refused. */
  api?: number;
  /** The aliases of its readers, when it uses several: the first is the connected card. */
  readers?: string[];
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
  /** A text's bytes, in UTF-8: fromText("APDUSTUDIO"). */
  export function fromText(s: string): Uint8Array;
  /** Bytes read as UTF-8 text; a byte that isn't UTF-8 reads as U+FFFD. */
  export function toText(b: BytesLike): string;
  /** A value as messages show it: bytes in hex, objects in JSON-like text. */
  export function format(v: unknown): string;

  /** A BER-TLV object. */
  export interface Tlv {
    /** The tag as a number: 0x84, 0xDF21. */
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

  // ---------------------------------------------------------------- bits

  /** Reads a bit string field by field, from the first byte's most significant bit. */
  export class Bits {
    constructor(data: BytesLike, position?: number);
    /** The next bit. */
    position: number;
    /** How many bits there are. */
    readonly length: number;
    /** How many bits are left. */
    readonly remaining: number;
    /** Moves to bit `position`. */
    seek(position: number): this;
    /** Skips `n` bits. */
    skip(n: number): this;
    /** The next `n` bits as a number (53 at most), without moving. */
    peek(n: number): number;
    /** The next `n` bits as a number (53 at most: readBigInt for more). */
    read(n: number): number;
    /** The next `n` bits as a BigInt. */
    readBigInt(n: number): bigint;
    /** The next `n` bytes, aligned on a byte or not. */
    readBytes(n: number): Uint8Array;
    /** The next `n` bits as a field; whole bytes are placed in `bytes`, others in `bits`. */
    field(name: string, n: number, meaning?: Meaning): Field;
    /** The next `n` bytes as a field, its value the bytes. */
    bytesField(name: string, n: number, meaning?: Meaning): Field;
    /** A field that groups the fields `read` reads and returns; it covers the bits they took. */
    group(name: string, read: (bits: Bits) => Field[], meaning?: Meaning): Field;
  }

  /** Writes a bit string field by field: new BitWriter().write(1, 6).bytes(). */
  export class BitWriter {
    /** How many bits are written. */
    readonly length: number;
    /** Writes `value` on `n` bits, most significant first; a value that doesn't fit is an error. */
    write(value: number | bigint, n: number): this;
    /** Writes bytes, aligned on a byte or not. */
    writeBytes(b: BytesLike): this;
    /** The bits written, the last byte filled with zeros. */
    bytes(): Uint8Array;
  }

  /** A tree checked against the bytes it was decoded from, as ApduStudio keeps it; throws what is wrong. */
  export function checkTree(tree: Field, bytes: BytesLike): Field;
  /** A tree's values by name: a field with children gives an object of theirs; a name met twice, a list. */
  export function values(tree: Field): Record<string, any>;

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
    /** Decodes the answer's data: the tree is attached to the exchange, and given back as `decoded` and `values`. */
    decode?: (data: Uint8Array, response: Response) => Field;
    /** The clear command the command sent wraps (secure messaging), shown and decoded beside it. */
    plain?: BytesLike;
  }

  /** An answer. */
  export class Response {
    /** Its number in this iteration, as the report's [n]. */
    readonly number: number;
    /** The alias of its reader, in a script with meta.readers; else undefined. */
    readonly reader: string | undefined;
    readonly command: Uint8Array;
    /** The whole answer, status word included. */
    readonly bytes: Uint8Array;
    /**
     * How long the card took, in milliseconds: through a phone, the phone's own measure, without
     * the network (0 when the phone answered alone); through a PC/SC reader, the PC's clock.
     */
    readonly took: number;
    /** The data, without the status word (a reader's whole answer). */
    readonly data: Uint8Array;
    /** The status word, such as 0x9000 (undefined for a reader's answer). */
    readonly sw: number | undefined;
    readonly sw1: number | undefined;
    readonly sw2: number | undefined;
    /** The status word is in ISO/IEC 7816-4's normal processing category (9000, 61xx). */
    readonly ok: boolean;
    /** The tree `send`'s decode returned (undefined without one, or an answer without data). */
    readonly decoded: Field | undefined;
    /** The decoded tree's values by name: r.values.Version. */
    readonly values: Record<string, any> | undefined;
    /**
     * Its expected answer: a mismatch fails the command and stops the run (ExpectationError).
     * 2 bytes ("90 00", "63 C?") are the status word; longer patterns the whole answer, as in
     * .apdu scripts ("?" any hex digit, a final "*" ends the comparison). Returns this answer.
     */
    expect(pattern: string): this;
    /** Its expected answer: a mismatch fails the command, and the run goes on. Returns whether it matched. */
    check(pattern: string): boolean;
  }

  export interface ControlOptions {
    /** Describes the command, as step() does. */
    step?: string;
    /** Its expected answer, as `.expect()`. */
    expect?: string;
    /** The control code; by default, the one the reader lists, else the system's IOCTL_CCID_ESCAPE. */
    code?: number;
  }

  export interface ReconnectOptions {
    /** What happens to the card first: "reset" by default. */
    disposition?: "leave" | "reset" | "unpower";
    /** By default, the connection's. */
    share?: "shared" | "exclusive" | "direct";
    /** By default, the connection's. */
    protocol?: "T0" | "T1" | "any" | "t0" | "t1";
  }

  /** A reader and the card in it. */
  export interface Reader {
    /** Sends a command to the card. Throws ExchangeError when there is no answer. */
    send(command: BytesLike, options?: SendOptions): Response;
    /** Sends a CCID escape command to the reader, with the control code it lists, or `code`: control(command, controlCode(3400)). */
    control(command: BytesLike, code?: number): Response;
    control(command: BytesLike, options?: ControlOptions): Response;
    /** The card's ATR. */
    readonly atr: Uint8Array;
    /** The reader's name. */
    readonly name: string;
    /**
     * What the reader told of the card as it found it, nothing sent: a phone's reader tells it,
     * a PC/SC reader doesn't (null). The connection's card, as `atr`: once it left, reading it
     * throws, until reconnect().
     */
    readonly contactless: Contactless | null;
    /** Its alias in meta.readers; undefined in a script without. */
    readonly alias: string | undefined;
    /** Connects again (SCardReconnect), the card reset first by default; a disconnected reader is connected anew. */
    reconnect(options?: ReconnectOptions): this;
    /** Disconnects, the card left as it is by default. */
    disconnect(disposition?: "leave" | "reset" | "unpower"): void;
  }

  /**
   * What a phone told of a contactless card as it found it (Android's values). Each field a card's
   * technology doesn't give is null.
   */
  export interface Contactless {
    tech: "NFC-A" | "NFC-B" | "NFC-F" | "NFC-V";
    /** A storage card: the phone carries out PC/SC's class FF commands for it. Else it takes APDUs (ISO/IEC 14443-4). */
    storage: boolean;
    /** Its identifier: a type A card's UID, a type B card's PUPI, an NFC-F card's IDm, an NFC-V card's UID. */
    uid: Uint8Array;
    /** NFC-A: the ATQA, in the order the card sends it, and the SAK (of the last cascade level). */
    atqa: Uint8Array | null;
    sak: number | null;
    /** NFC-B: the ATQB's application data (4 bytes) and protocol information. */
    applicationData: Uint8Array | null;
    protocolInfo: Uint8Array | null;
    /** NFC-F: the PMm (8 bytes) and the system code (2). */
    pmm: Uint8Array | null;
    systemCode: Uint8Array | null;
    /** NFC-V: the DSFID and the response flags. */
    dsfid: number | null;
    responseFlags: number | null;
    /** A type A card that takes APDUs: its historical bytes, all of them, from its ATS. */
    historical: Uint8Array | null;
    /** A type B card that takes APDUs: what it added to its answer to ATTRIB, when Android gives it. */
    hiLayerResponse: Uint8Array | null;
    /** The classes Android offers for the card's memory on this phone, those ApduStudio knows. */
    storageClasses: ("MifareClassic" | "MifareUltralight")[];
  }

  /** reader(): the connected card (the first of meta.readers, if any); reader(alias): one of meta.readers. */
  export function reader(alias?: string): Reader;
  /** SCARD_CTL_CODE(n) on this system: 0x310000 | n << 2 on Windows, 0x42000000 + n with pcsc-lite. */
  export function controlCode(n: number): number;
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
    /** The value, a function, throws; with a message that holds `text` or matches it. */
    toThrow(text?: string | RegExp): void;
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

  type HashName = "sha1" | "sha224" | "sha256" | "sha384" | "sha512";

  /** An RSA public key: the modulus and the public exponent. */
  interface RsaPublicKey {
    n: BytesLike;
    e: BytesLike;
  }
  /** An RSA private key. p and q are found again from n, e and d when missing (e of 65537 or more). */
  interface RsaPrivateKey extends RsaPublicKey {
    d: BytesLike;
    p?: BytesLike;
    q?: BytesLike;
    dp?: BytesLike;
    dq?: BytesLike;
    qinv?: BytesLike;
  }
  /** A key pair as generate and fromPkcs8 give it. */
  interface RsaKeyPair {
    n: Uint8Array;
    e: Uint8Array;
    d: Uint8Array;
    p: Uint8Array;
    q: Uint8Array;
    dp: Uint8Array;
    dq: Uint8Array;
    qinv: Uint8Array;
  }
  interface RsaSignOptions {
    /** PKCS#1 v1.5 by default. */
    scheme?: "pkcs1" | "pss";
    /** SHA-256 by default. */
    hash?: HashName;
    /** `data` is the hash itself. */
    hashed?: boolean;
    /** PSS: the salt's length in bytes; the hash's length when signing, found when verifying. */
    salt?: number;
  }
  interface OaepOptions {
    /** SHA-256 by default, for the label and MGF1. */
    hash?: HashName;
    label?: BytesLike;
  }

  /** RSA. */
  export const rsa: {
    /** A new key pair: 1024 to 8192 bits (2048 by default), e 65537 by default. */
    generate(bits?: number, e?: number): RsaKeyPair;
    /** data ^ e mod n, the raw operation (EMV's certificates): data is a number below n. */
    public(key: { n: BytesLike; e: BytesLike }, data: BytesLike): Uint8Array;
    /** data ^ d mod n, the raw operation. */
    private(key: { n: BytesLike; d: BytesLike }, data: BytesLike): Uint8Array;
    sign(key: RsaPrivateKey, data: BytesLike, options?: RsaSignOptions): Uint8Array;
    verify(key: RsaPublicKey, data: BytesLike, signature: BytesLike, options?: RsaSignOptions): boolean;
    /** OAEP. */
    encrypt(key: RsaPublicKey, data: BytesLike, options?: OaepOptions): Uint8Array;
    decrypt(key: RsaPrivateKey, data: BytesLike, options?: OaepOptions): Uint8Array;
    /** A public key from its SubjectPublicKeyInfo (DER). */
    fromSpki(der: BytesLike): { n: Uint8Array; e: Uint8Array };
    toSpki(key: RsaPublicKey): Uint8Array;
    /** A private key from PKCS#8 (DER, not encrypted). */
    fromPkcs8(der: BytesLike): RsaKeyPair;
    toPkcs8(key: RsaPrivateKey): Uint8Array;
  };

  /** A curve's name; "secp256r1", "prime256v1", "bp256" and the like are accepted too. */
  type CurveName = "P-256" | "P-384" | "P-521" | "brainpoolP256r1" | "brainpoolP384r1" | (string & {});
  /** A key pair on a curve: d the private scalar, Q the public point (SEC1: 04 x y). */
  interface EcKeyPair {
    curve: CurveName;
    d: Uint8Array;
    Q: Uint8Array;
  }
  interface EcdsaOptions {
    /** The hash of the curve's size by default: SHA-256, SHA-384, SHA-512 for P-521. */
    hash?: HashName;
    /** `data` is the hash itself. */
    hashed?: boolean;
    /** r and s side by side ("raw", the default), or DER. */
    format?: "raw" | "der";
  }

  /** Elliptic curves. Points are SEC1 bytes: 04 x y, or 02 or 03 x (compressed). */
  export const ec: {
    readonly curves: readonly ["P-256", "P-384", "P-521", "brainpoolP256r1", "brainpoolP384r1"];
    /** A new key pair on `curve`. */
    generate(curve: CurveName): EcKeyPair;
    /** Q of a private key. */
    public(key: { curve: CurveName; d: BytesLike }, options?: { compressed?: boolean }): Uint8Array;
    /** ECDH's shared secret, the x coordinate, with the other party's Q (or its key). */
    ecdh(key: { curve: CurveName; d: BytesLike }, other: BytesLike | { Q: BytesLike }): Uint8Array;
    /** ECDSA. */
    sign(key: { curve: CurveName; d: BytesLike }, data: BytesLike, options?: EcdsaOptions): Uint8Array;
    verify(key: { curve: CurveName; Q: BytesLike }, data: BytesLike, signature: BytesLike, options?: EcdsaOptions): boolean;
    /** k × P, or k × G without P (uncompressed). */
    mul(curve: CurveName, k: BytesLike, P?: BytesLike): Uint8Array;
    /** P + Q (uncompressed). */
    add(curve: CurveName, P: BytesLike, Q: BytesLike): Uint8Array;
    /** P checked and written again, uncompressed unless `compressed`. */
    point(curve: CurveName, P: BytesLike, options?: { compressed?: boolean }): Uint8Array;
    /** The curve's order n. */
    order(curve: CurveName): Uint8Array;
    /** A public key from its SubjectPublicKeyInfo (DER). */
    fromSpki(der: BytesLike): { curve: CurveName; Q: Uint8Array };
    toSpki(key: { curve: CurveName; Q: BytesLike }): Uint8Array;
    /** A private key from PKCS#8 (DER, not encrypted). */
    fromPkcs8(der: BytesLike): EcKeyPair;
    toPkcs8(key: { curve: CurveName; d: BytesLike }): Uint8Array;
  };
}

declare module "apdustudio/decode" {
  export { Bits, BitWriter, checkTree, values } from "apdustudio";
  /** An ATR as the detail decodes it (ISO/IEC 7816-3, PC/SC part 3). */
  export function atr(b: BytesLike): Field;
  /** A command APDU as the detail decodes it (ISO/IEC 7816-4). */
  export function command(b: BytesLike): Field;
  /**
   * An answer, status word included, as the detail decodes it. `command`, the command it answers,
   * tells what its data is when the data alone doesn't (the object GET DATA asked for).
   */
  export function response(b: BytesLike, command?: BytesLike): Field;
  /**
   * What a phone told of a contactless card (`reader().contactless`), as Card info shows it: a
   * type A or B card's values by ISO/IEC 14443-3, an NFC-F or NFC-V card's as they are. The
   * root's value holds the bytes its fields lie in, one after another:
   * show(tree, { bytes: tree.value }).
   */
  export function contactless(c: import("apdustudio").Contactless): Field;
  /**
   * BER-TLV objects as a tree; throws if the bytes aren't BER-TLV. Each primitive object has its
   * value bytes as `value`; `options.tags` names the tags ISO/IEC 7816-4 doesn't.
   */
  export function tlv(b: BytesLike, options?: TlvOptions): Field;

  /** How `tlv` names and reads tags of its own. */
  export interface TlvOptions {
    /**
     * By tag ("DF20") or by template and tag ("A5/88", the tag inside that template): a name, or
     * an entry.
     */
    tags?: Record<string, string | TagEntry>;
    /** The reference of the fields the tags name, such as "My card's specification, section 4". */
    reference?: string;
  }

  /** What a tag is. Functions get a copy of the object's value. */
  export interface TagEntry {
    name?: string;
    /** The value's meaning: a function, or the texts of known values in hex ({ "01": "Yes" }). */
    meaning?: ((value: Uint8Array) => string | { meaning?: string; problem?: string } | undefined) | Record<string, string>;
    /** The value's fields, positions counted from the value's first byte (a primitive object). */
    fields?: (value: Uint8Array) => Field | Field[] | null;
    /** Its reference, in place of `TlvOptions.reference`. */
    reference?: string;
  }

  /** What a registered decoder's `decode(exchange, context)` gets: the exchange. */
  export interface Exchange {
    /** "card", or "reader" for a CCID escape command. */
    target: "card" | "reader";
    command: Uint8Array;
    /** The whole answer. */
    answer: Uint8Array;
    /** The answer without its status word (a reader's whole answer). */
    data: Uint8Array;
    /** The status word (undefined for a reader). */
    sw: number | undefined;
  }

  /** What ISO/IEC 7816-4 tells of the card before the exchange. */
  export interface Context {
    reader: string;
    atr: Uint8Array;
    /** The application last selected by its name (SELECT, P1 04). */
    application?: Uint8Array;
    /** The file last selected by its identifier or path (SELECT, P1 00 to 09). */
    file?: Uint8Array;
    /** READ RECORD, UPDATE RECORD, APPEND RECORD, READ BINARY, UPDATE BINARY, WRITE BINARY: the short EF identifier. */
    sfi?: number;
    /** The record a record command reads or writes (P1). */
    record?: number;
    /** The offset a binary command reads or writes. */
    offset?: number;
    /** The decoder's own state for this reader, kept from one exchange to the next; a new connection empties it. */
    state: Record<string, any>;
  }

  /** A registered decoder's result: null, the answer's tree, or the command's and the answer's. */
  export type Decoded = Field | { command?: Field | null; answer?: Field | null } | null;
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
  /** Asks several values at once, in one dialog; they come back by name. */
  export function form(title: string, fields: Record<string, QuestionOptions>): Record<string, any>;
  /**
   * Shows a value: bytes as a hex dump, a field as its tree (with `bytes`, those its positions
   * count in), a list of objects as a table, another object as its names and values, the rest as text.
   */
  export function show(value: unknown, options?: string | { title?: string; bytes?: BytesLike }): void;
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

/** UTF-8 text to bytes, as the web's: `fromText` does the same. */
declare class TextEncoder {
  readonly encoding: "utf-8";
  encode(text?: string): Uint8Array;
}

/** Bytes to UTF-8 text, as the web's (UTF-8 only): `toText` does the same. */
declare class TextDecoder {
  constructor(label?: "utf-8" | "utf8");
  readonly encoding: "utf-8";
  decode(bytes?: ArrayBuffer | ArrayBufferView): string;
}

/** Messages in the exchanges and the report; bytes in hex. */
declare var console: {
  log(...values: unknown[]): void;
  debug(...values: unknown[]): void;
  info(...values: unknown[]): void;
  warn(...values: unknown[]): void;
  error(...values: unknown[]): void;
};
