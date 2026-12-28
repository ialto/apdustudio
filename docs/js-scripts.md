# JavaScript scripts: design

Design of 2026-12-10. ApduStudio 1.2.0 implements all of it: [js-api.md](js-api.md),
`apdustudio.d.ts` and the README's "Agents (MCP)" are the reference of what exists, and
[What 1.2.0 implements](#what-120-implements) says where it departs from this design.

## Why

A `.apdu` script is a fixed list of commands for one reader. No command can use an earlier
answer, a value computed on the host or a second reader, so no protocol with a random challenge
can be scripted: a mutual authentication, a secure channel, a card working with a SAM.

JavaScript scripts fill that gap. ApduStudio is meant for developers, who will often have AI
agents write their scripts.

Goals:

- Scripts that drive the exchanges with one card or several, build commands from earlier answers
  and check the results.
- Cryptography computed on the host, or by another card (a SAM).
- Structures decoded down to the bit (Intercode, for example), in scripts and in the window.
- Interaction with the user: messages, parameters, questions, progress, views.
- Files: certificates, keys and test data read, results written.
- The same script in the window and in `apdustudio-cli`, with the same result, report and log.

Not goals:

- Knowing cards: see the rule below.
- Production cards. Keys and secrets may appear in scripts, on screen and in the log.
- Node.js or browser compatibility, npm packages, a package manager.
- A JavaScript debugger. Step still goes one command at a time.
- The network (see "Later").
- Publishing libraries in repositories open to everyone: out of scope for now.

## The rule: ApduStudio is generic, cards live in libraries

ApduStudio's executable holds only what serves every card. Everything named after a card, an
application or a sector's standard is written in JavaScript, in libraries kept outside this
repository.

| In ApduStudio (Rust) | In libraries (JavaScript) |
|---|---|
| Readers and exchanges: transmit, CCID escape, ATR, T=0's 61xx and 6Cxx, several readers | GlobalPlatform (SCP02, SCP03), ISO/IEC 7816-4 secure messaging |
| Cryptographic primitives, with keys as raw components or SPKI and PKCS#8 | MIFARE DESFire, Calypso, IAS-ECC, EMV... |
| Bytes, bits (read and written), hex, base64, BER-TLV and DER | Intercode and EN 1545, X.509 and CV certificates, key derivations |
| The JavaScript engine and its modules, files, the user's interaction | Decoders for these cards' commands, status words, tags and records |
| The decoded tree and its display | |
| ISO/IEC 7816 and PC/SC part 3 decoding, already there | |

ISO/IEC 7816 stays in Rust: every card shares it, and it decodes the exchanges typed by hand
when no library is loaded. Today the Rust code knows nothing else.

A library lives in a repository of its own.

## Overview

- Two kinds of scripts. `.apdu` stays as it is (format 1), for fixed sequences. `.js`, an ES
  module, covers the rest. Both open, run and stop the same way, in the window and in
  `apdustudio-cli`; Step (F6) is for `.apdu` (see What 1.2.0 implements).
- A JavaScript run has a thread and an engine of its own. Its calls are synchronous: `send`
  returns the answer, `prompt` the value typed. Exchanges with a card are sequential by nature,
  and a forgotten `await`, a classic mistake of people and agents alike, would send commands
  out of order.
- The script says what to show or ask, ApduStudio decides how: the window, the terminal or a run
  without a terminal each render it their way. A script never draws.
- Libraries are imported like any module, from folders the settings and the command line name.

## The engine

QuickJS, through the [`rquickjs`](https://crates.io/crates/rquickjs) crate (0.15).

- ES2023 modules and BigInt. An interrupt hook, so Stop ends a script at once, even in a loop,
  and a memory limit.
- Its cost, estimated: 1 to 2 MB more with the cryptography, on today's 5.7 MB executable.
  QuickJS is written in C: the three builds already have a C compiler, which Rust uses to link
  on Linux and macOS; on Windows, MSVC's.
- Weighed and left, for our needs: Boa (pure Rust; QuickJS, older, was preferred), Rhai (a
  scripting language for Rust programs, less known than JavaScript), Lua (light, less familiar),
  Python (its interpreter would have to ship beside the program), V8 through Deno (tens of MB).
- No timers (`setTimeout`): `sleep(ms)` waits.
- Limits: 256 MB of memory for a run's engine; 64 MB for the registered decoders' engine, and
  100 ms for each exchange they decode. They are constants; settings may adjust them later. A run has no time
  limit, since Stop ends it in the window; in a terminal, `--timeout SECONDS` sets one.

## A script

```js
// read-record.js: reads a card's record and saves it (a made-up record).
import { reader, apdu, step, expect } from "apdustudio";
import { writeJson, output } from "apdustudio/fs";
import { record } from "mycards/records.js"; // a library, not part of ApduStudio

export const meta = {
  description: "Reads a record",
  api: 1, // the version of the API it was written for
};

export const params = {
  aid: { label: "Application", type: "hex", default: "F0 41 50 44 55 01" },
};

export default function ({ aid }) {
  const card = reader();
  step("Select the application");
  card.send(apdu(0x00, 0xA4, 0x04, 0x00, aid)).expect("90 00");
  step("Read the record");
  const r = card.send(apdu(0x00, 0xB2, 0x01, 0x1C, null, 0x04), { decode: record });
  r.expect("90 00");
  expect(r.values.Version).toBe(1);
  writeJson(output("record.json"), r.values);
}
```

- `meta` and `params` are read before the run: the window shows the parameters' form. The
  default export then runs with their values.
- The module's top level runs when it is loaded: imports and declarations. A card or a question
  there is refused, with an error that says to move it into the default function.
- Without `meta.readers` (see "Several readers"), the script uses the connected card. In the
  window, when that card was taken out, changed or activated again on a phone, Run connects
  again first to the card in the reader, so `reader()` gives the card there, its ATR included;
  with no card, the run doesn't start.
- A script checks the ATR itself when it needs to: `expect(card.atr).toMatch("3B 8? *")`.

## The API

Five modules, `apdustudio` (readers, exchanges, steps, bytes, checks), `apdustudio/crypto`,
`apdustudio/decode`, `apdustudio/ui` and `apdustudio/fs`, and one global, `console`.

### Bytes and bits

Bytes are `Uint8Array`s. `bytes()` builds them from hex text (spaces ignored, as in `.apdu`
scripts), numbers, arrays and other bytes; `hex()` writes them back.

```js
const select = bytes("00 A4 04 00", aid.length, aid);
hex(select); // "00 A4 04 00 06 F0 41 50 44 55 01"
```

- `concat`, `xor`, `equal`, `zeros(n)`; numbers to and from bytes, big-endian or little-endian;
  base64; BigInt for long integers.
- `tlv.parse`, `tlv.find`, `tlv.build`: BER-TLV and DER.
- `Bits` reads a bit string field by field (`read(n)`, `field(name, n)`), `BitWriter` writes one
  (`write(value, n)`, `bytes()`): decoding a record, and encoding it again.

### Readers and exchanges

```js
const card = reader();
const r = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8));
r.data; // the answer's data, without the status word
r.sw;   // 0x9000
r.ok;   // the status word is in ISO/IEC 7816-4's normal processing category
r.expect("90 00"); // throws if the answer doesn't match, else returns r
r.check("90 00");  // counts a mismatch as a failure and goes on: true or false
```

- `apdu(cla, ins, p1, p2, data?, le?)` builds a command, short or extended as its lengths need.
- `send(command, options)` takes `step` (its description), `expect` (as `.expect()`), `decode`
  (see "Decoded structures"), `plain` (the clear command a secure channel wraps: the detail
  shows it beside the wrapped one, which can't be decoded) and `followUp` (61xx and 6Cxx; by
  default, the window's box).
- Expected answers are written as in `.apdu` scripts: `?` matches any hex digit, a final `*`
  ends the comparison. A command sent with nothing expected is judged by its status word's
  category, as in `.apdu` scripts.
- `control(bytes, code?)` sends a CCID escape command; `atr`, `name`; `reconnect({ share,
  protocol, disposition })`, `disconnect(disposition)`.
- `step(text)` describes the next commands, as `step:` does; `sleep(ms)`.

### Checks

```js
expect(r.values.Version).toBe(1);
expect(r.data).toEqual(bytes("6F 1A 84 08"));
expect.soft(counter).toBeGreaterThan(0);
```

The matchers are Jest's and Vitest's that a card needs: `toBe`, `toEqual` (bytes compared
byte by byte), `toMatch` (an expected answer's pattern, or a RegExp), `toBeGreaterThan` and the
like, `toBeTruthy`. `expect` throws: the run stops and counts a failure, since a script that
went on after a wrong answer would compute on wrong data. `expect.soft` counts it and goes on.
Both appear in the exchanges and the report.

### Cryptography (`apdustudio/crypto`)

Primitives only. Session keys, derivations and secure channels are the libraries' work.

| Kind | Functions |
|---|---|
| Random | `random(n)` |
| Block ciphers | DES, TDES (2 and 3 keys), AES-128/192/256; ECB, CBC; the caller pads |
| Padding | ISO/IEC 9797-1 methods 1 and 2, PKCS#7 |
| MACs | CMAC (AES, TDES), ISO/IEC 9797-1 algorithms 1 and 3 (retail MAC), HMAC |
| Hashes | SHA-1, SHA-224, SHA-256, SHA-384, SHA-512 |
| RSA | key generation, raw operation, PKCS#1 v1.5 and PSS signatures, OAEP |
| Elliptic curves | key generation, ECDH, ECDSA; NIST P-256, P-384, P-521, brainpoolP256r1, brainpoolP384r1 |
| Keys | raw components, SPKI, PKCS#8 |

```js
import { aes, cmac, random } from "apdustudio/crypto";
const challenge = random(8);
const mac = cmac.aes(key, data);
const encrypted = aes.cbc.encrypt(key, iv, padded);
```

They come from RustCrypto's crates: `des`, `aes`, `sha1`, `sha2`, `rsa`, and for the curves
`p256`, `p384`, `p521`, `bp256` and `bp384` (with arithmetic and ECDSA). The tests cover the
Brainpool curves as well as NIST's.

### Decoded structures (`apdustudio/decode`)

A decoded structure is a tree of fields, the same for the decoders built into ApduStudio and
for the libraries'. It is a plain JavaScript object:

```ts
interface Field {
  name: string;
  value?: number | bigint | string | boolean | Uint8Array; // the raw value
  meaning?: string;          // what it means, as shown
  bytes?: [number, number];  // where it lies: first byte and length
  bits?: [number, number];   // or, for a bit field, first bit and length
  reference?: string;        // the clause of the standard that defines it
  problem?: string;          // why the bytes break the standard
  children?: Field[];
}
```

- A decoder is a function from bytes to a `Field`. A library writes it with `Bits`:
  ```js
  export function record(data) {
    const b = new Bits(data);
    return { name: "Record", children: [b.field("Version", 4), ...] };
  }
  ```
- `send(command, { decode })` attaches the tree to the exchange: `r.decoded` is the tree,
  `r.values` the same values as a plain object by name (`r.values.Version`). The
  detail shows the tree.
- The built-in decoders are exposed in the same form: `atr(bytes)`, `command(bytes)`,
  `response(bytes)`, `tlv(bytes)`. A library extends `tlv` with its own tag dictionary rather
  than reading BER-TLV again.
- **Registered decoders** decode every exchange, also those typed by hand or sent by a `.apdu`
  script. The settings name their modules, which export `decode(exchange, context)`,
  returning a `Field` or `null`. The context holds what ISO/IEC 7816-4 tells: the reader and
  its ATR, the application and the file last selected, the SFI of a READ RECORD or READ BINARY.
  It also holds a `state` object the library may keep from one exchange to the next, for each
  reader. These decoders run in an engine and a thread of their own. An exchange is decoded
  once, when it arrives. A decoder that throws or passes its limits (see "The engine") is left
  out, and the detail says so.
- The detail shows a tree with its bit fields, their bits counted ("bits 12 to 25").
  Hovering a field highlights its bytes or bits in the dump, and keeps the Copy tooltip of
  version 1.1.0. **Copy detail**, the log and `--json` write the same tree.

### The user (`apdustudio/ui`, `console`)

| From JavaScript | Window | Terminal | No terminal (CI, agent) |
|---|---|---|---|
| `console.log`, `info`, `warn`, `error` | Notes in the exchanges, between the commands; bytes in hex | Coloured text | Text, or JSON lines with `--json` |
| `params` | A form before the run, last values remembered | `--param name=value`, else a question | `--param`, else the default, else no run |
| `prompt`, `confirm`, `choose`, `form` | A dialog, with its checks (hex, length, choices) | A question | As `params`, through their `name` |
| `progress(done, total, text?)` | A bar in the script's state | A progress line | JSON lines with `--json` |
| `show(value, title?)` | A view: hex dump, decoded tree, table | Text | Text or JSON |
| `openFile`, `saveFile` | The system's dialog | A question | `--param` |

- Parameters and questions share their types: `text`, `hex` (`bytes`, `minBytes`, `maxBytes`),
  `number` (`min`, `max`), `boolean`, `choice` (`choices`), `file`. A `hex` value reaches the
  script as bytes, a `file` as a path it may read.
- Parameters, all asked before the first command, cover what is known beforehand.
  Questions during the run are for what depends on the card's answers: an application among those
  found, for example. They are the modern form of the placeholders of `.apdu` scripts
  (`<PIN, 4 bytes>`).
- A question that a run without a terminal can't answer stops it, with its name.

### Files (`apdustudio/fs`)

Permissions on Deno's model. Scripts are often written by agents or shared between teams: a
wrong path mustn't be able to overwrite anything.

| Access | Without asking | Otherwise |
|---|---|---|
| Read | The script's folder, the library folders, a file given as a parameter or chosen in a dialog | `--allow-read PATH`; in the window, a question at the first access, remembered for this script |
| Write | The output folder (`--out DIR`; by default `out/` beside the script), a file chosen in a save dialog | `--allow-write PATH`; the same question |

- `readFile` (bytes), `readText`, `readJson`, `writeFile`, `writeText`, `writeJson`,
  `appendText`, `exists`, `list`. A relative path is taken from the script's folder;
  `output(name)` gives a path in the output folder.
- Each access is noted in the exchanges and the log: "read keys.pem (1.2 KB)", "wrote
  record.json (2 KB)".

### Several readers

```js
export const meta = { readers: ["card", "sam"] };

export default function () {
  const card = reader("card");
  const sam = reader("sam");
  const challenge = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  const cryptogram = sam.send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00").data;
  card.send(apdu(0x00, 0x82, 0x00, 0x00, cryptogram)).expect("90 00");
}
```

- `meta.readers` names the readers by alias. Before the run, the window asks which reader each
  alias is, and remembers the answer for this script; the command line says it with
  `--reader card=Contactless --reader sam=2`.
- Each reader is connected at the start, with the window's share mode and protocol, and
  disconnected at the end as `--disconnect` says. The connection bar stays the first reader's.
  The exchanges show each command's alias.

## Running a script

### In the window

- Open (Ctrl+O) takes `.js` too. For a JavaScript script, the Script panel shows its
  description, its parameters and its steps as they run, instead of the list of commands.
  The script is edited in the developer's editor: ApduStudio reloads it when it is saved, and
  **Open in editor** opens it.
- Run (F5) asks the parameters, then the readers, and runs. Step (F6) runs up to
  the next command and shows it before sending it; Step again sends it. Stop (Esc) interrupts
  at once; a command already sent finishes first. Iterations call the default function again.
- An error shows its message and the stack; each `file:line` opens the editor at that line.

### In a terminal

```sh
apdustudio-cli run read-record.js --param aid=F04150445501 --lib ~/cards --json
```

| New option of `run` | Does |
|---|---|
| `--param NAME=VALUE` | A parameter's value, or a question's answer |
| `--reader ALIAS=R` | The reader of an alias; `--reader R` keeps its meaning |
| `--lib DIR` | A library folder, before those of the settings |
| `--out DIR` | The output folder |
| `--allow-read PATH`, `--allow-write PATH` | Files allowed beyond the defaults |
| `--json` | The report as JSON lines: exchanges, messages, checks, files, summary |
| `--no-input` | Never ask: what isn't given stops the run |
| `--timeout SECONDS` | Stop the run after that time, a command the reader hasn't answered too |
| `--watch` | Run again each time the script or one of its modules is saved |

The exit codes stay, and one is added: **3**, the script stopped on an error of its own (an
exception, a question with no answer, `--timeout`).

### The report and the log

The layout of `.apdu` runs, with the steps, the messages, the checks, the file accesses and the
decoded trees added. `--json` writes one object per line (`{"type": "exchange", ...}`), with a
schema in the reference.

## For developers and their agents

- `apdustudio.d.ts`: the whole API, typed, with doc comments. `apdustudio-cli init [DIR]` writes
  it with a `jsconfig.json`, so VS Code completes and checks scripts (`// @ts-check`), and with
  `--lib DIR` the libraries' modules they import.
  TypeScript isn't run: QuickJS doesn't read it, and JSDoc types with the `.d.ts` give the checks.
- `docs/js-api.md`, the reference, with an example for each function; `examples/js/`, generic
  examples (ISO/IEC 7816-4 only) that run with `--demo`.
- Errors give the file, line and column, and the stack. A wrong parameter or API call says
  what was expected.
- `--json`, the exit codes and `--no-input` for agents running scripts; `--watch` while writing one.
- An interactive console in the window, connected to the readers, beside the APDU command line,
  as in a browser's developer tools.
- An MCP server, for agents working with a card in a session that stays open: see below.

## Agents over MCP

An agent (Claude Code, Claude Desktop, any MCP client) works with the card in a reader through
ApduStudio's tools, in a session that stays open between its calls, under the person's eyes.

Why: `apdustudio-cli run --json` already lets an agent with a terminal run scripts, and it suits
test campaigns. But each call connects, runs and disconnects: the selected application and the
card's state are lost, and each probe needs a script file. Exploring a card in a dialogue
("which applications? why does this READ fail?") and writing a library against a real card
need a session that stays open; an assistant without a terminal needs tools.

| Tool | Does |
|---|---|
| `readers` | The readers, and the card in each, with its ATR and what a phone told of it |
| `connect`, `disconnect` | A reader, with the share mode and protocol; the card left, reset or unpowered |
| `send` | One command: the answer, its status word and its ISO/IEC 7816 decoding |
| `describe` | A script's description and parameters |
| `run` | A `.apdu` or `.js` script with its parameters: the summary, and the exchanges as `--json` writes them |
| `eval` | JavaScript in the session's engine, with the libraries, as the interactive console has |
| `exchanges` | The session's exchanges, from a given one |

The tools stay generic, as the rest of ApduStudio: cards live in the libraries, which the agent
uses through `run` and `eval`.

Where it runs:

- `apdustudio-cli mcp` serves MCP on its standard input and output, as MCP clients start local
  servers.
- When the window is open, it attaches to it through a local channel (a named pipe, a Unix
  socket; never the network). The window holds the readers; its exchanges show the agent's
  commands as they go; Stop (Esc) interrupts the agent's command or script; the person answers
  its questions and approvals. Without the window, `apdustudio-cli mcp` holds the readers
  itself, and what needs the person is refused.

Safety, on the files' model:

- Reading only, by default. Commands that read go: SELECT, READ BINARY, READ RECORD, GET DATA,
  GET CHALLENGE and GET RESPONSE in the interindustry class. Any other command (one that writes,
  verifies a PIN or authenticates, whose counters can block a card, or of a proprietary class)
  waits for the person's approval in the window, for this command or for the session. Without
  the window, only reading commands go, unless `--allow "80 60"` (those of a pattern) or
  `--dangerously-allow-all-commands` says otherwise.
- A script the agent runs keeps its permissions: the files it reads or writes beyond the
  defaults are asked in the window, as for the person's own runs.
- What goes through the tools reaches the agent's model: commands, answers, and the keys a
  script prints. The reference says so: the person answers for the cards they use and for what
  they have the agent do with them.

In the code: MCP is JSON-RPC, one message per line. It is served over the session and the
runner that exist, by hand (no asynchronous runtime) or with the official Rust SDK (`rmcp`) if
its cost, with `tokio`, is acceptable: to be measured, as the engine's cost was.

## In the code

- New modules: `js/` (the engine, the module loader, the API's bindings), `crypto.rs`; `Bits`
  is JavaScript, in `js/lib/apdustudio.js`.
- The script's thread sends requests (a command, a question, a message, a file) to a host and
  waits for the answer. The window's host serves them in the frame loop, as `step_run` serves a
  `.apdu` run today: commands go to the reader thread through `worker.call`, exchanges are
  recorded with `record`, questions open a dialog. The terminal's host serves the same
  requests with the terminal.
- A JavaScript exchange is judged and reported by `runner.rs`'s code, as a `.apdu` command is.
- `decode::Field` keeps a position (bytes or bits) instead of its bytes' hex text, so bit fields
  and the libraries' trees share it.
- The transcript gains notes (messages, checks, files); an exchange keeps its plain command
  and its decoded tree.
- The reader thread holds one connection today (`Devices::card`); it will hold one per alias.

## Steps

The design was built in five steps, each adding and breaking nothing, with its headless tests
(the fake reader) and its part of the reference. None was published on its own: 1.2.0 releases
them together.

| Step | Content |
|---|---|
| 1 | The engine and its modules; one reader; bytes, TLV; random, symmetric ciphers, MACs, hashes; checks; `console`, `params`, `prompt`, `confirm`, `choose`, `progress`; files; `--json`, `--no-input`, `--timeout`, exit code 3; `apdustudio.d.ts`, the reference, the examples |
| 2 | Decoded structures: the tree with its bits, `Bits` and `BitWriter`, `decode`, `show`, `form`, registered decoders, the detail's tree |
| 3 | Several readers |
| 4 | RSA and elliptic curves; the interactive console; `--watch` |
| 5 | The MCP server: `apdustudio-cli mcp`, attached to the window when it is open; reading only by default, the person approving the rest |

Libraries for card families live in their own folders and repositories, outside
ApduStudio.

The API has its own version (`meta.api`). A change that breaks it raises ApduStudio's major
number, as `CHANGELOG.md` already says of what breaks scripts.

## What 1.2.0 implements

The whole design, with these differences.

### The engine, its modules and files

- An expected answer of 2 bytes (`"90 00"`, `"63 C?"`) checks the status word only, whatever the
  data before it: `.expect("90 00")` would otherwise fail every answer with data. Longer
  patterns compare the whole answer, as in `.apdu` scripts, which keep their rule.
- `send` takes `step`, `expect`, `followUp`, `plain` and `decode`. An unknown option is an
  error, so a script written for a later version says what it lacks.
- `control(command)` sends a CCID escape command with the control code the window's **CCID
  escape** uses, unless the script chooses one (see Readers below).
- Step (F6) runs `.apdu` scripts only: a JavaScript script runs whole, and Stop ends it.
- `openFile` and `saveFile` (the system's dialogs) are left for later; a `file` parameter or
  question gives a path the script may read.
- The limits are constants (256 MB of memory, an 8 MB stack), not settings.
- The engine's cost, measured on Windows when it came: the window's executable grew from 5.7 to
  8.8 MB, more than the 1 to 2 MB estimated; `apdustudio-cli` was 1.6 MB.
- A question cancelled in the window stops the run.
- The library folders set in the window are kept in `ApduStudio.toml` (`libraries = [...]`) and
  read by `apdustudio-cli` after those of `--lib`.
- **Open in** (the design's **Open in editor**) names the editor it opens: the program chosen
  in the Script panel (`editor` in `ApduStudio.toml`), else Visual Studio Code, else Notepad,
  TextEdit or the desktop's application. Never the system's own action for the file: on Windows
  it runs `.js` files. Known editors go to the line and column.

### Decoded structures

- Positions count in the bytes decoded: the answer's data for `send`'s `decode` and for a
  registered decoder's answer tree, the whole command for its command tree. A tree is checked
  when it is handed over (positions, properties, types), at most 10,000 fields and 64 levels.
- A registered decoder returns a field for the answer, or `{ command, answer }`. The context
  holds the record and the offset as well as the SFI, for the record and binary commands that
  write too (UPDATE, APPEND, WRITE). A decoder that fails isn't left out silently: its tree is
  a field that says why, in red.
- An answer in parts (`61xx`, then GET RESPONSE) reaches registered decoders once, whole, with
  the command that asked for it; the window shows its tree under the last GET RESPONSE.
- In the window, registered decoders decode after the exchange is shown, so their trees are in
  the detail and **Copy detail**, not in the log, and their `console` lines may come after the
  next entries of a run. In a terminal they decode before the next
  command: their trees are in the report, the log and `--json` (`decoded` lines, with `by`).
- **Decoders** above the exchanges adds and removes them, and reloads them after an edit; each
  change decodes the exchanges in the list again. `--decoder MODULE` and `--no-decoders` do it
  in a terminal, for `.apdu` scripts too.
- `show(value, options)` takes a title, or `{ title, bytes }`: a tree's positions need its
  bytes to be shown. A list of objects is a table, another object its names and values.
- `form(title, fields)` returns the values by name; cancelling it stops the run, as a question.
- `expect(fn).toThrow(text?)` checks that a function throws.
- `apdustudio/decode` re-exports `Bits`, `BitWriter`, `checkTree` and `values`, which
  `apdustudio` exports too.
- `tlv(bytes, { tags, reference })` lets a library name the tags of its sector without
  rewriting the BER-TLV reading: by tag (`"DF20"`) or by template and tag (`"A5/88"`), with a
  meaning (a function, or the texts of known values) and fields (positions counted in the
  value). Each primitive object gets its value bytes as `value`, so `values()` reads a TLV
  tree by the dictionary's names. A tag the dictionary doesn't name keeps ApduStudio's
  ISO/IEC 7816-4 name.
- `tlv(bytes)` reads any well-formed BER-TLV, since it is asked for. Only the detail's reading
  of an answer guesses, and wants a first object that is constructed or has an interindustry
  name; it also reads the answer to GET DATA (INS `CA`) as BER-TLV when its first tag is the
  one P1-P2 asked for. `response(bytes, command)` reads an answer the same way.
- `fromText(text)` and `toText(bytes)` convert UTF-8 text, for application names written in
  ASCII (`"APDUSTUDIO"`); `bytes()` takes hex only.

### Readers

- The first alias of `meta.readers` is the connected card: `reader()` gives it too. The window
  asks the readers of the others in the run's form, before the parameters, the connected card's
  shown first; a choice is kept per script in `ApduStudio.toml` (`[readers]`, the 50 scripts run
  last). The Script panel lists the aliases.
- An alias is a letter, then letters, digits, `_` or `-` (16 characters at most); 8 readers at
  most, each in a reader of its own.
- The other readers connect with the connected card's share mode and protocol. At the end, the
  window leaves their cards as they are; a terminal disconnects them as `--disconnect` says.
- In a terminal, `--reader ALIAS=R` for the first alias names the connected card's reader, so
  `apdustudio-cli` reads the script's `meta` before connecting; with `--reader R` too, it is an
  error. A reader not given is asked in a terminal, else the run doesn't start (exit code 2).
- The report names each command's alias in place of `card` (`sam reader` for a CCID escape
  command), and says first which reader each alias is, with its ATR. The exchanges show the
  alias (`sam`, `sam reader`), the detail its reader, `--json` a `reader` field.
- `reconnect({ disposition, share, protocol })` resets the card by default, keeps the
  connection's share mode and protocol unless given, connects a disconnected reader anew, and
  returns the reader. `disconnect(disposition)` leaves the card by default. Both are noted in
  the report; a reset starts the registered decoders' state of that reader again.
- `control(command, code)` or `control(command, { code })` chooses the control code;
  `controlCode(n)` gives the system's `SCARD_CTL_CODE(n)`.

### RSA, elliptic curves and the console

- RSA and the curves are two objects of `apdustudio/crypto`, `rsa` and `ec`, with keys as
  objects of bytes (`{ n, e, d, p, q, dp, dq, qinv }`, `{ curve, d, Q }`), read from and written
  to SPKI and PKCS#8 (DER).
  - `rsa.public` and `rsa.private` are the raw operation, for EMV's certificates and ISO/IEC
    9796-2 signatures, which the libraries unpad; they take any key, the others 512 to 16384
    bits. A private key without `p` and `q` is enough when `e` is 65537 or more.
  - Signatures are PKCS#1 v1.5 with SHA-256 unless told otherwise; ECDSA hashes with the hash of
    the curve's size, is deterministic (RFC 6979), and gives r and s side by side (`format:
    "der"` for DER). `hashed: true` signs a hash already made.
  - Beyond the design: `ec.mul`, `ec.add`, `ec.point` and `ec.order`, for the protocols that
    compute on points (PACE's generic mapping); and P-521.
  - An unknown option is an error, not a silent default.
- The console is a mode of the command line (**APDU** | **JS**), not a pane of its own: the
  entries, their values and their `console` lines go to the exchanges, between the commands
  they sent. `apdustudio`, `apdustudio/crypto` and `apdustudio/ui` give globals; `decode` and
  `fs` stay modules by name, their names hiding others (`tlv`, `resolve`). Its engine lasts for
  the window's session, until **Reset**. An entry uses the connected card only: `meta.readers`
  is for scripts.
- `--watch` looks at the script and the modules it imported every 250 ms rather than asking the
  system to tell it: no dependency, and editors that save by replacing the file are seen alike.
  It waits for the files to stay still for 150 ms, so a save in several writes runs once.

### The MCP server

- MCP is served by hand: JSON-RPC lines with `serde_json`, a thread that reads the messages
  (`ping` and cancels are answered while a tool runs), the calls served one at a time. Neither
  `rmcp` nor `tokio`.
- The reading commands are the interindustry class's (SELECT, READ BINARY, READ RECORD, GET
  DATA, GET CHALLENGE, GET RESPONSE), PC/SC's GET DATA and READ BINARY (class `FF`), and those
  the libraries declare in `apdustudio.json` (`reading`), once the person trusts them: an agent
  can write the file, so the approval of a declared command has a box that trusts the
  declaration, kept in the settings (`trusted_reading`). A declaration can't cover the
  interindustry classes or class `FF`, and `out/` isn't read. `eval` is served without the window too, with the same filter.
- The person's approval is for the command, or for its CLA and INS to that card until
  ApduStudio closes. A
  `.apdu` script is approved as a whole before it runs, its commands that don't only read
  listed; a JavaScript script's are asked one at a time, as they go.
- In the window, the agent has a session of its own, whose engine isn't the console's: the
  person's variables and the agent's stay apart. The window lends it its service and connection
  on the reader thread for each call; a `connect` or `disconnect` of the agent's is the
  window's. The person comes first: while the window waits for their answer (a script's form
  or question, a wait for a card), a call that needs the card is answered at once that it
  didn't start; while their run or command goes on, it waits up to 5 seconds, then is answered
  the same. `readers`, `exchanges`, `describe` and `reference` go meanwhile.
- The tools use the window's library folders and decoders there; `apdustudio-cli mcp`'s options
  (`--lib`, `--allow-read`...) apply without the window only.
- The agent's scripts ask no question, in the window either: `params` gives the values and the
  defaults the rest; files beyond the defaults are refused, not asked. To be weighed with use.
- `exchanges`, in the window, lists the window's exchanges, the person's too, numbered by
  their entry in the window's list; `next` says where to go on from. Each has the fields it has
  without the window (`--json`'s, `null` without a value) and its source: the call that made it
  (`send`, `run x.js`, `eval`), or `window` for the person's.
- `run` stops after 300 seconds, `eval` and `send` after 60, unless their `timeout` says
  otherwise; a stop says so to the agent.
- A reader that doesn't answer: PC/SC documents no way to end an SCardTransmit the reader
  doesn't answer. Microsoft's documentation says SCardCancel ends the requests that wait for an
  action of the card or the person, with SCardGetStatusChange as its example; pcsc-lite's names
  SCardGetStatusChange only; neither says it ends an SCardTransmit. SCardDisconnect and
  SCardReleaseContext, from another thread, wait for the call on pcsc-lite, whose calls on one
  context take the same lock, and Windows doesn't say what they do to it. A card may keep its
  reader waiting as long as it asks for more time (ISO/IEC 7816-3, ISO/IEC 14443-4); a
  contactless reader once held a command 19 minutes, until its card was taken out. So each
  connection makes its PC/SC calls on a thread of its own (`reader::stall`), a few
  microseconds a command, and the thread that asks waits for the answer. When the call is
  stopped (its time limit, the client's cancel, Esc or Stop in the window, on an agent's call
  or the person's run, console entry or command, or `--timeout` in a terminal), it waits half a
  second more, for an answer on its way, then
  stops waiting and answers. The connection's thread keeps the handle until PC/SC answers
  (the card taken out, the reader unplugged), and the connection works again then. Meanwhile
  its calls answer at once that the reader is busy, a new connection to that reader is
  refused, and the service's other calls (`readers`) go through a new context. The agent is
  told once which reader hasn't answered which command and what ends it, `readers` marks the
  reader busy, and the late answer is told with the next call. This touches no handle from
  another thread, so it holds on both systems; its cost is a thread left waiting on a reader
  that may never answer, until the program ends. In the window, the reader thread runs each
  job in a scope of its own (`Worker::stop_waiting`), and its look at the reader, every half
  second, tells the person of a command left unanswered and of the late answer. The agent's
  session, lent the window's service for each call, tells the agent only of the commands its
  calls sent: one sent outside them is the person's. A phone's reader can be told to stop
  (`CardLink::stopper`): the phone is sent `cancel`, and the call waits for its response
  within the link's own deadline (`docs/phone-link.md`, §9.4), then half a second more, before
  it gives up as for PC/SC. Not covered yet: a connect or a reader list that PC/SC doesn't
  answer.
- A command of a call already stopped never goes: the connection looks at the call's stop just
  before it hands the command to its thread, and answers `Not sent` (`reader::stall::UNSENT`),
  on every reader alike. An agent's call stops its clock while the person reads its approval
  (`Cancel::pause`): its time limit is the card's. The approval has a bound of its own, 10
  minutes (`APPROVAL_WAIT`), after which the window withdraws it and the agent is told why.
- The end of the standard input cancels nothing: the calls already read are served, then the
  server exits. A client may write its requests and close its input (`printf ... |
  apdustudio-cli mcp`, a test bench), and MCP's own shutdown closes the input first, then stops
  the server if it doesn't exit. Cancelling the call in progress there would break the first
  use, to cover a client that dies during a long `run`: its script then goes on until it ends
  or its time limit. That costs little: without the window it sends only reading commands (or
  `--allow`'s), and in the window an approval whose client is gone is dropped.
- The channel is the named pipe `\\.\pipe\ApduStudio-mcp-USER` on Windows, remote clients
  refused, and `apdustudio-cli` attaches only to a window of its own user; elsewhere, a Unix
  socket in `$XDG_RUNTIME_DIR`, else in a folder of the user's only. One window serves it; the
  terminal program connects for each call, so the window can open or close between calls.
- `--no-window` serves the agent without the window even when it is open; `--demo` implies it,
  so that an agent on the simulated reader stays off the window's readers. The other way round,
  a window started with `--demo` serves no agent, so that the person's agents stay on the card.
- A `reference` tool, added to the design: the API's declarations (`apdustudio.d.ts`, the file
  `init` writes), all of them or one module's, served by `apdustudio-cli` itself even when
  the window is open. An agent without the web or a terminal would otherwise guess the API.
  A tool rather than an MCP resource, as every client calls tools and few read resources.
- `connect` is declared non-destructive (it writes nothing to the card); `disconnect`, whose
  reset and unpower end what the card holds for the session, stays destructive.
- Four task prompts, added to the design: explore a card, write a library, write a test script,
  explain an exchange. MCP serves them (`prompts/list`, `prompts/get`, their arguments
  optional, each with a default), and the help's Agents (MCP) topic shows them filled with
  their defaults, each with a Copy button, for clients that don't list prompts. They give the
  task's method only: the rules stay in the server's instructions and the tools' descriptions,
  one text to keep up to date, and the server enforces them whatever a prompt says.

## Decided

- ApduStudio is generic; cards live in JavaScript libraries.
- A synchronous API.
- The script says what to show or ask; it never draws.
- File permissions on Deno's model.
- QuickJS.
- `.apdu` scripts unchanged.
- A new exit code, 3, for a script stopped by an error of its own.
- `expect` and `.expect()` stop the script; `expect.soft` and `.check()` count and go on.
- The output folder is `out/` beside the script, unless `--out` says otherwise.
- Reasonable limits (see "The engine").
- MCP: the reading commands are the interindustry class's and those the libraries declare;
  `eval` is served without the window, with the same filter.

## Later

- The network (a remote HSM, a key server), on the same permission model (`--allow-net`).
- TypeScript run directly.

## Alternatives weighed and left

- Variables and functions in the `.apdu` format: a second, weaker language to maintain.
- JavaScript for computations only, the `.apdu` file keeping the exchanges: no loops, no
  conditions, no secure messaging over a whole sequence.
- A whole JavaScript script without a host (the script drawing, the engine owning the readers):
  no step by step, no common report, no equivalence between the window and the terminal.
- Node or Deno embedded: tens of MB, for an ecosystem ApduStudio doesn't need.
- Python: its interpreter would have to ship beside the program.
- For agents, a protocol of ApduStudio's own (a daemon, an HTTP API): agents speak MCP.
- A server in `apdustudio-cli` only, never attached to the window: the person would neither see
  what the agent sends nor approve it.
