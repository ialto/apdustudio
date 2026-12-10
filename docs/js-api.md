# JavaScript scripts: reference

The API of ApduStudio's JavaScript scripts, version 1 (ApduStudio 1.2.0). `apdustudio.d.ts`
declares the same API with types: `apdustudio-cli init` writes it beside your scripts (see
[Editors](#editors)). The reasons behind it are in [js-scripts.md](js-scripts.md).

- [A script](#a-script)
- [`apdustudio`](#apdustudio): bytes, TLV, the card, checks
- [`apdustudio/crypto`](#apdustudiocrypto): random, ciphers, MACs, hashes
- [`apdustudio/ui`](#apdustudioui): questions, progress
- [`apdustudio/fs`](#apdustudiofs): files
- [`console`](#console)
- [Running](#running): the window, the terminal, JSON lines, exit codes
- [Errors](#errors), [Limits](#limits), [Editors](#editors), [Libraries](#libraries)

## A script

A script is an ES module (`.js` or `.mjs`), run by QuickJS. Its calls are synchronous: `send`
returns the answer, `prompt` the value typed. There are no timers; `sleep(ms)` waits.

```js
// @ts-check
import { reader, apdu, step, expect, hex } from "apdustudio";
import { writeJson, output } from "apdustudio/fs";

export const meta = { description: "Reads the FCI of an application", api: 1 };

export const params = {
  aid: { label: "Application identifier (AID)", type: "hex", minBytes: 5, maxBytes: 16, default: "A0 00 00 00 04 10 10" },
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
| `meta` | no | `description`, shown in the Script panel and the report; `api`, the API version the script is written for: a script for a newer API is refused, with a word on why |
| `params` | no | The parameters, asked before the run (see [Parameters and questions](#parameters-and-questions)) |
| `default` | yes | The function a run calls, once per iteration, with the parameters' values by name. It may be `async`: ApduStudio waits for it |

- The module's top level runs when it is loaded: imports and declarations. A command, a question
  or a file there is refused, with an error that says to move it into the default function.
- `meta` and `params` are read when the script is opened, so the window shows them before a run.
- The script uses the connected card: connect first, in the window or with `--reader`.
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
| `tlv.parse(b)` | The objects: `{ tag, tagBytes, length, value, children? }`. `tag` is a number (`0x84`, `0x9F38`); a constructed object's `children` are its objects. Padding (`00`, `FF`) between objects is skipped |
| `tlv.find(b, tag)` | The first object with `tag` (a number or its bytes) at any depth, or `undefined`. `b` is bytes or objects already parsed |
| `tlv.build(tag, ...value)` | An object, with its length; the value is bytes, or objects built before |

```js
const fci = tlv.parse(r.data);
const name = tlv.find(fci, 0x84)?.value;
tlv.build(0x6F, tlv.build(0x84, aid), tlv.build(0xA5));
```

### The card

| Function | Does |
|---|---|
| `reader()` | The connected card, a `Reader` |
| `apdu(cla, ins, p1, p2, data?, le?)` | A command: data (bytes or `null`) and Le (up to 65,536) are optional; short or extended as their lengths need, Le 256 (or 65,536) written `00` |
| `step(text)` | Describes the commands that follow, as `step:` does in `.apdu` scripts: in the report, the exchanges and the Script panel |
| `sleep(ms)` | Waits; Stop ends the wait |
| `where()` | Where the script is: `"read.js:12:5"` |

A `Reader` has:

| Member | Does |
|---|---|
| `send(command, options?)` | Sends a command to the card, and returns its `Response` |
| `control(command, options?)` | Sends a CCID escape command to the reader (as the window's **CCID escape** does), and returns its `Response` |
| `atr` | The card's ATR |
| `name` | The reader's name |

`options`:

| Option | Means |
|---|---|
| `step` | The command's description, as `step()` |
| `expect` | Its expected answer, as `.expect()`: a mismatch fails the command and stops the run |
| `followUp` | Send GET RESPONSE after `61xx` and the command again after `6Cxx`. By default, the window's **Follow 61xx / 6Cxx** box, or `--follow-up` |

Each command is judged, counted and reported as a `.apdu` script's: a command with nothing
expected is judged by its status word's ISO/IEC 7816-4 category (`9000` and `61xx` pass, `62xx`
and `63xx` warn, `64xx` to `6Fxx` fail). A command that gets no answer (the card removed, a
transmission error) throws an `ExchangeError`: the run stops.

A `Response` has:

| Member | Is |
|---|---|
| `number` | Its number in this iteration, the report's `[n]` |
| `command` | The command sent |
| `bytes` | The whole answer, status word included |
| `data` | The answer without its status word (a reader's whole answer) |
| `sw`, `sw1`, `sw2` | The status word, such as `0x9000`, and its bytes (`undefined` for a reader's answer) |
| `ok` | The status word is in the normal processing category (`9000`, `61xx`) |
| `took` | How long it took, in milliseconds |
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

## `apdustudio/ui`

The script says what to ask; the window opens a dialog, the terminal asks a question, and a run
without a terminal takes `--param`.

| Function | Returns |
|---|---|
| `prompt(label, options?)` | A value of `options.type` (text by default), with the properties of [Parameters and questions](#parameters-and-questions) |
| `confirm(label, options?)` | `true` or `false` |
| `choose(label, choices, options?)` | The label chosen |
| `progress(done, total, text?)` | Nothing: a bar in the Script panel, a line in the terminal, a JSON line |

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
| Read | The script's folder, the library folders, the output folder, a file given as a `file` parameter or answer | `--allow-read PATH`; in the window, a question at the first access, remembered while the script is open |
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

## Running

### In the window

- **Open** (Ctrl+O) takes `.js` files. The Script panel shows the script's description, its
  parameters, the library folders, and the steps of the run going on.
- **Run** (F5) asks the parameters, then runs the default function once per iteration. **Stop**
  (Esc) ends the run at once; a command on its way ends first. Step (F6) is for `.apdu` scripts.
- **Open in** opens the script in its editor (see [Editors](#editors)), at the line where the
  last run stopped. ApduStudio reads the script again when it is saved, and **Reload** reads it
  at once.
- **Save** doesn't apply: the script is edited in your editor.

### In a terminal

```sh
apdustudio-cli run read-application.js --param aid=A0000000041010 --lib ~/cards --json
```

| Option of `run` | Does |
|---|---|
| `--param NAME=VALUE` | A parameter's value, or a question's answer. Unused names are warned about |
| `--lib DIR` | A library folder, before those of the settings |
| `--out DIR` | The output folder |
| `--allow-read PATH`, `--allow-write PATH` | Paths allowed beyond the defaults |
| `--no-input` | Never ask: what isn't given takes its default, else stops the run |
| `--json` | JSON lines instead of the report (also for `.apdu` scripts) |
| `--timeout SECONDS` | Stop the run after that time (also for `.apdu` scripts) |

With a terminal, a parameter without `--param` is asked, its default offered; without one (a
pipe, CI, an agent), it takes its default, and a parameter without default stops the run before
its first command (exit code 2).

The window's other options keep their meaning (`--reader`, `--iterations`, `--follow-up`,
`--log`, `--demo`...). `--no-atr-check` doesn't apply to JavaScript scripts, which check the ATR
themselves.

### Exit codes

| Code | Means |
|---|---|
| 0 | No command or check failed (warnings don't fail a run) |
| 1 | A command or a check failed (an `expect` that failed stops the run with this code) |
| 2 | The run couldn't start: no service, reader or card, an unreadable script, a mistake in it, a parameter with no value |
| 3 | The script stopped on an error of its own: an exception, a question with no answer, `--timeout` |
| 64 | A mistake in the command line |

### JSON lines

`--json` writes one JSON object per line on the standard output; questions and progress for
people go to the standard error. Bytes are hex text with spaces. Each object has a `type`:

| `type` | Fields | Written |
|---|---|---|
| `start` | `script`, `reader`, `atr` | Once connected |
| `script` | `description` | When the script has one |
| `exchange` | `iteration`, `number`, `step`, `target` (`card` or `reader`), `command`, `response`, `sw`, `ms`, `error`, `expected`, `verdict` (`passed`, `warning` or `failed`), `problem` | After each command |
| `amend` | `iteration`, `number`, `expected`, `verdict`, `problem` | When `.expect()` or `.check()` judges a command again |
| `check` | `passed`, `text` | After each `expect` |
| `message` | `level` (`log`, `info`, `warn`, `error`), `text` | `console` |
| `file` | `level` (`file`), `text` | Each file read or written |
| `progress` | `done`, `total`, `text` | `progress()` |
| `error` | `message`, `stack`, `file`, `line`, `column` (the script's errors); `message`, `exit` (a run that couldn't start) | On an error |
| `summary` | `commands`, `passed`, `warnings`, `failed`, `checks_failed`, `stopped` (why, or `null`), `exit` | At the end |

A field without a value is `null` (`response` and `sw` when there was an `error`, `step` without
one). The fields may grow in later versions; a reader of these lines should ignore those it
doesn't know.

```json
{"type":"exchange","iteration":1,"number":1,"step":"Challenge","target":"card","command":"00 84 00 00 08","response":"01 02 03 04 05 06 07 08 90 00","sw":"9000","ms":3.2,"expected":null,"verdict":"passed","problem":null}
{"type":"summary","commands":1,"passed":1,"warnings":0,"failed":0,"checks_failed":0,"stopped":null,"exit":0}
```

## Errors

An error names its file, line and column, with the stack of the script's own frames: in the
exchanges and the Script panel in the window, on the standard error (or as an `error` JSON line)
in a terminal. A wrong call says what was expected:

```text
TypeError: send: unknown option "expected" (this version knows step, expect, followUp)
    at main (read.js:12:8)
RangeError: P1 isn't a byte: 256
```

## Limits

| Limit | Value |
|---|---|
| Memory of a run's engine | 256 MB |
| JavaScript stack | 8 MB |
| Time | None in the window (Stop ends a run); `--timeout` in a terminal |

## Editors

```sh
apdustudio-cli init [DIR]
```

writes `apdustudio.d.ts` and, if there is none, a `jsconfig.json` into DIR (by default the
current folder). VS Code then completes the API and, with `// @ts-check` at the top of a script,
checks it. TypeScript itself isn't run: write JavaScript, with JSDoc types where they help.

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
import { selectApplication } from "./common.js";     // beside the script
import { environment } from "calypso/intercode.js"; // in a library folder
```

- A relative import (`./`, `../`) is taken from the importing module's folder; `.js` and
  `/index.js` may be left out.
- Any other name is looked up in the library folders, in order: `--lib DIR` first, then the
  folders set in the window's Script panel (kept in `ApduStudio.toml` as `library = "DIR"`
  lines).
- A library imports `apdustudio` and its modules as a script does.
