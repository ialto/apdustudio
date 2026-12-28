# JavaScript scripts: reference

The API of ApduStudio's JavaScript scripts, version 1 (ApduStudio 1.5.0). `apdustudio.d.ts`
declares the same API with types: `apdustudio-cli init` writes it beside your scripts (see
[Editors](#editors)). The reasons behind it are in [js-scripts.md](js-scripts.md).

- [A script](#a-script)
- [`apdustudio`](#apdustudio): bytes, TLV, bits, the card, contactless cards, several readers, checks
- [`apdustudio/crypto`](#apdustudiocrypto): random, ciphers, MACs, hashes, RSA, elliptic curves
- [`apdustudio/decode`](#apdustudiodecode): decoded structures, tag dictionaries, registered decoders
- [`apdustudio/ui`](#apdustudioui): questions, forms, progress, views
- [`apdustudio/fs`](#apdustudiofs): files
- [`console`](#console)
- [Running](#running): the window, the console, the terminal, `--watch`, JSON lines, exit codes
- [Errors](#errors), [Limits](#limits), [Editors](#editors), [Libraries](#libraries) and their [reading commands](#reading-commands)

## A script

A script is an ES module (`.js` or `.mjs`), run by QuickJS. Its calls are synchronous: `send`
returns the answer, `prompt` the value typed. There are no timers; `sleep(ms)` waits.

```js
// @ts-check
import { reader, apdu, step, expect, hex } from "apdustudio";
import { writeJson, output } from "apdustudio/fs";

export const meta = { description: "Reads the FCI of an application", api: 1 };

export const params = {
  aid: { label: "Application identifier (AID)", type: "hex", minBytes: 5, maxBytes: 16, default: "F0 41 50 44 55 01" },
};

export default function ({ aid }) {
  const card = reader();
  step("Select the application");
  const r = card.send(apdu(0x00, 0xA4, 0x04, 0x00, aid)).expect("90 00");
  expect(r.data[0]).toBe(0x6F);
  writeJson(output("fci.json"), { aid, fci: r.data });
  console.log("FCI", r.data);
}
```

| Export | Required | Does |
|---|---|---|
| `meta` | no | `description`, shown in the Script panel and the report; `api`, the API version the script is written for: a script for a newer API is refused, with a word on why; `readers`, the aliases of its readers when it uses several (see [Several readers](#several-readers)) |
| `params` | no | The parameters, asked before the run (see [Parameters and questions](#parameters-and-questions)) |
| `default` | yes | The function a run calls, once per iteration, with the parameters' values by name. It may be `async`: ApduStudio waits for it |

- The module's top level runs when it is loaded: imports and declarations. A command, a question
  or a file written there is refused, with an error that says to move it into the default
  function: opening a script in the window, which loads it again at each save, changes nothing.
- `meta` and `params` are read when the script is opened, so the window shows them before a run.
- The script uses the connected card: connect first, in the window or with `--reader`. A script
  with `meta.readers` uses others too: see [Several readers](#several-readers).
- A script checks the ATR itself when it needs to: `expect(card.atr).toMatch("3B 8? *")`.

### Parameters and questions

Parameters (`params`) and questions (`prompt`, `confirm`, `choose`) are described alike:

| Property | Types | Means |
|---|---|---|
| `label` | all | What the form shows; by default, the name |
| `type` | | `text` (default unless the default says otherwise), `hex`, `number`, `boolean`, `choice`, `file` |
| `default` | all | The value without an answer; its type gives the parameter's when `type` is missing (bytes → `hex`, a number → `number`, `true`/`false` → `boolean`) |
| `bytes` | `hex` | Exactly this many bytes |
| `minBytes`, `maxBytes` | `hex` | At least, at most this many bytes |
| `min`, `max` | `number` | The smallest and largest values |
| `choices` | `choice` | The labels to choose from (`choices` alone makes a `choice`) |

The script receives: text for `text`, a `Uint8Array` for `hex`, a number, a boolean, the
label chosen for `choice`, a full path for `file` (which the script may then read). A default
that doesn't fit its own limits is an error of the script.

Parameters cover what is known before the run; questions, what depends on the card's answers.
In the window, the form remembers the values given last. In a terminal, `--param NAME=VALUE`
answers both: a question's name is `options.name`, or its label.

## `apdustudio`

```js
import { reader, apdu, bytes, hex, tlv, step, expect } from "apdustudio";
```

`version` is ApduStudio's version (`"1.5.0"`), `api` the API's (`1`): a library that needs a
newer one can say so.

### Bytes

Bytes are `Uint8Array`s. Wherever bytes are taken, hex text (`"00 A4"`, spaces ignored), a
number from 0 to 255, an array of them, an `ArrayBuffer` or a list of all these is taken too.

| Function | Returns |
|---|---|
| `bytes(...parts)` | The parts joined: `bytes("00 A4 04 00", aid.length, aid)` |
| `concat(...parts)` | The same, for bytes |
| `hex(b, separator = " ")` | `"00 A4 04 00"`; `hex(b, "")` gives `"00A40400"` |
| `xor(a, b)` | `a` XOR `b`; they must have the same length |
| `equal(a, b)` | Whether they hold the same bytes |
| `zeros(n)` | `n` zero bytes |
| `toNumber(b, littleEndian = false)` | An unsigned number, from 6 bytes at most |
| `toBigInt(b, littleEndian = false)` | An unsigned BigInt, from any length |
| `fromNumber(n, length, littleEndian = false)` | `n` (a number or a BigInt) on `length` bytes; too large is an error |
| `toBase64(b)`, `fromBase64(s)` | Base64; `fromBase64` ignores spaces and line breaks, as in PEM |
| `fromText(s)`, `toText(b)` | A text's bytes in UTF-8, and back: `fromText("APDUSTUDIO")`. `toText` reads a byte that isn't UTF-8 as U+FFFD |
| `format(v)` | A value as messages show it: bytes in hex, objects as JSON-like text |

```js
hex(bytes("00 a4", 4, [0, 7])); // "00 A4 04 00 07"
toNumber(bytes("01 00"));        // 256
fromNumber(0x1234, 4);           // 00 00 12 34
```

### TLV

BER-TLV, as ISO/IEC 7816-4 and ASN.1 DER write it.

| Function | Returns |
|---|---|
| `tlv.parse(b)` | The objects: `{ tag, tagBytes, length, value, children? }`. `tag` is a number (`0x84`, `0xDF21`); a constructed object's `children` are its objects. Padding (`00`, `FF`) between objects is skipped |
| `tlv.find(b, tag)` | The first object with `tag` (a number or its bytes) at any depth, or `undefined`. `b` is bytes or objects already parsed |
| `tlv.build(tag, ...value)` | An object, with its length; the value is bytes, or objects built before |

```js
const fci = tlv.parse(r.data);
const name = tlv.find(fci, 0x84)?.value;
tlv.build(0x6F, tlv.build(0x84, aid), tlv.build(0xA5));
```

### Bits

A record of bit fields (a date packed in 16 bits, a counter) is read with `Bits` and written
with `BitWriter`, from the first byte's most significant bit.

| `new Bits(data, position = 0)` | Does |
|---|---|
| `read(n)` | The next `n` bits as a number (53 at most) |
| `readBigInt(n)` | The next `n` bits as a BigInt |
| `readBytes(n)` | The next `n` bytes, aligned on a byte or not |
| `peek(n)` | As `read`, without moving |
| `skip(n)`, `seek(position)` | Moves on `n` bits, or to bit `position` |
| `position`, `length`, `remaining` | Where it is, how many bits there are, how many are left |
| `field(name, n, meaning?)` | The next `n` bits as a [field](#fields): `{ name, value, bits, meaning }`, its place in `bytes` when it starts and ends on a byte. A BigInt past 53 bits |
| `bytesField(name, n, meaning?)` | The next `n` bytes as a field, its value the bytes |
| `group(name, read, meaning?)` | A field that groups others: `read(bits)` reads them and returns them (a list); the group covers the bits they took |

`meaning` is text, a function of the value that returns text (or `{ meaning, problem }`), or the
texts of the known values (`{ 0: "Disabled", 1: "Enabled" }`). Reading past the end throws a
`RangeError` that says where: `Bits: 8 bits asked at bit 32, 0 left`.

| `new BitWriter()` | Does |
|---|---|
| `write(value, n)` | Writes `value` (a number or a BigInt from 0) on `n` bits; a value that doesn't fit is an error |
| `writeBytes(b)` | Writes bytes, aligned on a byte or not |
| `length` | How many bits are written |
| `bytes()` | The bits written, the last byte filled with zeros |

```js
// A made-up record: a version on 4 bits, a date on 16 (the year from 2000), a counter on 12.
const b = new Bits(r.data);
const version = b.field("Version", 4);
const date = b.group("Date", (bits) => [bits.field("Year", 7), bits.field("Month", 4), bits.field("Day", 5)]);
new BitWriter().write(1, 4).write(26, 7).write(12, 4).write(12, 5).write(42, 12).bytes();
```

### The card

| Function | Does |
|---|---|
| `reader(alias?)` | A `Reader`: `reader()` is the connected card (the first of `meta.readers`, if any); `reader("sam")` one of `meta.readers` |
| `controlCode(n)` | `SCARD_CTL_CODE(n)` on this system: `0x310000 \| n << 2` on Windows, `0x42000000 + n` with pcsc-lite (Linux, macOS) |
| `apdu(cla, ins, p1, p2, data?, le?)` | A command: data (bytes or `null`) and Le (up to 65,536) are optional; short or extended as their lengths need, Le 256 (or 65,536) written `00` |
| `step(text)` | Describes the commands that follow, as `step:` does in `.apdu` scripts: in the report, the exchanges and the Script panel |
| `sleep(ms)` | Waits; Stop ends the wait |
| `where()` | Where the script is: `"read.js:12:5"` |

A `Reader` has:

| Member | Does |
|---|---|
| `send(command, options?)` | Sends a command to the card, and returns its `Response` |
| `control(command, code?)`, `control(command, options?)` | Sends a CCID escape command to the reader, and returns its `Response`. The control code is the one the reader lists (`FEATURE_CCID_ESC_COMMAND`), else the system's `IOCTL_CCID_ESCAPE`, as the window's **CCID escape** uses; `code`, or `options.code`, gives another: `control("FF 00", controlCode(3400))`. `options` takes `step` and `expect` too. Run by an agent in the window, a command with a `code` of its own asks the person each time, its code shown, even once they allowed the reader's escape commands for the session |
| `atr` | The card's ATR |
| `name` | The reader's name |
| `contactless` | What the reader told of the card as it found it: a phone's reader tells it, a PC/SC reader doesn't (`null`). See [Contactless cards](#contactless-cards) |
| `alias` | Its alias in `meta.readers`; `undefined` in a script without |
| `reconnect(options?)` | Connects again (SCardReconnect), and returns the reader. `disposition`: what happens to the card first, `"reset"` (by default), `"unpower"` or `"leave"`; `share` (`"shared"`, `"exclusive"`, `"direct"`) and `protocol` (`"T0"`, `"T1"`, `"any"`): by default, the connection's. A disconnected reader is connected anew. The report notes it, with the new ATR |
| `disconnect(disposition?)` | Disconnects: the card `"leave"` (by default), `"reset"` or `"unpower"`. A command sent afterwards gets no answer, until `reconnect()` |

`options`:

| Option | Means |
|---|---|
| `step` | The command's description, as `step()` |
| `expect` | Its expected answer, as `.expect()`: a mismatch fails the command and stops the run |
| `followUp` | Send GET RESPONSE after `61xx` and the command again after `6Cxx`. By default, the window's **Follow 61xx / 6Cxx** box, or `--follow-up` |
| `decode` | A function of the answer's data (and the `Response`) that returns a [field](#fields): the tree is checked, attached to the exchange (the detail, **Copy detail**, the report, the log, `--json`) and given back as `decoded` and `values`. An answer without data isn't decoded |
| `plain` | The clear command that the command sent wraps (secure messaging): the detail decodes it beside the command sent, which can't be read, and the report and `--json` show it under the command |

Each command is judged, counted and reported as a `.apdu` script's, but a failed VERIFY doesn't
stop the script: it decides (`examples/js/verify-pin.js` reads the tries left before presenting
a PIN). A command with nothing expected is judged by its status word's ISO/IEC 7816-4
category (`9000` and `61xx` pass, `62xx` and `63xx` warn, `64xx` to `6Fxx` fail). A command that gets no answer (the card removed, a
transmission error) throws an `ExchangeError`: the run stops.

A `Response` has:

| Member | Is |
|---|---|
| `number` | Its number in this iteration, the report's `[n]` |
| `reader` | The alias of its reader, in a script with `meta.readers`; else `undefined` |
| `command` | The command sent |
| `bytes` | The whole answer, status word included |
| `data` | The answer without its status word (a reader's whole answer) |
| `sw`, `sw1`, `sw2` | The status word, such as `0x9000`, and its bytes (`undefined` for a reader's answer) |
| `ok` | The status word is in the normal processing category (`9000`, `61xx`) |
| `took` | How long the card took, in milliseconds: through a phone, the phone's own measure, without the network (0 when the phone answered alone, as to `FF CA`); through a PC/SC reader, the PC's clock |
| `decoded` | The tree `decode` returned, or `undefined` |
| `values` | The tree's values by name (`values(decoded)`): `r.values.Version` |
| `expect(pattern)` | Checks the answer, then returns the response. A mismatch fails the command and throws an `ExpectationError`: the run stops |
| `check(pattern)` | Checks the answer, and returns whether it matched. A mismatch fails the command; the run goes on |

An expected answer is written as in `.apdu` scripts, case and spaces aside: `?` matches any hex
digit, a final `*` ends the comparison. With 2 bytes (`"90 00"`, `"63 C?"`), it is the status
word, whatever the data before it; longer, it is the whole answer (`"6F ?? 84 07 *"`).

```js
const card = reader();
const r = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8), { step: "Get a challenge" });
r.expect("90 00");
if (!card.send("00 20 00 80 04 31 32 33 34").check("90 00")) console.warn("wrong PIN");
```

**Probing.** A script that explores a card (read records until there are no more, try each SFI)
expects errors: `{ expect: "*" }` takes any answer, so the command passes whatever its status
word, and the script reads `sw` itself. Without it, the card's "record not found" fails the
command and the run ends with exit code 1. `examples/js/read-records.js` reads a file this way.

```js
const r = card.send(apdu(0x00, 0xb2, record, (sfi << 3) | 4, null, 256), { expect: "*" });
if (r.sw === 0x6a83) return; // no more records
```

### Contactless cards

A phone's reader tells what it found of a contactless card before any command: its technology,
its identifier and the values Android gives of it, which a PC/SC reader keeps to itself (it
passes on the ATR it builds from some of them, PC/SC part 3). `reader().contactless` gives
them, as **Card info** shows them: nothing is sent to the card, and nothing is asked. They are
the connection's card's, as `atr` is, never a card's laid since: once the card left the phone,
reading them throws, until `reconnect()`, which reads the new card's; **Run** connecting again
does the same. In the window, `reader()` gives the connection's card's as Connect read them, as
it gives its ATR, until the window sees the card leave.

| Property | Is |
|---|---|
| `tech` | `"NFC-A"`, `"NFC-B"` (ISO/IEC 14443 type A, type B), `"NFC-F"` (JIS X 6319-4) or `"NFC-V"` (ISO/IEC 15693) |
| `storage` | `true` for a storage card, which the phone sends frames of its own family, carrying out PC/SC's class FF commands for it; `false` for a card that takes APDUs (ISO/IEC 14443-4) |
| `uid` | Its identifier: a type A card's UID, a type B card's PUPI, an NFC-F card's IDm, an NFC-V card's UID |
| `atqa`, `sak` | NFC-A: the ATQA, in the order the card sends it, and the SAK, Android's of the last cascade level |
| `applicationData`, `protocolInfo` | NFC-B: the ATQB's application data and protocol information |
| `pmm`, `systemCode` | NFC-F: the PMm and the system code |
| `dsfid`, `responseFlags` | NFC-V: the DSFID and the response flags |
| `historical` | A type A card that takes APDUs: its historical bytes, all of them (the ATR holds 15 at most) |
| `hiLayerResponse` | A type B card that takes APDUs: what it added to its answer to ATTRIB, when Android gives it |
| `storageClasses` | The classes Android offers for the card's memory on this phone, which ApduStudio knows: `"MifareClassic"`, `"MifareUltralight"`. They say what the phone can reach, not what the card is |

Bytes are `Uint8Array`s, `sak`, `dsfid` and `responseFlags` numbers; a field the card's
technology doesn't give is `null`. `decode.contactless(c)` decodes them (see
[`apdustudio/decode`](#apdustudiodecode)); `examples/js/card-family.js` says what kind of
card is on a phone from them.

```js
const c = reader().contactless;
if (c?.tech === "NFC-A" && !c.storage) console.log(`UID ${hex(c.uid)}, SAK ${hex([c.sak])}`);
```

Through a PC/SC reader, a script asks the reader for the card's identifier with GET DATA
(`FF CA 00 00 00`, PC/SC part 3), a command like any other: it is sent, and shows in the
exchanges. A phone answers it too.

### Several readers

A script that needs a second reader, a SAM's say, names its readers by alias in `meta.readers`.
The first is the connected card; the others are chosen before the run.

```js
import { reader, apdu } from "apdustudio";

export const meta = { description: "Authenticates the card with a SAM", readers: ["card", "sam"] };

export default function () {
  const card = reader("card");
  const sam = reader("sam");
  const challenge = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  const cryptogram = sam.send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00").data;
  card.send(apdu(0x00, 0x82, 0x00, 0x00, cryptogram)).expect("90 00");
}
```

- An alias is a letter, then letters, digits, `_` or `-`, 16 characters at most; a script has
  8 readers at most, each in a reader of its own.
- In the window, **Run** asks the reader of each alias with the parameters: the first is the
  connected card's, the others choose among the other readers, the one chosen last for this
  script first (it is kept in `ApduStudio.toml`). In a terminal, `--reader sam=SAM` gives it
  (a name, part of a name, or a number in the readers list); a missing one is asked, or stops
  the run before it starts with `--no-input` or without a terminal.
- Each reader is connected at the start, with the share mode and protocol of the connected card,
  and the report says which reader each alias is, with its ATR. At the end, the others are
  disconnected: their cards are left as they are in the window, as `--disconnect` says in a
  terminal. The connected card stays connected, as after any run.
- The report, the exchanges and `--json` name each command's alias: `sam     00 88 00 00 08`,
  and `sam reader` for a CCID escape command. The detail shows its reader.
- The registered decoders get each command with its reader's name, so each reader has its own
  state (`context.state`), started again when its card is reset.

### Checks

`expect(actual)` checks a value, as Jest's `expect` does. Each check appears in the exchanges and
the report, and counts: a failed check fails the run. `expect` throws an `ExpectationError` on a
failure, so the run stops: a script that went on would compute on wrong data. `expect.soft`
counts the failure and goes on. Whole numbers from 10 on show their hex too, as a card's values
are read: `toBe 111 (0x6F)`.

| Matcher | Passes when |
|---|---|
| `toBe(v)` | `Object.is(actual, v)` |
| `toEqual(v)` | Equal in depth; bytes compared byte by byte, and with hex text (`toEqual("90 00")`) |
| `toMatch(p)` | A RegExp matches, the text holds `p`, or for bytes, they match an expected answer's pattern |
| `toBeGreaterThan(n)`, `toBeGreaterThanOrEqual(n)`, `toBeLessThan(n)`, `toBeLessThanOrEqual(n)` | As their names say |
| `toBeTruthy()`, `toBeFalsy()`, `toBeDefined()`, `toBeUndefined()`, `toBeNull()` | As their names say |
| `toContain(v)` | An array holds `v`, a text holds it, or bytes hold those bytes |
| `toHaveLength(n)` | `actual.length` is `n` |
| `toThrow(text?)` | `actual`, a function, throws; with an error message that holds `text`, or matches it (a RegExp) |
| `.not.…` | The matcher fails |

```js
expect(r.sw).toBe(0x9000);
expect(r.data).toMatch("6F ?? 84 *");
expect.soft(counter).toBeGreaterThan(0);
expect(card.atr).not.toHaveLength(0);
```

`ExpectationError` and `ExchangeError` are exported, for `catch` and `instanceof`.

## `apdustudio/crypto`

Primitives only: session keys, derivations and secure channels are the libraries' work. Keys,
IVs and data are bytes (or hex text).

| Function | Does |
|---|---|
| `random(n)` | `n` random bytes, from the system's generator |
| `des`, `tdes`, `aes` | Block ciphers, each with `.ecb` and `.cbc`, each with `encrypt` and `decrypt` |
| `pad.iso9797m1(data, block = 8)` | Zeros up to a whole block: none if already whole, a block for no data |
| `pad.iso9797m2(data, block = 8)` | `80` then zeros (ISO/IEC 9797-1 method 2, ISO/IEC 7816-4) |
| `pad.pkcs7(data, block = 16)` | PKCS#7 |
| `unpad.iso9797m2(data)`, `unpad.pkcs7(data)` | The padding removed; a wrong one is an error |
| `cmac.aes(key, data)` | AES-CMAC (NIST SP 800-38B, RFC 4493), 16 bytes |
| `cmac.tdes(key, data)` | TDES-CMAC, 8 bytes |
| `mac.alg1(cipher, key, data, iv?)` | ISO/IEC 9797-1 MAC algorithm 1 (CBC-MAC) with `"des"`, `"tdes"` or `"aes"`: the last block |
| `mac.alg3(key, data, iv?)` | ISO/IEC 9797-1 MAC algorithm 3, the retail MAC: DES, then TDES on the last block; a 16 or 24-byte key |
| `sha1`, `sha224`, `sha256`, `sha384`, `sha512` | Hashes |
| `hmac(hash, key, data)` | HMAC (RFC 2104) with `"sha1"` to `"sha512"` |

| Cipher | Key |
|---|---|
| `des` | 8 bytes |
| `tdes` | 16 bytes (two keys, K1 K2 K1) or 24 bytes (three keys), EDE |
| `aes` | 16, 24 or 32 bytes |

- ECB: `encrypt(key, data)`. CBC: `encrypt(key, iv, data)`, or `encrypt(key, data)` with a zero
  IV. The data must be whole blocks (8 bytes for DES and TDES, 16 for AES): pad it first.
- The MAC functions take data already padded: `mac.alg3(key, pad.iso9797m2(data))`.

```js
import { aes, tdes, cmac, mac, pad, random, sha256 } from "apdustudio/crypto";
const iv = random(16);
const encrypted = aes.cbc.encrypt(key, iv, pad.pkcs7(data));
const retail = mac.alg3(kmac, pad.iso9797m2(concat(header, data)));
const tag = cmac.aes(key, data).slice(0, 8);
```

### RSA

Keys are objects of bytes (or hex text): public `{ n, e }`, private `{ n, e, d, p, q, dp, dq,
qinv }`. A private key without `p` and `q` is enough when `e` is 65537 or more: they are found
again.

| Function | Does |
|---|---|
| `rsa.generate(bits = 2048, e = 65537)` | A new key pair, 1024 to 8192 bits |
| `rsa.public(key, data)` | `data` ^ e mod n, the raw operation: `data` is a number below n (EMV's certificates) |
| `rsa.private(key, data)` | `data` ^ d mod n, with `{ n, d }` |
| `rsa.sign(key, data, options?)` | A signature: PKCS#1 v1.5 or PSS |
| `rsa.verify(key, data, signature, options?)` | `true` or `false` |
| `rsa.encrypt(key, data, options?)`, `rsa.decrypt(key, data, options?)` | OAEP |
| `rsa.fromSpki(der)`, `rsa.toSpki(key)` | A public key in a SubjectPublicKeyInfo (DER) |
| `rsa.fromPkcs8(der)`, `rsa.toPkcs8(key)` | A private key in PKCS#8 (DER, not encrypted) |

| Option | Of | Default |
|---|---|---|
| `scheme` | sign, verify | `"pkcs1"` (PKCS#1 v1.5), or `"pss"` |
| `hash` | sign, verify, encrypt, decrypt | `"sha256"`; `"sha1"` to `"sha512"` |
| `hashed` | sign, verify | `false`; `true`: `data` is the hash itself |
| `salt` | sign, verify (PSS) | The hash's length when signing; found when verifying |
| `label` | encrypt, decrypt | None |

The raw operations take any key a card uses, small or old; the others take 512 to 16384 bits.
An unknown option is an error.

```js
import { rsa } from "apdustudio/crypto";
const recovered = rsa.public({ n: caModulus, e: "03" }, issuerCertificate);
const key = rsa.generate(2048);
const signature = rsa.sign(key, data, { scheme: "pss" });
expect(rsa.verify(rsa.fromSpki(spki), data, signature, { scheme: "pss" })).toBe(true);
```

### Elliptic curves

`ec.curves`: `"P-256"`, `"P-384"`, `"P-521"`, `"brainpoolP256r1"`, `"brainpoolP384r1"` (also
`"secp256r1"`, `"prime256v1"`, `"bp256"` and the like). Keys are `{ curve, d, Q }`: `d` the private
scalar, `Q` the public point. Points are SEC1 bytes: `04 x y`, or `02`/`03 x` compressed.

| Function | Does |
|---|---|
| `ec.generate(curve)` | A new key pair |
| `ec.public(key, options?)` | `Q` of `{ curve, d }`; option `compressed` |
| `ec.ecdh(key, other)` | ECDH's shared secret, the x coordinate; `other` is a point or a key with `Q` |
| `ec.sign(key, data, options?)` | ECDSA, deterministic (RFC 6979) |
| `ec.verify(key, data, signature, options?)` | `true` or `false`, with `{ curve, Q }` |
| `ec.mul(curve, k, P?)` | k × P, or k × G without `P` |
| `ec.add(curve, P, Q)` | P + Q |
| `ec.point(curve, P, options?)` | `P` checked and written again; option `compressed` |
| `ec.order(curve)` | The order n |
| `ec.fromSpki(der)`, `ec.toSpki(key)` | A public key in a SubjectPublicKeyInfo (DER) |
| `ec.fromPkcs8(der)`, `ec.toPkcs8(key)` | A private key in PKCS#8 (DER, not encrypted) |

| Option | Of | Default |
|---|---|---|
| `hash` | sign, verify | The curve's size: `"sha256"`, `"sha384"`, `"sha512"` for P-521 |
| `hashed` | sign, verify | `false`; `true`: `data` is the hash itself |
| `format` | sign, verify | `"raw"` (r then s, each the curve's size), or `"der"` |

`mul` and `add` are for the protocols that compute on points, such as PACE's generic mapping;
a result at infinity is an error.

```js
import { ec, sha256 } from "apdustudio/crypto";
const mine = ec.generate("brainpoolP256r1");
const shared = ec.ecdh(mine, cardPublicPoint);
const signature = ec.sign(mine, data, { format: "der" });
// PACE, generic mapping: G' = s × G + H.
const G2 = ec.add(curve, ec.mul(curve, s), ec.mul(curve, mine.d, cardMappingPoint));
```

## `apdustudio/decode`

```js
import * as decode from "apdustudio/decode";
```

### Fields

A decoded structure is a tree of fields, the same for the decoders built into ApduStudio and
for the libraries'. A field is a plain object:

| Property | Is |
|---|---|
| `name` | Its name (required) |
| `value` | Its raw value: a number, a BigInt, text, a boolean or bytes |
| `meaning` | What it means, as shown; without one, the detail shows the value |
| `bytes` | Where it lies: `[first byte, length]` |
| `bits` | Or, for a bit field, `[first bit, length]`, from the first byte's most significant bit |
| `reference` | The clause of the standard that defines it, shown on hover |
| `problem` | Why the bytes break the standard: the detail shows it in red |
| `children` | Its fields |

Positions count in the bytes decoded: the answer's data for `send`'s `decode`. A tree is checked
when it is handed over: a position past the bytes, an unknown property or a wrong type is an
error that names the field (`decode: Record > Version: bits [0, 300] go past the
32 bits decoded`). A tree has at most 10,000 fields and 64 levels; the detail shows 8 of them.

The detail shows a bit field's place as "bits 12 to 25", its bits and value on hover; hovering a
field lights its bytes up in the dump.

| Function | Returns |
|---|---|
| `atr(b)`, `command(b)` | The trees the detail shows for an ATR and a command |
| `response(b, command?)` | The tree the detail shows for an answer (status word included). With the command it answers, the answer to GET DATA reads as BER-TLV when it is the object P1-P2 asked for |
| `contactless(c)` | What a phone told of a card (`reader().contactless`, [Contactless cards](#contactless-cards)), as Card info shows it: a type A or B card's values decoded by ISO/IEC 14443-3, an NFC-F or NFC-V card's shown as they are. The root's `value` holds the bytes its fields lie in, one after another: `show(tree, { bytes: tree.value })` |
| `tlv(b, options?)` | BER-TLV objects as a tree, each primitive object with its value bytes as `value`; throws if the bytes aren't wholly BER-TLV. `options` names tags: see [Tag dictionaries](#tag-dictionaries) |
| `values(tree)` | Its values by name: a field with children gives an object of theirs, another its value; a name met twice gives a list |
| `checkTree(tree, bytes)` | The tree as ApduStudio keeps it, or the error that says what is wrong |
| `Bits`, `BitWriter` | As in [`apdustudio`](#bits) |

```js
import { reader, apdu, expect, Bits } from "apdustudio";

// A made-up record of 4 bytes, the first of SFI 3: a version, a date, a counter.
function record(data) {
  const b = new Bits(data);
  return {
    name: "Record",
    children: [
      b.field("Version", 4),
      b.group("Date", (bits) => [bits.field("Year", 7, (y) => `${2000 + y}`), bits.field("Month", 4), bits.field("Day", 5)]),
      b.field("Counter", 12),
    ],
  };
}

const r = reader().send(apdu(0x00, 0xB2, 0x01, 0x1C, null, 0x04), { decode: record });
expect(r.values.Version).toBe(1);
```

### Tag dictionaries

ApduStudio names the tags ISO/IEC 7816-4 defines. A library names those of its sector by giving
`tlv` a dictionary, instead of reading BER-TLV again:

| Option | Is |
|---|---|
| `tags` | The entries, by tag in hex (`"DF20"`) or by template and tag (`"A5/88"`: tag `88` inside template `A5`, which wins over `"88"`) |
| `reference` | The reference of the fields the dictionary names, such as `"My card's specification, section 4"` |

An entry is a name, or an object:

| Property | Is |
|---|---|
| `name` | The tag's name; without one, ApduStudio's |
| `meaning` | The value's meaning: a function of the value that returns text (or `{ meaning, problem }`), or the texts of known values in hex (`{ "01": "Yes" }`) |
| `fields` | A function of a primitive object's value that returns its fields (a field or a list); their positions count from the value's first byte, and may not go past it |
| `reference` | Its reference, in place of the option's |

Functions get a copy of the value. An error in a dictionary, or thrown by one of its functions,
names the tag (`tlv: DF21 > Signed: bytes [0, 2] go past the value's 1 byte`).

```js
import { Bits, toNumber } from "apdustudio";
import { tlv, values } from "apdustudio/decode";

// A made-up card's tags: objects of the private class (DFxx) and a template of its own (E1).
const MY_CARD = {
  tags: {
    "DF20": { name: "Counter", meaning: (v) => String(toNumber(v)) },
    "E1/50": "Record label",
    "DF21": {
      name: "Options",
      fields: (v) => {
        const b = new Bits(v);
        b.skip(1);
        return [b.field("Signed", 1, { 0: "No", 1: "Yes" })];
      },
    },
  },
  reference: "My card's specification, section 4",
};

const t = tlv(r.data, MY_CARD);
values(t); // by the dictionary's names
```

### Registered decoders

A registered decoder decodes every exchange: those typed by hand, and those sent by a `.apdu`
or a JavaScript script. It is a module that exports `decode(exchange, context)`:

```js
// mycards/decoder.js, in a library folder
import { Bits } from "apdustudio";

export function decode(exchange, context) {
  if (exchange.command[1] !== 0xB2 || context.sfi !== 0x03 || !exchange.data.length) return null;
  return record(exchange.data);
}
```

The module's own `decode` hides an import of the same name: `import * as decode from
"apdustudio/decode"` would make `decode.tlv` "not a function". Import its functions by name
(`import { tlv } from "apdustudio/decode"`), or the module under another name (`import * as dec`).

| `exchange` | Is |
|---|---|
| `target` | `"card"`, or `"reader"` for a CCID escape command |
| `command` | The command sent |
| `answer` | The whole answer |
| `data` | The answer without its status word (a reader's whole answer) |
| `sw` | The status word, such as `0x9000` (`undefined` for a reader) |

| `context` | Is |
|---|---|
| `reader`, `atr` | The reader, and the ATR of the card connected |
| `application` | The name (AID) of the application last selected (SELECT, P1 `04`), as bytes (`Uint8Array`), or `undefined` |
| `file` | The identifier or path of the file last selected (SELECT, P1 `00` to `09`), or `undefined`; selecting an application forgets it |
| `sfi`, `record`, `offset` | Where the command reads or writes, per ISO/IEC 7816-4: READ RECORD, UPDATE RECORD, APPEND RECORD, READ BINARY, UPDATE BINARY, WRITE BINARY |
| `state` | An object the decoder keeps from one exchange to the next, for each reader; a new connection empties it |

The context is the card's before the exchange: a SELECT's own answer is decoded with what was
selected before it. A SELECT counts when its status word is `9000` or `61xx`. An answer that
comes in parts (`61xx`, then GET RESPONSE) is decoded once, whole, with the command that asked
for it, when its last part arrives; its parts don't reach the decoders alone.

`decode` returns `null` (not its exchange), a field (positions in the answer's data), or
`{ command, answer }`, each a field or `null` (the command's positions in the command). Its
trees show in the detail: an answer's in place of the data's BER-TLV reading, a command's in a
section of their own.

- The decoders run in an engine and a thread of their own, each exchange once, when it arrives:
  64 MB of memory, 100 ms for each decoder on each exchange. One that throws, returns a wrong
  tree or passes its time has a field that says why, in red, in the detail.
- They read in their folders and the library folders; they don't send commands, ask questions
  or write files. Their `console` lines go to the exchanges, prefixed with their name.
- In the window, **Decoders** above the exchanges lists them: **Add decoder...**, **Remove**,
  **Reload** after editing one. Each change decodes the exchanges in the list again. They are
  kept in `ApduStudio.toml` (`decoders = [...]`).
- In a terminal, `--decoder MODULE` adds one, before those of the settings; `--no-decoders`
  leaves those out. Their trees go to the report and the log under the exchange, and to `--json`
  as `decoded` lines.

## `apdustudio/ui`

The script says what to ask; the window opens a dialog, the terminal asks a question, and a run
without a terminal takes `--param`.

| Function | Returns |
|---|---|
| `prompt(label, options?)` | A value of `options.type` (text by default), with the properties of [Parameters and questions](#parameters-and-questions) |
| `confirm(label, options?)` | `true` or `false` |
| `choose(label, choices, options?)` | The label chosen |
| `form(title, fields)` | Several values at once, in one dialog: `fields` describes them by name as `params` does, and the values come back by name |
| `progress(done, total, text?)` | Nothing: a bar in the Script panel, a line in the terminal, a JSON line |
| `show(value, options?)` | Nothing: shows a value (see below) |

`show(value, title)` or `show(value, { title, bytes })` shows bytes as a hex dump, a field as its
tree (with `bytes`, the bytes its positions count in), a list of objects as a table, another
object as its names and values, and the rest as text. In the window it is an entry of the
exchanges, shown in the detail (selected when the detail follows the run); in a terminal, text
in the report; with `--json`, a `show` line.

```js
const holder = form("Card holder", { name: { label: "Name" }, pin: { type: "hex", bytes: 4 } });
show(r.decoded, { title: "Record", bytes: r.data });
show(records.map((d, i) => ({ record: i + 1, data: d })), "Records");
```

`options.name` is the question's name for `--param NAME=VALUE`; by default, the label. Cancelling
a question in the window stops the run. A question nobody can answer (`--no-input`, or no
terminal) stops the run with its name: exit code 3.

```js
import { prompt, choose, progress } from "apdustudio/ui";
const pin = prompt("PIN", { name: "pin", type: "hex", bytes: 4 });
const app = choose("Application", ["Payment", "Transport"]);
for (let i = 0; i < records; i++) {
  progress(i, records, `record ${i + 1}`);
  // ...
}
```

## `apdustudio/fs`

Files, with permissions on Deno's model: a wrong path written by a person or an agent mustn't
overwrite anything.

| Access | Allowed without asking | Otherwise |
|---|---|---|
| Read | The script's folder, the library folders, the output folder, a file the person gives as a `file` parameter or answer (not the script's default when no one is asked, nor an agent's parameter) | `--allow-read PATH`; in the window, a question at the first access, remembered while the script is open |
| Write | The output folder: `--out DIR`, by default `out/` beside the script | `--allow-write PATH`; in the window, the same question |

A path allowed allows what it holds. A relative path is taken from the script's folder. Each
access appears in the exchanges and the report: "read keys.bin (1.2 KB)", "wrote out/fci.json
(310 bytes)".

| Function | Does |
|---|---|
| `readFile(path)` | A file's bytes |
| `readText(path)` | A text file's text (UTF-8) |
| `readJson(path)` | A JSON file's value |
| `writeFile(path, data)` | Writes bytes; returns the file's full path. Its folders are created |
| `writeText(path, text)` | Writes text (UTF-8); returns the full path |
| `appendText(path, text)` | Adds text at the end; returns the full path |
| `writeJson(path, value, indent = 2)` | Writes JSON: bytes as hex text, BigInts as their digits; returns the full path |
| `exists(path)` | Whether it exists |
| `list(path = ".")` | A folder's entries, `{ name, dir, size }`, sorted by name |
| `remove(path)` | Removes a file, or a folder and what it holds |
| `makeDir(path)` | Creates a folder, and those above it |
| `output(name?)` | A path in the output folder |
| `resolve(path)` | A path as the functions read it: full, from the script's folder |

```js
import { readFile, writeJson, output } from "apdustudio/fs";
const key = readFile("keys/kenc.bin");
writeJson(output("result.json"), { uid, challenge: r.data });
```

## `console`

`console.log`, `debug`, `info`, `warn` and `error` write in the exchanges and the report, between
the commands, as `format` writes values: bytes in hex. `warn` and `error` take the warning and
error colours; they don't fail the run.

```js
console.log("challenge", r.data); // challenge 01 02 03 04 05 06 07 08
```

`TextEncoder` and `TextDecoder` are there too, as on the web, for UTF-8 only: `new
TextEncoder().encode(s)` is `fromText(s)`, and `new TextDecoder().decode(b)` is `toText(b)`.

## Running

### In the window

- **Open** (Ctrl+O) takes `.js` files. The Script panel shows the script's description, its
  parameters, the library folders, and the steps of the run going on.
- **Run** (F5) asks the parameters, and the readers of a script with several, then runs the
  default function once per iteration. **Stop** (Esc) ends the run at once; a command on its way
  ends first. Step (F6) is for `.apdu` scripts.
- **Open in** opens the script in its editor (see [Editors](#editors)), at the line where the
  last run stopped. ApduStudio reads the script again when it is saved, and **Reload** reads it
  at once.
- **Save** doesn't apply: the script is edited in your editor.

### The console

The command line's **JS** mode evaluates JavaScript with the connected card, as a browser's
developer tools do with a page. **APDU** brings back the APDU command line.

```js
let r = reader().send("00 A4 04 00 06 F04150445501 00")
tlv.find(r.data, 0x84).value
const sig = rsa.public(caKey, certificate)
const records = await import("mycards/records.js")
```

- Enter evaluates; Shift+Enter starts a new line; ↑ and ↓ go through the entries.
- The functions of `apdustudio`, `apdustudio/crypto` and `apdustudio/ui` are globals, and the
  modules too, by name: `crypto`, `decode`, `ui`, `fs` (`decode.atr(...)`, `fs.readText(...)`).
  `import(...)` loads a library or a file, from the library folders or the open script's folder;
  with no script open, from the folder ApduStudio was started from, read-only or not (your home
  folder when that is `/`, as from Finder). An agent's `eval` starts from the same.
- The entry, its value and its `console` lines show in the exchanges, between the commands it
  sent; the log has them too. An error shows with its place.
- Variables and functions last from one entry to the next; `await` works at the top level.
  **Reset** starts a new console, as a change of the library folders does.
- An entry is a short run: its commands are judged as a script's, its questions and file
  permissions are asked, and Esc stops it. It uses the connected card (`reader()`): connect
  first, or its commands fail ("No card connection"); what doesn't send needs no card.

### In a terminal

```sh
apdustudio-cli run read-application.js --param aid=F04150445501 --lib ~/cards --json
```

| Option of `run` | Does |
|---|---|
| `--param NAME=VALUE` | A parameter's value, or a question's answer. Unused names are warned about |
| `--reader ALIAS=R` | The reader of an alias of `meta.readers` (see [Several readers](#several-readers)); `--reader R` keeps its meaning, the connected card's |
| `--lib DIR` | A library folder, before those of the settings (also for `.apdu` scripts, whose decoders import) |
| `--decoder MODULE` | A [registered decoder](#registered-decoders), before those of the settings (also for `.apdu` scripts): a file, from the current folder, or a module of the library folders |
| `--no-decoders` | Not the decoders of the settings |
| `--out DIR` | The output folder |
| `--allow-read PATH`, `--allow-write PATH` | Paths allowed beyond the defaults |
| `--no-input` | Never ask: what isn't given takes its default, else stops the run |
| `--json` | JSON lines instead of the report (also for `.apdu` scripts) |
| `--timeout SECONDS` | Stop the run after that time, a command the reader hasn't answered too (also for `.apdu` scripts) |
| `--watch` | Run again each time the script, or a module it imports, is saved (also for `.apdu` scripts); Ctrl+C ends |

With a terminal, a parameter without `--param` is asked, its default offered; without one (a
pipe, CI, an agent), it takes its default, and a parameter without default stops the run before
its first command (exit code 2).

The window's other options keep their meaning (`--reader`, `--iterations`, `--follow-up`,
`--log`, `--demo`...). `--no-atr-check` doesn't apply to JavaScript scripts, which check the ATR
themselves.

`--watch` is for writing a script beside a card: after each run, `apdustudio-cli` waits for the
script, or a module it imported, to be saved, and runs it again, connecting anew. The standard
error says what it waits for; Ctrl+C ends. `--log` holds the last run.

### Exit codes

| Code | Means |
|---|---|
| 0 | No command or check failed (warnings don't fail a run) |
| 1 | A command or a check failed (an `expect` that failed stops the run with this code) |
| 2 | The run couldn't start: no service, reader or card, a script file that can't be read, a `.apdu` script with a mistake, a parameter with no value |
| 3 | The script stopped on an error of its own, while it loads as while it runs: a syntax error, an import not found, no `export default`, an exception, a question with no answer, `--timeout` |
| 64 | A mistake in the command line |

### JSON lines

`--json` writes one JSON object per line on the standard output; questions and progress for
people go to the standard error. Bytes are hex text with spaces. Each object has a `type`:

| `type` | Fields | Written |
|---|---|---|
| `start` | `script`, `reader`, `atr` | Once connected |
| `script` | `description` | When the script has one |
| `exchange` | `iteration`, `number`, `step`, `target` (`card` or `reader`), `reader` (its alias, in a script with `meta.readers`), `command`, `plain` (when `send` gave one), `response`, `sw`, `ms` (as `took`), `round_trip_ms` (through a phone only: the whole time, the network included), `error`, `expected`, `verdict` (`passed`, `warning` or `failed`), `problem` | After each command |
| `decoded` | `iteration`, `number`, `by` (`the script`, or a decoder's name), `of` (`command` or `answer`: what the positions count in, the answer's data for an answer), `tree` (a [field](#fields), bytes in hex, a BigInt as its digits) | After the exchange, for each tree |
| `show` | `title`, `kind` (`bytes`, `tree`, `table`, `text`), `value` (hex; a tree; `{ columns, rows }`; text), `bytes` (a tree's) | `show()` |
| `amend` | `iteration`, `number`, `expected`, `verdict`, `problem` | When `.expect()` or `.check()` judges a command again |
| `check` | `passed`, `text` | After each `expect` |
| `message` | `level` (`log`, `info`, `warn`, `error`), `text` | `console` |
| `file` | `level` (`file`), `text` | Each file read or written |
| `progress` | `done`, `total`, `text` | `progress()` |
| `error` | `message`, `stack`, `file`, `line`, `column` (the script's errors); `message`, `exit` (a run that couldn't start) | On an error |
| `summary` | `commands`, `passed`, `warnings`, `failed`, `checks_failed`, `stopped` (why, or `null`), `exit` | At the end of every run, one that couldn't start too |
| `watch` | `changed` (the file saved) | With `--watch`, before each new run |

A field without a value is `null`: an exchange line has every field but `round_trip_ms`, which
only a phone's answer has (`response` and `sw` when there was an `error`; `target`, `command` as
written and `problem` alone for a command not sent, such as one to fill in). The fields may grow in later versions; a reader of these lines should
ignore those it doesn't know. `apdustudio-cli readers --json` writes a line per reader: `type`
(`reader`), `number`, `name`, `card` (`true`, `false`, or `null` when unknown), `atr`.

```json
{"type":"exchange","iteration":1,"number":1,"step":"Challenge","target":"card","reader":null,"command":"00 84 00 00 08","plain":null,"response":"01 02 03 04 05 06 07 08 90 00","sw":"9000","ms":3.2,"error":null,"expected":null,"verdict":"passed","problem":null}
{"type":"summary","commands":1,"passed":1,"warnings":0,"failed":0,"checks_failed":0,"stopped":null,"exit":0}
```

## Errors

An error names its file, line and column, with the stack of the script's own frames: in the
exchanges and the Script panel in the window, on the standard error (or as an `error` JSON line)
in a terminal. A wrong call says what was expected:

```text
TypeError: send: unknown option "expected" (this version knows step, expect, followUp, plain, decode)
    at main (read.js:12:8)
RangeError: P1 isn't a byte: 256
```

## Limits

| Limit | Value |
|---|---|
| Memory of a run's engine | 256 MB |
| JavaScript stack | 8 MB |
| Registered decoders | 64 MB for their engine; 100 ms for each decoder on each exchange |
| A decoded tree | 10,000 fields, 64 levels; the detail, the report and the log show 8 |
| Time | None in the window (Stop ends a run); `--timeout` in a terminal |

## Editors

```sh
apdustudio-cli init [DIR] [--lib LIB]...
```

writes `apdustudio.d.ts` and, if there is none, a `jsconfig.json` into DIR (by default the
current folder). VS Code then completes the API and, with `// @ts-check` at the top of a script,
checks it. With `--lib`, `jsconfig.json` maps the imports that aren't files to the library
folders (`compilerOptions.paths`), as ApduStudio looks them up, so the libraries' modules are
completed and checked too; a `jsconfig.json` already there is kept, and `init` says what to add
to it. TypeScript itself isn't run: write JavaScript, with JSDoc types where they help.

In the window, a script opens in:

1. the program chosen under **Editor** in the Script panel (**Choose...**; **Default** forgets
   it), kept in `ApduStudio.toml`;
2. else Visual Studio Code: `code` on the PATH, or where its installers put it;
3. else Notepad on Windows, the text editor on macOS (`open -t`), the desktop's application on
   Linux (`xdg-open`).

Never Windows' own action for `.js` files: it runs them (Windows Script Host).

| Editor | Goes to the line with |
|---|---|
| Visual Studio Code, VSCodium, Cursor, Windsurf | `-g file:line:column` |
| Sublime Text, Zed | `file:line:column` |
| Notepad++ | `-nLINE -cCOLUMN file` |
| IntelliJ IDEA, WebStorm, PyCharm, Rider, CLion, RustRover, GoLand, PhpStorm | `--line L --column C file` |
| Others, Notepad among them | The file only |

## Libraries

A library is a folder of modules: GlobalPlatform, Calypso, DESFire, IAS-ECC, EMV are the
libraries' work, not ApduStudio's.

```js
import { selectApplication } from "./common.js"; // beside the script
import { record } from "mycards/records.js";     // in a library folder
```

[examples/js/lib/demo/](../examples/js/lib/demo/) is one, for the demo card (`--demo`): a module
of its commands (`card.js`), a tag dictionary (`tags.js`), a registered decoder (`decoder.js`)
and the reading command it declares (`apdustudio.json`). `examples/js/use-library.js` imports
it as `demo/card.js`:

```sh
apdustudio-cli run examples/js/use-library.js --demo --lib examples/js/lib \
  --decoder examples/js/lib/demo/decoder.js
```

- A relative import (`./`, `../`) is taken from the importing module's folder; `.js` and
  `/index.js` may be left out.
- Any other name is looked up in the library folders, in order: `--lib DIR` first, then the
  folders set in the window's Script panel (kept in `ApduStudio.toml` as
  `libraries = [...]`).
- A library imports `apdustudio` and its modules as a script does.
- The imports at the top of a module are part of the code and need no permission. An
  `import()` made while the code runs (in the console, say) reads as the script does, as in
  Deno: in its folder, the library folders and the places allowed (`--allow-read`, or the
  person's answer in the window).

### Reading commands

An agent working over MCP sends reading commands at once and waits for the person's approval
for the others (see the README's [Agents (MCP)](../README.md#agents-mcp)). The interindustry
class's reading commands are known; a library declares its cards' own in an `apdustudio.json`,
at the top of a library folder or in one of its direct subfolders:

```json
{
  "reading": [
    { "command": "84 B2", "name": "READ RECORD (84 B2)" },
    { "command": "80 CA DF ??", "name": "GET DATA of the DFxx tags" }
  ]
}
```

- `command` gives two to four header bytes: CLA, INS, P1, P2. `?` stands for any hex digit,
  except in INS.
- `name` names the command for the person and the agent; by default, its bytes and the
  library's folder.
- Declare only commands that read. An agent sends them without asking once the person trusts
  them: when the window asks the approval of one of them, a box trusts what the library
  declares, and the settings keep it (`trusted_reading`). Until then they are asked like any
  other command, and refused without the window. An agent can write the file: this is why.
- A declaration can't cover the interindustry classes (`00` to `1F`, `40` to `7F`) or class
  `FF`: ISO/IEC 7816-4 and PC/SC say which of their commands read. Nor is `out/` read, where
  scripts write.
- A file with a mistake declares nothing; the `readers` tool says what is wrong, and which
  declarations aren't trusted yet.
