# Changelog

What changes from one version of ApduStudio to the next. Each version's section is also its
release's notes on GitHub. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow
[Semantic Versioning](https://semver.org/): a new feature raises the minor number, fixes alone
the patch number, and a change that breaks scripts, the settings file or the command line the
major number.

## [1.6.0] - 2026-12-10

### Added

- An MCP server for agents (Claude Code, Claude Desktop, any MCP client): `apdustudio-cli mcp`
  serves the tools `readers`, `connect`, `disconnect`, `send`, `describe`, `run`, `eval` and
  `exchanges` on its standard input and output, in a session that keeps the connection and the
  JavaScript engine's variables between calls (see the README's "Agents (MCP)").
  - With the window open, the calls go to it through a local channel (a named pipe, a Unix
    socket): the agent uses the window's connection, its calls and exchanges show in the
    exchanges, the status bar names it, and Esc or **Stop** stops its call.
  - Reading commands only, by default: SELECT, READ BINARY, READ RECORD, GET DATA, GET
    CHALLENGE and GET RESPONSE in the interindustry class, PC/SC's GET DATA and READ BINARY,
    and those the libraries declare in `apdustudio.json`. The window asks the person for the
    others: this command, its CLA and INS for the session, or none. Without the window,
    `--allow-all-commands` lets every command go.
  - `--no-window` serves the agent without the window, as `--demo` does.
  - Four task prompts, served over MCP and shown in the help with a Copy button: explore a
    card, write a library, write a test script, explain an exchange. They give the agent the
    task's method; the rules stay the server's.
  - The README shows the setup of Claude Code, Gemini CLI, Antigravity CLI, Codex CLI, VS Code
    and Claude Desktop.
- The help's examples have a Copy button.

### Fixed

- A command for the card on a Direct connection stopped the reader thread ("The reader thread
  failed": pcsc panics) and lost the connection. It is now refused, the connection kept, with
  what to do: connect Shared or Exclusive, or send the reader a CCID escape command. The
  window, scripts and agents alike.
- An internal error (a bug) in an agent's call no longer ends `apdustudio-cli mcp`, which the
  agent only saw as its connection closing: the call answers what failed, and where to report
  it, and the server goes on, its connection closed to be safe. In the window, such a call no
  longer leaves the window believing it is still connected.
- While a Direct connection held the reader, the window noted "Card removed" (Windows can't
  read the reader's state then), and `readers` said "no card": the state is now unavailable,
  and nothing is noted. A Direct connection no longer gives the protocol the card was last used
  with: it has none (`undefined`).
- After Windows stopped its smart card service (it does when the last reader goes), Refresh
  said "No smart card reader found" until ApduStudio was started again, and an agent's first
  call failed: Refresh, Connect and agents' calls now open the service again, once.
- `exchanges` gives `next` in its text too, for the clients that show the agent the text only.
- When an agent cancelled its call (Codex does when its time limit runs out) while a command
  waited for the person's approval, the window said the call "was stopped in ApduStudio's
  window": it now says the agent cancelled it, and the person stopping it says so too.
- An exchange's time (`ms`) given to agents is rounded to the microsecond: 20.085, not
  20.084999999999997.

## [1.5.0] - 2026-12-10

### Added

- RSA and elliptic curves in `apdustudio/crypto` (see `docs/js-api.md`):
  - `rsa`: key generation, the raw operation (`rsa.public`, `rsa.private`, for EMV's
    certificates), PKCS#1 v1.5 and PSS signatures, OAEP, and keys in SPKI and PKCS#8.
  - `ec`, on NIST P-256, P-384, P-521, brainpoolP256r1 and brainpoolP384r1: key generation,
    ECDH, ECDSA (raw or DER signatures), the points' arithmetic (`ec.mul`, `ec.add`, for PACE),
    and keys in SPKI and PKCS#8.
- A JavaScript console in the window: the command line's **JS** mode evaluates JavaScript with
  the connected card, the API's functions as globals. Its entries, their values and their
  `console` lines show in the exchanges between the commands they sent; its variables last
  until **Reset**; `await` and `import(...)` work at the top level; Esc stops an entry.
- `apdustudio-cli run --watch` runs the script again each time it, or a module it imports, is
  saved; with `--json`, a `watch` line comes before each new run.

## [1.4.0] - 2026-12-10

### Added

- Several readers in a JavaScript script (see `docs/js-api.md`): `meta.readers` names them by
  alias (`["card", "sam"]`), the first being the connected card, and `reader("sam")` gives one.
  - In the window, **Run** asks the reader of each alias with the parameters, the one chosen
    last for the script first; the choice is kept in `ApduStudio.toml` (`[readers]`). The
    Script panel lists the aliases.
  - `apdustudio-cli run` takes `--reader ALIAS=R`; a missing one is asked in a terminal.
  - Each reader is connected at the start and the others disconnected at the end. The report,
    the exchanges, the detail and `--json` (`reader`) name each command's alias; the
    registered decoders get its reader.
- A reader's `reconnect({ disposition, share, protocol })` (SCardReconnect, the card reset by
  default) and `disconnect(disposition)`, noted in the report.
- `control(command, code)` chooses the control code of a CCID escape command;
  `controlCode(n)` gives `SCARD_CTL_CODE(n)` on this system.
- `--demo` has a second reader holding a SAM; `examples/js/card-and-sam.js` uses it.

### Fixed

- A JavaScript script's time (`Time:` in the report) counts from its first call: the time the
  form of its parameters and readers stays open, or a question in a terminal waits, is no
  longer in it.
- In the window, a JavaScript script sends its commands at the card's pace: each one waited a
  frame or more of the window (some 15 to 50 ms), so a script of a few hundred commands lost
  seconds that `apdustudio-cli` didn't.

## [1.3.0] - 2026-12-10

### Added

- Decoded structures, down to the bit, for JavaScript scripts and libraries (see
  `docs/js-api.md`):
  - `Bits` reads a bit string field by field and `BitWriter` writes one.
  - `send(command, { decode })` attaches the tree a function decodes from the answer's data to
    the exchange: the detail shows it, **Copy detail**, the report, the log and `--json` write
    it, and `r.decoded` and `r.values` give it back.
  - `send(command, { plain })` names the clear command that secure messaging wraps: the detail
    decodes it beside the command sent.
  - `apdustudio/decode` gives ApduStudio's own decoders (`atr`, `command`, `response`, `tlv`)
    as the same trees. `tlv(bytes, { tags })` takes a library's own tag dictionary: names by
    tag or by template and tag, meanings and fields of the values, a reference.
- Registered decoders: JavaScript modules that decode every exchange, also those typed by hand
  or sent by a `.apdu` script. `decode(exchange, context)` gets the application and the file
  last selected, the SFI, record or offset a command reads, and a state of its own. They run on
  a thread of their own, 100 ms per exchange at most. **Decoders**, above the exchanges, adds,
  removes and reloads them; they are kept in `ApduStudio.toml` (`decoders = [...]`).
  `apdustudio-cli run` takes `--decoder MODULE` and `--no-decoders`.
- The detail: a decoded field's bit fields say where they lie ("bits 12 to 25"); hovering a
  field's row lights its bytes up in the dump.
- `apdustudio/ui`: `show()` shows bytes, a tree or a table in the detail (text in a terminal, a
  `show` JSON line); `form()` asks several values in one dialog.
- `expect(fn).toThrow()`.
- `fromText()` and `toText()`: a text's bytes in UTF-8, and back (`fromText("1PAY.SYS.DDF01")`).
- The detail reads the answer to GET DATA as BER-TLV when it is the object P1-P2 asked for,
  even when ISO/IEC 7816-4 doesn't name its tag.
- `--json`: `decoded` and `show` lines; an exchange's `plain`.
- `--lib` applies to `.apdu` scripts too, whose decoders import libraries.

### Fixed

- The detail says "1 byte", not "1 bytes".

## [1.2.0] - 2026-12-10

### Added

- JavaScript scripts (`.js`), for sequences that must be computed: cryptograms, secure
  messaging, loops, decisions on the card's answers. They run in QuickJS, on a thread of their
  own, with synchronous calls, in the window and in `apdustudio-cli` alike. The reference is
  `docs/js-api.md`; `examples/js/` holds examples that run with `--demo`.
  - `apdustudio`: bytes (hex, numbers, base64, BigInt), BER-TLV, commands (`apdu()`, short or
    extended), the connected card (`reader().send()`, `control()` for CCID escape commands),
    steps, and checks in Jest's style (`expect`, `expect.soft`, `.expect()` and `.check()` on
    an answer).
  - `apdustudio/crypto`: random bytes, DES, TDES and AES (ECB, CBC), padding, CMAC, ISO/IEC
    9797-1 MACs (algorithms 1 and 3), SHA-1 to SHA-512, HMAC.
  - `apdustudio/ui`: parameters (`export const params`) asked in a form before the run, and
    `prompt`, `confirm`, `choose` and `progress` during it.
  - `apdustudio/fs`: files, with permissions on Deno's model: a script reads in its folder, the
    library folders and its output folder (`out/` beside it), and writes in its output folder;
    elsewhere, the window asks, and `apdustudio-cli` needs `--allow-read` or `--allow-write`.
  - `console`: messages in the exchanges and the report, bytes in hex.
  - Libraries imported from folders set in the Script panel (kept in the settings) or given
    with `--lib`.
  - Errors name their file, line and column; **Open in** goes there, in the editor chosen in
    the Script panel, else Visual Studio Code, else Notepad (TextEdit on macOS); never in
    Windows' own action for `.js` files, which runs them. Visual Studio Code, Cursor, Sublime
    Text, Zed, Notepad++ and the JetBrains IDEs go to the line.
- `apdustudio-cli run`: `--param`, `--lib`, `--out`, `--allow-read`, `--allow-write` and
  `--no-input` for JavaScript scripts; `--json` (the run as JSON lines) and `--timeout` for
  both kinds of scripts.
- `apdustudio-cli init [DIR]` writes `apdustudio.d.ts` and `jsconfig.json`, so an editor
  completes and checks scripts.
- Exit code 3: a JavaScript script stopped on an error of its own (an exception, a question with
  no answer, the time limit).
- The report and the log count the checks: "Checks: 19, 19 passed, 0 failed". A failed check
  fails the run (exit code 1).

## [1.1.0] - 2026-11-16

### Added

- Detail: hovering a field's bytes, or an ATR, opens a tooltip that shows them whole with a
  **Copy** button. It copies them as hex with spaces, then says "Copied" for a moment. Before,
  only bytes too long for their column had a tooltip, without a button.

## [1.0.0] - 2026-11-11

First public release, under the Apache License 2.0.

### Added

- The window: connection to a card or a reader through PC/SC (share mode, protocol, what to do
  with the card on disconnection), APDUs typed in the command line, CCID escape commands, and
  the readings (readers' state, card state, reader info, contactless card's UID).
- Scripts (`.apdu`, format `apdustudio-script 1`) that send each command to the card or the
  reader and check its answer, step by step or in full, with iterations.
- The exchanges decoded by the standards that define them: commands by ISO/IEC 7816-4 (class FF
  by PC/SC part 3), status words, ATRs by ISO/IEC 7816-3, answer data read as BER-TLV.
- The log file, and `apdustudio-cli` to run scripts from a terminal, with its exit codes.
- A simulated reader and card (`--demo`), the help (F1), light and dark themes.
- Builds for Windows (x64), Linux (x64, glibc 2.28 and later) and macOS (Apple silicon).

[1.5.0]: https://github.com/ialto/apdustudio/compare/v1.4.0...v1.5.0
[1.4.0]: https://github.com/ialto/apdustudio/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/ialto/apdustudio/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/ialto/apdustudio/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/ialto/apdustudio/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/ialto/apdustudio/releases/tag/v1.0.0
