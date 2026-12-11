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
  serves the tools `readers`, `connect`, `disconnect`, `send`, `describe`, `run`, `eval`,
  `exchanges` and `reference` (the JavaScript API's declarations, for an agent with no web or
  terminal) on its standard input and output, in a session that keeps the connection and the
  JavaScript engine's variables between calls (see the README's "Agents (MCP)").
  - With the window open, the calls go to it through a local channel (a named pipe, a Unix
    socket): the agent uses the window's connection, its calls and exchanges show in the
    exchanges, the status bar names it, and Esc or **Stop** stops its call.
  - Reading commands only, by default: SELECT, READ BINARY, READ RECORD, GET DATA, GET
    CHALLENGE and GET RESPONSE in the interindustry class, PC/SC's GET DATA and READ BINARY,
    and those the libraries declare in `apdustudio.json` once the person trusts them (an agent
    can write the file: the approval of a declared command has a box that trusts the
    declaration, kept in the settings). A declaration can't cover the interindustry classes or
    class FF. The window asks the person for the others: this command, its CLA and INS for the
    session, or none. Without the window, `--allow "80 50"` lets the commands of a pattern go
    too (a session no one watches, a test bench), `--allow-all-commands` every command.
  - `--no-window` serves the agent without the window, as `--demo` does.
  - Four task prompts, served over MCP and shown in the help with a Copy button: explore a
    card, write a library, write a test script, explain an exchange. They give the agent the
    task's method; the rules stay the server's.
  - The README shows the setup of Claude Code, Gemini CLI, Antigravity CLI, Codex CLI, VS Code
    and Claude Desktop.
- The help's examples have a Copy button.
- `apdustudio-cli send "00 A4 00 00 02 3F 00"`: commands typed in hex, one per argument, sent
  and judged as a `.apdu` script's, with the options of `run`.
- The README starts with "Try it": the demo in the window, then a JavaScript script in a
  terminal, without a reader. What it leaves to contributors (the code, the tests, the checks,
  publishing a release) is in `CONTRIBUTING.md`. The release archives hold the examples.
- The window keeps, from one session to the next, the command line's history, the CCID escape
  field's, the chosen reader and the recent scripts (a list beside **Open...**). **Save...**
  beside **Copy** writes the exchanges shown in a file, as text or as JSON lines; **Add to
  script**, in the detail, makes an exchange a row of the script; the **Decoders** window sets
  the library folders too; **...** beside the log file chooses where Start log writes (kept).
- An example library, `examples/js/lib/demo/`, for the demo card: a module of its commands, a
  tag dictionary, a registered decoder and a reading command declared in `apdustudio.json`;
  `examples/js/use-library.js` imports it. `apdustudio-cli init --lib DIR` maps the library
  folders in `jsconfig.json`, so the editor completes and checks their modules too.

### Changed

- `ApduStudio --help` and `--version` open the help and About, and an option the window doesn't
  know is said in the exchanges, where all three opened the window without a word.
- `--decoder` takes a file from the current folder, as a shell completes it, where it only
  looked in the library folders.
- When an answer isn't the expected one, the report says what the card's status word means if
  it isn't a success: "byte 1 is 6A, expected 90 (SW 6A83: Record not found)". **Step** and
  **Transmit** in the window judge and word it as a run does (they wrote "expected 9000: byte 1
  is 6A, expected 90").
- A reader that no name or number matches lists the readers with their numbers; several that
  match are listed too.
- The demo card answers VERIFY with any PIN (`63 C2`, two tries left, never fewer), where only
  one PIN got an answer and the others `6D 00`.
- One vocabulary for the connection: JavaScript's `reconnect` takes its words in any case, as
  the command line and agents do (`protocol: "t1"` was refused); the exchanges name a CCID
  escape command's channel `reader`, as `.apdu` scripts, the report and agents do (it was
  `escape`); agents read "Connected to R (Shared, protocol T1)" as the window says it. The help
  says why the window powers the card down on disconnect, and the README why `send` follows
  61xx by default.
- The `exchanges` tool gives each exchange the same fields with the window open or not: all of
  `--json`'s, `null` when they have no value, and `source`, the call that made it (`send`,
  `run x.js`, `eval`) or `window` for the person's, judged as a run judges a command. `from`
  is taken as a number or as text in both.
- A `.apdu` run in the window sends as many commands a frame as fit in 8 ms, where it sent
  one (about 60 a second, whatever the card); the window no longer keeps a run's whole report,
  which it writes as it goes.
- Windows' release is an archive, `ApduStudio-windows-x64.zip`, with `ApduStudio.exe` and
  `apdustudio-cli.exe` under the names the README uses. Every archive holds the licences:
  `LICENSE`, `NOTICE`, the font's, and those of the crates built in (`THIRD-PARTY-NOTICES.txt`,
  which `scripts/check.sh` and CI keep up to date with `Cargo.lock`).
- A release publishes its files' SHA-256 in `SHA256SUMS.txt`. Rust's version is pinned
  (`rust-toolchain.toml`, which CI reads), so a new Rust's lints can't fail a release on the
  day of its tag. `url` 2.5.9 (RUSTSEC-2026-0592, not reachable from ApduStudio, which opens
  only its own address), and no yanked crate (`serde` 1.0.228, `pin-project-lite` 0.2.18).

### Fixed

- Unplugging the connected reader, then **Refresh**: the connection stayed, shown under the
  reader that took its place in the list, and a script got that reader. The connection now
  goes with its reader, and so does a wait for a card, at once, without Refresh (agents'
  calls waited for it). **Reconnect** with the card still out showed a connection and a wait
  at once. Moving, adding or deleting a row while its answer was on its way put the answer on
  another row: rows stay in place until it is in.
- A command sent after the card was taken out or reset by another program gave only PC/SC's
  error; it now says to connect again, as **Card state** did.
- A script could read any file through the default of a `file` parameter or question when no
  one was asked (`--no-input`, an agent's `run` and `eval`), or through an agent's parameter.
  Only a file the person gives may be read for that; the others are read where the script
  reads without asking.
- What nothing stopped: `rsa.generate` with an exponent that isn't a whole odd number (NaN
  searched for a key forever), and a registered decoder whose module never ends loading (it is
  now stopped after a second, and when the decoders are reloaded).
- A time limit too long to count (`--timeout 1e20`, a tool's `timeout`) or `sleep(Infinity)`
  ended the program on an internal error. Time limits go up to 30 days, and such a sleep lasts
  until the run stops; a time limit reached during a sleep says so, not that Stop was pressed.
- `run`, for an agent, failed on an internal error after the smart card service stopped; it
  opens it again.
- A connection that ends without a disconnect (a call that failed, the window closing) leaves
  the card as it is: it was reset, which lost what was selected and the security state. RSA's
  raw operations refuse a modulus over 16384 bits and an exponent longer than it.
- An approval could open for an agent's call already cancelled, and **Send** then sent its
  command; a cancel that came as a tool set its hook could be lost.
- A window opened with `--demo` served the agents of the person's other sessions, on the
  simulated reader. It no longer takes agents' calls.
- A `.apdu` run stopped on a failed VERIFY of class `0x` and INS `20` only: a proprietary VERIFY
  or an authentication could block a card over several iterations. It stops on any unexpected
  answer that counts tries (`63Cx`, `69 83`), and on a failed VERIFY with INS `21`; `--json`'s
  summary says why (`stopped` was `null`).
- A `.apdu` line followed by a blank line or a comment wasn't checked when read: its mistake
  showed when it ran, and a wrong `atr:` blamed the card. It is said with its line.
- **Save** wrote a `.apdu` without its comments, over the file (a failed write left it empty), and
  could write a script it can't read back. It keeps the comments with the command they precede,
  writes through a temporary file, and says what to fix first; a file that isn't UTF-8 is read as
  Latin-1, not with replacement characters.
- Closing the window while a dialog was open (About, an agent's approval) lost the script's
  changes without asking; during a run, Esc on a question also stopped the run.
- A setting holding a `#` (a library in `C:\dev\c#`) was cut there, and lost at the next change;
  a settings file that couldn't be read at the start was written over with the defaults. The
  `#` counts only outside quotes, and such a file is left alone.
- `apdustudio-cli`'s small faults: `init --help` made a folder named `--help`, and `--help` after
  `run` or `mcp` was an unknown option; a `--param` given twice was called unknown; decoded
  numbers lost their digits past the third decimal in `--json`, and a decoder's messages had no
  line there; a log that failed to write went on silently (it stops, and says so); `--watch`
  missed a save made during the run; an argument that isn't text (a Linux file name) ended the
  program on an internal error.
- For an agent: `run` took `params` and `readers` a `.apdu` script can't use, and readers a
  script doesn't name, without a word; `connect` refused `"T1"`, as its answers write it; after
  a script's `reconnect()`, the session kept the former ATR and protocol.
- The window numbered a run's GET RESPONSE note from 0 ("Command 0: ...").
- `--json` had several shapes: a command to fill in left out `target`, `command` and the other
  fields, a run that couldn't start ended without its `summary`, and one stopped for a parameter
  with no value had no `error` line. An exchange line has every field (`null` without a value),
  and every run ends with its `summary`. `apdustudio-cli readers --json` lists the readers as
  JSON lines.
- A script that probes a card (reading records until there are no more) failed its run on the
  card's expected "no": the reference shows `{ expect: "*" }` for that, with
  `examples/js/read-records.js`; the demo card has two records in SFI 2. The README shows a
  continuous integration job.
- An approval stayed open after the agent's program ended (killed, or its client gone):
  **Send** sent the command for no one, and the call's script went on. The window sees the
  program end, drops the call and says so.
- In the window, an agent's call used the settings file, not the window: `run` didn't follow
  61xx / 6Cxx when the box said to, `send` followed when it said not to, and the libraries,
  decoders and trusted commands were those last saved. `send`'s exchange number is the one
  `exchanges` lists.
- An agent's approval of a `.apdu` run showed 12 of its commands: it shows them all, and how many
  times the script runs.
- The demo card answered only the exact bytes of its examples: SELECT with Le, the examples of
  `send`'s description and of the console, and GET RESPONSE after its `61 05` got `6D 00`. It
  answers them; the README says what it knows, and `demo.apdu` which steps fail on purpose.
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
- A script's limits: an `import()` made while it runs read any JavaScript file, outside the
  folders it may read (it now follows the read permission, as in Deno; the imports at the top
  of a module are code, and stay free); a file written at its top level was written each time
  the window opened it again, at each save; the bytes ApduStudio gave it (`readFile`, the
  ciphers) didn't count in its memory limit; a script writing lines faster than the window
  read them filled the program's memory. An import's error message is no longer cut after
  256 bytes.
- The window's channel for agents, on Windows: its named pipe let every user read it, and was
  free for a moment between two connections; the window now makes it for this user only, keeps
  it always held, closes a connection from another user's program, and `apdustudio-cli` lets
  the window identify it, not act as it.
- Closing the window during a run or an agent's call asked nothing, and the card was reset as
  the program ended: the window asks, stops them, and disconnects the card as its connection
  bar says. An internal error of the window leaves a report (`ApduStudio-crash.txt`, beside the
  settings) and a message box, where it vanished without a trace.
- A reader whose name has an accent couldn't be connected on Windows, and showed with `�`.
- `SCARD_F_UNKNOWN_ERROR` says it may be a code ApduStudio doesn't know (a Windows error).
- Small faults: an option of `rsa` and `ec` of the wrong type (`{ hashed: 1 }`) was ignored,
  and `aes.ecb.encrypt(key, iv, data)` encrypted the IV (both are errors now); a decoder giving
  a field at bit 10^19 made the window fail; a line of an agent that wasn't UTF-8 ended the
  MCP server, and an empty batch or a message that isn't an object got no error; a card asking
  again for the Le it was sent (6Cxx) was asked 32 times; an agent's `code` below 0 or with
  decimals became 0; Esc closing an open list also stopped the run; a run that the reader
  thread's failure stopped left no note; an agent's session kept every exchange (it keeps the
  last 10,000).
- **Allow ... for the session** is for the card it was given to: another card asks again. Its
  note said the agent could send the command, where every agent could.
- Stale documentation: the help's command-line options didn't name `.js` scripts, `--show`,
  `--reader ALIAS=R` or the demo's SAM, and said `--no-input` stopped a run where it takes the
  defaults; the exit codes put a JavaScript script's syntax error under 2 (it is 3); the API's
  declarations said 1.4.0, `version` and `api` weren't documented, nor Shift+Enter in the
  README's keys; the demo script's template comment said ApduStudio asks the PIN. A test now
  checks the numbers the help gives against the program's.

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
