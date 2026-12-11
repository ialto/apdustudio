# ApduStudio

A tool for testing smart cards through PC/SC, on Windows, Linux and macOS: connect to a card, send
APDUs, run scripts that check each answer, and keep a log of everything sent and received. Scripts
are fixed sequences (`.apdu`) or JavaScript (`.js`) when commands must be computed: cryptograms,
secure messaging, loops, decisions on the card's answers.

Made by [Ialto](https://ialto.com) and distributed under the Apache License 2.0 (see
[Licence](#licence)).

![ApduStudio with the demo reader](docs/screenshot.png)

## Download

| Where | What | Kept |
|---|---|---|
| **Releases** (one per `vX.Y.Z` tag) | `ApduStudio-windows-x64.exe` and `apdustudio-cli-windows-x64.exe`, `ApduStudio-linux-x64.tar.gz`, `ApduStudio-macos-arm64.tar.gz` (both programs in each archive) | For good |
| **Actions**, a Build (or CI with "build") run started by hand, Artifacts | The same files, in `ApduStudio-Windows`, `ApduStudio-Linux`, `ApduStudio-macOS` | 90 days |

None of them is signed:

- **Windows:** SmartScreen may warn on the first start ("More info", then "Run anyway").
- **macOS (Apple silicon):** unpack it, then remove the download's quarantine:
  `xattr -d com.apple.quarantine ApduStudio`, or Control-click it and choose Open.
- **Linux (x64):** unpack it. It needs glibc 2.28 or later: Debian 10, Ubuntu 20.04, RHEL 8 and
  their successors, or any distribution as recent (`ldd --version` shows yours). A desktop
  usually has the window's libraries already; on a minimal system, install them with the smart
  card service (`pcscd`, with the CCID driver for USB readers):

  | Distribution | Command |
  |---|---|
  | Debian, Ubuntu | `sudo apt install pcscd libccid libpcsclite1 libgl1 libegl1 libgl1-mesa-dri libxkbcommon-x11-0 libxcursor1 libxrandr2 libxi6` |
  | Fedora, RHEL, AlmaLinux, Rocky | `sudo dnf install pcsc-lite pcsc-lite-ccid mesa-libGL mesa-libEGL mesa-dri-drivers libxkbcommon-x11 libXcursor libXrandr libXi` |
  | openSUSE | `sudo zypper install pcsc-lite pcsc-ccid Mesa-libGL1 Mesa-libEGL1 Mesa-dri libxkbcommon-x11-0 libXcursor1 libXrandr2 libXi6` |
  | Arch | `sudo pacman -S pcsclite ccid mesa libxkbcommon-x11 libxcursor libxrandr libxi` |

  Then start the service: `sudo systemctl enable --now pcscd.socket`. Every build made on GitHub is started on
  AlmaLinux 8 and 9, Fedora, Debian 12 and 13, Ubuntu 20.04 to 26.04, openSUSE Leap and Arch,
  each with only the libraries of this list (not `pcscd`: the test uses the demo reader), under
  X11. Wayland, which needs `libEGL`, isn't tested yet.

To publish a release:

1. Set the version in `Cargo.toml` (the app reads it from there), then run `cargo build` once: it
   writes the version into `Cargo.lock`, which goes in the same commit. The checks and the
   workflows build with `--locked`, so they refuse a `Cargo.lock` that isn't up to date.
2. Add the version's section to [CHANGELOG.md](CHANGELOG.md), dated the day of the tag: it
   becomes the release's notes. `scripts/check.sh` and the Release workflow refuse a version
   without one.
3. Merge, then tag the merged `main` and push the tag with git:
   `git switch main && git pull && git tag vX.Y.Z && git push origin vX.Y.Z`. The Release
   workflow checks and builds, then creates the release, with the builds and the notes. It
   refuses a tag that doesn't match `Cargo.toml`, or that already has a release: don't publish
   one from GitHub's Releases page, which creates the tag along with an empty release.

The window's title shows the version; **About...** (in the help, F1) also shows the build: the
commit for an executable built by CI (`APDU_STUDIO_COMMIT`), "local build" otherwise. It names
the smart card service with its version when the system gives it, as PC/SC has no call for it:
`WinSCard.dll`'s file version on Windows, `pcscd --version` with pcsc-lite (two seconds at most),
the macOS version for PCSC.framework. It is looked up once, in the background; without it, only
the name is shown.

## Build and run

Rust (stable), then:

```sh
cargo build --release
target/release/ApduStudio [options] [script.apdu]     # target\release\ApduStudio.exe on Windows
```

The release build is a single executable with no installer (7.5 MB on Windows).

| System | Smart card service | To build |
|---|---|---|
| Windows | Built in (winscard) | Nothing more |
| Linux | pcsc-lite: the `pcscd` service and its CCID driver | `pkg-config` and `libpcsclite-dev` (Debian, Ubuntu), `pcsc-lite-devel` (Fedora), `pcsclite` (Arch) |
| macOS | Built in (PCSC framework) | Nothing more |

What changes from one system to another:

- **SCardControl codes.** `SCARD_CTL_CODE(n)` is `0x00310000 | n << 2` on Windows and
  `0x42000000 + n` with pcsc-lite (Linux, macOS), so the same function has a different code.
- **CCID escape.** ApduStudio first asks the reader for its features (GET_FEATURE_REQUEST, PC/SC part
  10) and uses the code it gives for FEATURE_CCID_ESC_COMMAND. Readers that list none get the
  system's code: IOCTL_CCID_ESCAPE (`SCARD_CTL_CODE(3500)`) on Windows,
  IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE (`SCARD_CTL_CODE(1)`) with pcsc-lite. The exchanges say which
  code was used. The drivers refuse escape commands until they are allowed:
  - with Windows' own CCID driver, the reader's `EscapeCommandEnable` registry value (a DWORD) must
    be non-zero (a reader maker's driver may have its own setting);
  - with pcsc-lite, `ifdDriverOptions` in the CCID driver's `Info.plist` must include `0x0001`.
- **Log file.** On Windows the log goes next to the program. Elsewhere it goes
  to the folder ApduStudio was started from.

| Option | Effect |
|---|---|
| `--expert` | A run doesn't check the card's ATR against the script's `atr:` line |
| `--no-times` | No durations in the log |
| `--command-buffer N`, `--response-buffer N` | The longest command / answer, 1000–65536 bytes (default 65536) |
| `--demo` | Simulated readers instead of PC/SC: a card, and a SAM in a second reader (try them with `examples/demo.apdu` and `examples/js/`) |
| `--theme light`, `--theme dark` | The theme for this run only (else the one chosen in the window, kept between runs) |
| `--show help`, `--show about` | Opens the help or About at start (with `--screenshot`, to capture them) |
| `script.apdu`, `script.js` | Opens this script at start |

## The window

- **Connection bar** (top): the reader, the share mode and protocol, Connect or Disconnect (with
  what the reader does with the card: power down, reset, leave, eject). The second row shows the
  connection and the card's ATR, and holds the readings: readers' state (up to 64 readers), card
  state, reader info (with or without a card: a direct connection is opened for it when none is
  open) and the contactless card's UID (PC/SC part 3 GET DATA). An empty reader is waited for; Cancel or Esc
  stops waiting. Cards put in or taken out of the selected reader are noted in the exchanges;
  taking out the connected card offers **Reconnect**, which connects again the same way.
- **Script** (left): the commands with their step, expected answer and last result; a command
  to the reader shows "reader" before it. Run, Step (sends the selected command, to the card or
  the reader, and selects the next), Stop, iterations. The selected command is edited below the
  table (where it goes, its bytes, the expected answer, its step); Add, Delete, Up and Down
  change the list.
- **Exchanges** (centre): every command and answer of the session, with its time, channel,
  duration, verdict and the meaning of its status word; connections, readings and warnings in
  between. Click an exchange to see its bytes decoded by the standards that define them: the
  command by ISO/IEC 7816-4 (CLA, INS, P1/P2 of the common commands, case, Lc, Le; class FF
  by PC/SC part 3), the status word's category and meaning, and hex and ASCII dumps. Click a
  note with an ATR (Connected, Card state, Readers' state) to see the ATR decoded by ISO/IEC
  7816-3 and 7816-4 (interface bytes, historical bytes, TCK checked), and a contactless
  card's ATR as PC/SC part 3 builds it. Answer data that is BER-TLV (an FCI, an FCP, GET DATA
  objects) is shown object by object, with the ISO/IEC 7816-4 names and codings. Hovering a
  field's bytes (or an ATR) shows them whole, past the eight shown, with **Copy**. **Copy detail**
  copies what the detail decodes as text, one field per line with its clause. **Find** shows
  the entries holding a hex or text string, and **Problems only** keeps failures, status words
  other than 9000 and 61xx, warnings and errors.
- **Command line** (bottom): an APDU in hex. **Follow 61xx / 6Cxx** (off at first, kept in the
  settings) sends GET RESPONSE after 61xx and the command again with the right Le after 6Cxx;
  every command sent is shown, and the whole answer is what a script compares. The CCID
  escape, the log file and the status line are below it.
- **Help** (F1, or `?` at the top right): a window beside the work, with a topic list and a
  search box. It covers each part of the window, the CCID escape, the readings, the script
  format and the expected answers, the log file, the settings, the options and the keys, and
  shows the version. Its text is data in `src/app/help.rs`.

| Key | Does |
|---|---|
| Enter | Transmit the command line |
| Up, Down | The command line's history |
| F5, F6 | Run the script, Step |
| Esc | Stop the run, stop waiting for a card, or close the help |
| Ctrl+O, Ctrl+S | Open, save the script |
| F1 | The help: functions, scripts, options, keys |

On macOS, Cmd takes the place of Ctrl.

Colour only marks state: green passed, red failed, amber warning, blue what was sent. Both
palettes are checked by a test for contrast (text 7:1, marks 4.5:1). In the light theme the
panels are a step darker than the white tables and fields they hold. The interface's text is set
in Ubuntu Regular; a command or description too long for its row ends with "…", and the row's
tooltip shows it whole.

## Scripts (`.apdu`)

```text
apdustudio-script 1                       <- the format and its version
# A comment.
atr: 3B 88 80 01 00 00 00 00 77 81 80 00 7F

step: Select the master file              <- what the next command does
card: 00 A4 00 00 02 3F 00                <- an APDU, sent to the card with SCardTransmit
expect: 90 00                             <- its expected answer

step: Select the application
card: 00 A4 04 00 07                      <- an indented line continues the one above
      A0 00 00 00 04 10 10
expect: 6F *                              <- ? matches any digit, a final * stops comparing

step: Firmware version
reader: <the reader's escape command>     <- to the reader, as a CCID escape (SCardControl)

step: Verify PIN (template)
card: 00 20 00 80 04 <PIN, 4 bytes>       <- a placeholder: skipped until filled in
expect: 90 00
```

- The first line is `apdustudio-script 1`; a script for a newer format is refused, with a word
  on why. Every other line is blank, a comment (`#`), a keyword line (`atr:`, `step:`, `card:`,
  `reader:`, `expect:`) or the continuation of the line above (it starts with a space or a tab).
- A mistake (an unknown keyword, a digit missing, an `expect:` with no command) stops the opening
  and names its line, in the window and in `apdustudio-cli`.
- The answer is compared byte by byte with `expect:`, case and spaces aside. Without a final `*`
  the lengths must be equal. A difference names the byte, counted from 1: "byte 1 is 6A,
  expected 90".
- Before a run, ApduStudio compares the card's ATR with the `atr:` line. `--expert` skips this
  check.
- A VERIFY (class `0x`, INS `20`) that fails stops the run, so a wrong PIN isn't presented again.
  Failing means not the expected answer when one is given (a wrong-PIN test expects `63Cx`), else
  not `9000`.
- A command with an expected answer passes when the answer matches, whatever its status word (a
  test that expects `6D00` and gets it passes). A card command without one should succeed, so
  its status word decides, by its ISO/IEC 7816-4 category:

  | Status word | Result |
  |---|---|
  | `9000`, `61xx` (normal processing) | ok, green |
  | `62xx`, `63xx` (warning processing) | warn, amber: counted apart, the run doesn't fail |
  | `64xx` to `6Fxx` (execution or checking error, such as `6D00`) | fail, red |
  | Outside ISO/IEC 7816-4 (defined by the card) | warn, amber |

  A reader's answer to an escape command has no status word: with nothing expected, any answer
  passes. Step judges a command the same way. A command typed in the command line isn't judged;
  in the exchanges, its status word's meaning takes its category's colour.
- A script holds up to 10,000 commands.

## JavaScript scripts (`.js`)

When a sequence can't be written in advance, a script in JavaScript computes it. ApduStudio
provides the generic tools (the card, bytes, BER-TLV, cryptography, checks, questions, files);
what a family of cards needs (GlobalPlatform, Calypso, DESFire, IAS-ECC, EMV...) lives in
JavaScript libraries that scripts import.

```js
// @ts-check
import { reader, apdu, step, expect } from "apdustudio";
import { cmac, random } from "apdustudio/crypto";

export const meta = { description: "Reads a challenge and computes its MAC", api: 1 };
export const params = { key: { label: "Test key", type: "hex", bytes: 16 } };

export default function ({ key }) {
  const card = reader();
  step("Get a challenge");
  const r = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00");
  expect(r.data).toHaveLength(8);
  console.log("MAC", cmac.aes(key, r.data));
}
```

- Each command is judged, counted and reported as a `.apdu` script's. `expect()` and
  `.expect()` stop the run on a failure; `expect.soft()` and `.check()` count it and go on.
- The window opens `.js` files: the Script panel shows the description, the parameters (asked in
  a form before the run) and the steps. The script is edited in your editor; ApduStudio reads it
  again when it is saved, and **Open in** goes to the line where a run stopped. The editor is
  the program chosen in the Script panel, else Visual Studio Code when it is installed, else
  Notepad (TextEdit on macOS, the desktop's application on Linux); never Windows' own action for
  `.js` files, which runs them. Visual Studio Code, Cursor, Sublime Text, Zed, Notepad++ and the
  JetBrains IDEs go to the line.
- A script reads in its folder, the library folders and its output folder (`out/` beside it),
  and writes in its output folder. Elsewhere, the window asks, and `apdustudio-cli` needs
  `--allow-read` or `--allow-write`.
- A script decodes what it reads down to the bit (`Bits`, `BitWriter`): `send(command,
  { decode })` attaches the tree to the exchange, which the detail shows field by field, its bit
  fields with their bits. A library names its sector's BER-TLV tags with a dictionary given to
  `tlv()`, without reading BER-TLV again. `show()` shows a value (a dump, a tree, a table) and
  `form()` asks several values in one dialog.
- A script that needs several readers, a card and a SAM say, names them in `meta.readers`
  (`readers: ["card", "sam"]`) and reaches each with `reader("sam")`. The first is the connected
  card; **Run** asks the others' readers (`--reader sam=R` in a terminal), and the exchanges and
  the report name each command's alias. A reader also reconnects (`reconnect()`, the card reset
  or unpowered), disconnects, and sends CCID escape commands with a control code of its choice.
- **Registered decoders** decode every exchange, also those typed by hand or sent by a `.apdu`
  script: a JavaScript module that exports `decode(exchange, context)`, added with
  **Decoders** above the exchanges (or `--decoder` in a terminal). It gets the application
  and the file last selected, and the SFI, record or offset a command reads.
- The cryptography covers DES, TDES and AES, CMAC and the ISO/IEC 9797-1 MACs, SHA-1 to
  SHA-512 and HMAC, RSA (the raw operation for EMV's certificates, PKCS#1 v1.5 and PSS, OAEP)
  and elliptic curves (NIST P-256 to P-521 and Brainpool: ECDH, ECDSA, the points' arithmetic
  for PACE), with keys in SPKI and PKCS#8.
- The command line's **JS** mode is a console, as in a browser's developer tools: it evaluates
  JavaScript with the connected card (`reader().send("00 84 00 00 08")`), the API's functions
  as globals and its variables kept from one entry to the next. The entries, their values and
  their commands show together in the exchanges.
- `apdustudio-cli init` writes `apdustudio.d.ts` and `jsconfig.json`, so VS Code completes and
  checks scripts; `apdustudio-cli run --watch` runs a script again each time it is saved.
- The engine is [QuickJS](https://github.com/quickjs-ng/quickjs), through
  [`rquickjs`](https://crates.io/crates/rquickjs): ES2023 modules, synchronous calls, 256 MB of
  memory per run.

The reference is [docs/js-api.md](docs/js-api.md); [examples/js/](examples/js/) holds examples
that run with `--demo`, and [docs/js-scripts.md](docs/js-scripts.md) the design and what later
versions add.

## Running scripts from a terminal

`apdustudio-cli`, shipped beside the window's program, runs scripts without a window: from a
terminal or another program, on a test bench, in CI. It uses the window's runner, so a script
passes or fails in both alike, and `--log` writes the same log.

```sh
apdustudio-cli readers                       # the readers, and the card in each
apdustudio-cli run tests.apdu --reader Contactless --iterations 3 --log run.log
apdustudio-cli run examples/demo.apdu --demo # the simulated reader and card
apdustudio-cli run examples/js/verify-pin.js --demo --param pin=31323335 --json
apdustudio-cli init                          # apdustudio.d.ts and jsconfig.json, for an editor
```

| Option of `run` | Does |
|---|---|
| `--reader R` | The reader: its name, part of it, or its number in `readers` (default: the first) |
| `--reader ALIAS=R` | The reader of an alias of a JavaScript script's `meta.readers` |
| `--iterations N` | Run the script N times |
| `--share shared\|exclusive`, `--protocol any\|t0\|t1` | How to connect |
| `--follow-up` | Follow 61xx and 6Cxx, as the window's box does |
| `--no-atr-check` | Run even if the card's ATR isn't the script's `atr:` line |
| `--log FILE` | Write the log to FILE |
| `--disconnect leave\|reset\|unpower` | What to do with the card at the end (default leave) |
| `--json` | JSON lines instead of the report: exchanges, messages, checks, files, summary |
| `--timeout SECONDS` | Stop the run after that time |
| `--param NAME=VALUE` | A JavaScript script's parameter, or the answer to its question |
| `--lib DIR` | A folder of JavaScript libraries, before those set in the window |
| `--decoder MODULE` | A JavaScript module that decodes every exchange, before those set in the window |
| `--no-decoders` | Not the decoders set in the window |
| `--out DIR` | A JavaScript script's output folder (default `out/` beside it) |
| `--allow-read PATH`, `--allow-write PATH` | Let a JavaScript script read or write beyond its folders |
| `--no-input` | Never ask: what isn't given takes its default, else stops the run |
| `--watch` | Run again each time the script, or a module it imports, is saved; Ctrl+C ends |

It prints the report as it goes, and its exit code says how it went: **0** no command or check
failed (warnings don't fail a run), **1** a command or a check failed, **2** the run couldn't
start (no service, reader or card, an unreadable or wrong script, another ATR, a parameter with
no value), **3** a JavaScript script stopped on an error of its own (an exception, a question
with no answer, the time limit), **64** a mistake in the command line. The JSON lines are
described in [docs/js-api.md](docs/js-api.md#json-lines). It is a console program of its own because the window's program can't give a terminal its
output and exit code on Windows. `--version` prints the version and the build.

## Agents (MCP)

An agent (Claude Code, Claude Desktop, any MCP client) works with the card in a reader through
`apdustudio-cli mcp`, an MCP server on its standard input and output. Its session stays open
between the agent's calls: the selected application and the card's state are kept, so the agent
can explore a card in a dialogue, or write a library against it.

The client starts `apdustudio-cli mcp` itself; register it once, for every folder:

| Client | Setup |
|---|---|
| Claude Code | `claude mcp add -s user apdustudio -- C:\Tools\ApduStudio\apdustudio-cli.exe mcp` |
| Gemini CLI | `gemini mcp add -s user apdustudio C:\Tools\ApduStudio\apdustudio-cli.exe mcp` |
| Antigravity CLI | `agy mcp add apdustudio C:\Tools\ApduStudio\apdustudio-cli.exe mcp` |
| Codex CLI | `codex mcp add apdustudio -- C:\Tools\ApduStudio\apdustudio-cli.exe mcp` |
| VS Code | **MCP: Add Server...** in the command palette, a command (stdio): `C:\Tools\ApduStudio\apdustudio-cli.exe mcp` |

Claude Desktop and most other clients take this entry in their MCP settings file (for Claude
Desktop, `%APPDATA%\Claude\claude_desktop_config.json`, then restart it):

```json
{
  "mcpServers": {
    "apdustudio": {
      "command": "C:\\Tools\\ApduStudio\\apdustudio-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

Clients give a tool's call a time limit: Codex CLI 0.177 waits 300 seconds, which
`tool_timeout_sec` changes in its `[mcp_servers.apdustudio]` table. When the time runs out on a
command waiting for the person's approval, Codex cancels the call and the window drops the
approval: the command isn't sent. Codex CLI asks before the tools that don't only read
(`connect`, `disconnect`, `send`, `run`, `eval`); `codex exec` can't ask, and refuses them
unless that table has `default_tools_approval_mode = "approve"`. ApduStudio still guards the
card: in the window the person approves the commands that don't only read, and without it
they aren't sent (unless `--allow-all-commands`). Antigravity CLI asks before the first use of a
server's tools, except with `-p`, where it can't ask: allow them first with the rule
`mcp(apdustudio/*)` in `permissions.allow` of its settings. The window names the agent as its
client introduces itself (Claude Code, antigravity-client, Codex...).

| Tool | Does |
|---|---|
| `readers` | The readers, the card in each with its ATR, and the reading commands the libraries declare |
| `connect`, `disconnect` | A reader, with the share mode and protocol; the card left, reset or unpowered |
| `send` | One command to the card, or a CCID escape command to its reader: the answer, its status word, and both decoded |
| `describe` | A script's description and parameters, or a `.apdu` script's commands |
| `run` | A `.apdu` or `.js` script with its parameters: the exchanges and the summary, as `--json` writes them |
| `eval` | JavaScript in the session's engine, with the API and the libraries; its variables last from one call to the next |
| `exchanges` | The session's exchanges, from a given number |

**Task prompts.** Four prompts start a task with its method: `explore_card` (find what a card
holds, with reading commands, and report it in a table), `write_library` (a JavaScript library
and a decoder for a card, tried on it, with a test script), `test_script` (a session's
exchanges as a `.apdu` or `.js` test script, run until it passes) and `explain_exchange` (a
command and its answer, field by field). A client that lists a server's prompts offers them as
commands, their arguments optional (in Claude Code, `/mcp__apdustudio__explore_card`); for
the others, the help's Agents (MCP) topic shows each one with a Copy button, to paste into the
agent.

**With the window open**, `apdustudio-cli mcp` passes the agent's calls to it through a local
channel (a named pipe on Windows, a Unix socket elsewhere; never the network). The agent then
uses the window's connection, library folders and decoders; its calls and their exchanges show
in the exchanges, the status bar names it, and Esc (or **Stop**) stops its call. A call waits
while a run, a dialog or a command of the person's is going on.

**Reading only, by default.** Commands that read go at once: SELECT, READ BINARY, READ RECORD,
GET DATA, GET CHALLENGE and GET RESPONSE in the ISO/IEC 7816-4 interindustry class, PC/SC's GET
DATA and READ BINARY (class `FF`), and the commands the libraries declare as reading (see
[docs/js-api.md](docs/js-api.md#reading-commands)). Any other command (one that writes, verifies
a PIN or authenticates, of a proprietary class, a CCID escape command) waits for the person's
answer in the window: **Send**, **Allow ... for the session** (that CLA and INS, until
ApduStudio closes), or **Refuse**. A `.apdu` script is asked once, before it runs, with the
commands that don't only read. Without the window, `apdustudio-cli mcp` serves the agent itself
and sends reading commands only.

| Option of `mcp` | Does |
|---|---|
| `--allow-all-commands` | Without the window, let every command go |
| `--no-window` | Serve the agent here even when the window is open (`--demo` does too) |
| `--lib`, `--decoder`, `--no-decoders`, `--allow-read`, `--allow-write` | As for `run`, without the window |

Test cards only: the commands, the answers and what a script prints (keys included) reach the
agent's model. `run` stops after 300 seconds and `eval` after 60, unless their `timeout` says
otherwise. The agent's scripts ask no question: `params` gives the values, the defaults the
rest.

## Settings

The theme chosen in the window (System, Light or Dark), the **Follow 61xx / 6Cxx** box, the
JavaScript library folders, the editor scripts open in and the registered decoders are kept for
the next runs, in `ApduStudio.toml`:

| System | File |
|---|---|
| Windows | `%APPDATA%\ApduStudio\ApduStudio.toml` |
| Linux | `$XDG_CONFIG_HOME/apdu-studio/ApduStudio.toml` (else `~/.config/apdu-studio/`) |
| macOS | `~/Library/Application Support/ApduStudio/ApduStudio.toml` |

```toml
# ApduStudio settings
version = 1
# system, light or dark
theme = "dark"
# send GET RESPONSE after 61xx and the command again after 6Cxx: true or false
follow_up = false
# the folders JavaScript scripts import libraries from
libraries = ['C:\cards\lib']
# the program JavaScript scripts open in
editor = 'C:\Program Files\Notepad++\notepad++.exe'
# the JavaScript modules that decode every exchange
decoders = ['C:\cards\lib\calypso\decoder.js']
```

- The file is written when a setting changes, through a temporary file renamed over the old
  one. If it can't be written, the change still holds for this run and the status line says why.
- A missing file, or a value ApduStudio can't read, gives the system's theme. A file that can't be
  read at all is reported at start.
- `--theme` sets the theme for one run and leaves the file alone.
- A file written by a newer ApduStudio (a higher `version`) is read for what this version knows,
  and never written over.

## The log file

**Start log** writes `ApduStudio.log` (next to the executable on Windows, in the folder ApduStudio was
started from elsewhere). Each command, its answer and its check are written as below, with the
time taken unless `--no-times` is given; a run writes its report, laid out the same way, which
is also what `apdustudio-cli` prints:

```text
Run of demo.apdu, 1 iteration

Iteration 1 of 1
[4] Read record 1, SFI 1
    card    00 B2 01 0C 00
    answer  6A 83  (3 ms)
    expect  90 00
    failed  byte 1 is 6A, expected 90

Result: 6 commands, 4 passed, 1 warning, 1 failed
Time: 164 ms in all, 164 ms per iteration
```

ApduStudio flushes every line as it is written. If a write fails, ApduStudio closes the log and
says so; it never keeps logging with lines missing. Errors of the smart card service name their
PC/SC constant and code, such as "The reader has no card (SCARD_E_NO_SMARTCARD, 0x8010000C)".

The window never freezes: every reader call runs on a thread of its own, and Stop or Esc ends a
run after the command in progress.

## Code

| Module | Role |
|---|---|
| `reader.rs` | The `CardSystem` / `CardLink` traits: real PC/SC (`pcsc` crate), plus a scriptable fake reader |
| `worker.rs` | The thread that owns the PC/SC service and the card connection |
| `card.rs` | Transmit (and following 61xx and 6Cxx), the standard control codes, Reader info (attributes, part 10 features) and the texts for their results and errors |
| `lib.rs` | The library both programs use; `main.rs` starts the window, `bin/apdustudio-cli.rs` the terminal program |
| `cli.rs` | `apdustudio-cli`: its command line, the runs (`.apdu` and `.js`), JSON lines and the exit codes |
| `iso.rs` | ISO 7816-4: status word meanings, command fields, instruction names, hex dump |
| `decode.rs` | The detail's decoding: ATR (ISO/IEC 7816-3, historical bytes per 7816-4, PC/SC part 3 contactless), command header and case, status word category |
| `tlv.rs` | Answer data read as BER-TLV, with the ISO/IEC 7816-4 tag names and codings |
| `scenario.rs` | The `.apdu` format: reading (with the line of a mistake), writing, hex and answer comparison |
| `runner.rs` | A run, one command per step, to the card or the reader, with its report (also the log's layout); JavaScript runs use it to judge and count their commands |
| `js/` | JavaScript scripts: the engine on its own thread (`engine.rs`), the requests it sends to its host (`host.rs`), the native functions (`native.rs`), the run's accounts (`session.rs`), file permissions (`fs.rs`), the API's modules written in JavaScript (`lib/`) and `apdustudio.d.ts` |
| `crypto.rs` | DES, TDES, AES, CMAC, ISO/IEC 9797-1 MACs, SHA and HMAC, for `apdustudio/crypto` |
| `journal.rs` | The log file |
| `settings.rs` | The settings kept between runs (`ApduStudio.toml`) |
| `stack.rs` | The version of the system's smart card stack, for About |
| `demo.rs` | `--demo`: the fake reader with a scripted card |
| `icon.rs` | The icon's and Ialto's logo's pixels, for the window, About and the help |
| `app/` | The window: state and frame loop (`mod.rs`), `actions`, `run`, `script` (JavaScript runs), `editing`, `files`, `transcript` (the exchanges), `main_view`, `detail`, `dialogs`, `help` (the help and its topics), `widgets` (theme) |

The icon is "AP" over "DU", white and amber on a slate square, drawn with strokes rather than a
font. Its source is `assets/icon.svg`, with `assets/icon-small.svg` (heavier strokes, less margin)
for 16 to 32 pixels. `assets/icon-256.png` (the window, About, the help) and `assets/icon.ico`
(16 to 32 px from the small drawing, 48 to 256 px from the other) are rendered from them, for
example with [resvg](https://github.com/linebender/resvg); render them again when an SVG changes. On Windows,
`build.rs` puts the `.ico` and the version details into the executable, which needs the Windows
SDK's resource compiler (`rc.exe`, installed with Visual Studio's C++ tools).

Ialto's logo, at the foot of About with the copyright and a link to ialto.com, is `assets/ialto-logo.svg`,
rendered 160 px high as `assets/ialto-logo.png`. Its white letters have a black outline, so the
same picture reads on both themes.

The interface's font, `assets/fonts/Ubuntu-Regular.ttf`, comes from the Ubuntu font family
(Google Fonts' copy), under the Ubuntu Font Licence (`assets/fonts/UFL.txt`), which allows
distributing it with the program. egui's own fonts (Hack for monospace, Ubuntu Light, emoji) stay
as fallbacks.

## Tests

```sh
cargo test                                   # everything, with the fake reader: no hardware needed
cargo test real -- --ignored --nocapture     # read only, against the real PC/SC service
```

The tests drive the window's state against the fake reader, and draw the whole window headless
in both themes. The ignored live tests list readers, read their states, and connect in shared
mode to read the card's state and the reader's info. They send no APDU and disconnect with
Leave Card, so any card can stay in the reader.

`golden_dump` (also ignored) writes the statuses, what was sent, the log and the exchanges for
several script runs. To prove a change kept the behaviour, run it before and after and compare
the outputs:

```sh
GOLDEN_OUT=before.txt cargo test golden -- --ignored
```

To look at the window after a change, capture it with the demo reader (the capture runs the
script and opens the first answer in detail; `--show help` or `--show about` captures those):

```sh
target\release\ApduStudio.exe --demo examples\demo.apdu --theme dark --screenshot shot.png
```

Checks are run locally, before pushing; GitHub's CI minutes are kept for releases:

```sh
scripts/check.sh                    # the version's notes, format, clippy and the tests, for this system
scripts/check.sh --cross            # also clippy for the other systems' targets
scripts/check.sh --cross --release  # and the release build
```

`--cross` checks the targets rustup has (`rustup target add x86_64-unknown-linux-gnu
aarch64-apple-darwin x86_64-pc-windows-msvc`); clippy doesn't link, so no PC/SC library for the
other system is needed.

Nothing on GitHub runs by itself, neither for pull requests nor for pushes to `main`:

| Workflow | When | What |
|---|---|---|
| `release.yml` | A version tag `vX.Y.Z` | The checks on Windows, Linux and macOS (`ci.yml`), the three builds (`build.yml`), then the release, with the version's section of `CHANGELOG.md` as its notes |
| `ci.yml` | By hand: Actions, CI, Run workflow | The checks on Windows and Linux; macOS and the builds if ticked |
| `build.yml` | By hand: Actions, Build, Run workflow | The three builds, kept as the run's artifacts for 90 days |

Linux is built in an AlmaLinux 8 container, so the executable needs glibc 2.28 at most;
`.github/scripts/check-linux-abi.sh` refuses a build that needs a newer glibc or links a library
not every system has. It can check any Linux build: `check-linux-abi.sh target/release/ApduStudio`
(`MAX_GLIBC` sets another limit). Then the build is started on eleven distributions, in their
containers, with only the packages the Download section lists: under Xvfb, with Mesa's software
OpenGL, `ApduStudio --demo --screenshot` must draw its window and save it. The screenshots are
the run's `screenshot-*` artifacts, kept for a week.

## Licence

Copyright 2026 Ialto. ApduStudio is distributed under the Apache License, Version 2.0: see
[LICENSE](LICENSE) and [NOTICE](NOTICE). The Ialto name and logo belong to Ialto and aren't
covered by that licence. The interface's font is under the Ubuntu Font Licence
(`assets/fonts/UFL.txt`).
