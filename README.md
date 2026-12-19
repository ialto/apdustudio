# ApduStudio

A tool for testing smart cards through PC/SC, on Windows, Linux and macOS: connect to a card, send
APDUs, run scripts that check each answer, and keep a log of everything sent and received. Scripts
are fixed sequences (`.apdu`) or JavaScript (`.js`) when commands must be computed: cryptograms,
secure messaging, loops, decisions on the card's answers.

Made by [Ialto](https://ialto.com) and distributed under the Apache License 2.0 (see
[Licence](#licence)). The documentation is also a site:
[ialto.github.io/apdustudio](https://ialto.github.io/apdustudio/).

![ApduStudio after a run of examples/first-steps.apdu on the demo reader](docs/screenshot.png)

## Try it

With your reader and a card:

1. Get the programs: the archive for your system, unpacked (see [Download](#download)), or a
   build of your own (see [Build and run](#build-and-run)). On Linux, the smart card service
   must be running (`pcscd`, see [Download](#download)).
2. Plug the reader in, put a card in it, and see what ApduStudio sees, from the archive's folder
   (`./` works in PowerShell too):

   ```sh
   ./apdustudio-cli readers
   ```

   Each reader is listed, with the card in it and the card's ATR.
3. Start the window (`./ApduStudio`), choose the reader and press **Connect**. Click the
   Connected note in the exchanges: the card's ATR is decoded byte by byte. For a contactless
   card, the UID is one of the readings, beside the ATR.
4. Send a command that only reads, the SELECT of the master file for one: type
   `00 A4 00 00 02 3F 00` in the command line, at the bottom, and press Enter. Click the
   exchange to see the command and the answer decoded. Keep what writes, presents a PIN or
   authenticates for test cards: a wrong PIN or key counts against the card's tries.

Without a card, `--demo` gives simulated readers, a card's and a SAM's, and a simulated phone
holding a contactless card:

```sh
./ApduStudio --demo examples/first-steps.apdu
```

Press **F5**: the four commands pass, each answer checked. `examples/demo.apdu` shows what a
failure looks like: reading a record the card doesn't have fails on purpose, and the PIN's
template is skipped until you type the PIN in it. In a terminal, a JavaScript script computes a
MAC and checks it:

```sh
./apdustudio-cli run examples/js/challenge-mac.js --demo
```

Then, with your reader:

- [send commands by hand](#the-window), and read their answers decoded;
- [write a `.apdu` script](#scripts-apdu), a fixed sequence that checks each answer;
- [write a JavaScript script](#javascript-scripts-js) when commands must be computed;
- [run scripts from a terminal](#running-scripts-from-a-terminal), on a test bench or in its CI, with exit codes and JSON lines;
- [let an agent drive the card](#agents-mcp) (Claude Code, Codex...), with your approval;
- [use a phone as a contactless reader](#a-phone-as-a-contactless-reader), over the local
  network.

## Download

The latest release's files: [github.com/ialto/apdustudio/releases/latest](https://github.com/ialto/apdustudio/releases/latest).

| Where | What | Kept |
|---|---|---|
| **Releases** (one per `vX.Y.Z` tag) | `ApduStudio-windows-x64.zip`, `ApduStudio-linux-x64.tar.gz`, `ApduStudio-macos-arm64.tar.gz`: both programs in each, `ApduStudio` and `apdustudio-cli`, with the licences (`LICENSE`, `NOTICE`, the crates' in `THIRD-PARTY-NOTICES.txt`); `SHA256SUMS.txt`, their SHA-256 | For good |
| **Actions**, a Build (or CI with "build") run started by hand, Artifacts | The same files, in `ApduStudio-Windows`, `ApduStudio-Linux`, `ApduStudio-macOS` | 90 days |

A release's `SHA256SUMS.txt` tells a file came whole: `sha256sum -c --ignore-missing
SHA256SUMS.txt` on Linux, `shasum -a 256 -c --ignore-missing SHA256SUMS.txt` on macOS,
`Get-FileHash ApduStudio-windows-x64.zip` on Windows (compare with its line). None of the files
is signed:

- **Windows:** unzip it in a folder, `C:\Tools\ApduStudio` say (add it to the `PATH` to type
  `apdustudio-cli` anywhere). SmartScreen may warn on the first start ("More info", then "Run
  anyway").
- **macOS (Apple silicon):** unpack it (a double-click, or `tar -xzf
  ApduStudio-macos-arm64.tar.gz`): the folder `ApduStudio-macos-arm64` holds the programs. Then
  remove the download's quarantine: `xattr -dr com.apple.quarantine ApduStudio-macos-arm64`, or
  Control-click `ApduStudio` and choose Open.
- **Linux (x64):** unpack it (`tar -xzf ApduStudio-linux-x64.tar.gz`): the folder
  `ApduStudio-linux-x64` holds the programs. It needs glibc 2.28 or later: Debian 10, Ubuntu 20.04, RHEL 8 and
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

The window's title shows the version; **About...** (in the help, F1) also shows the build: the
commit for an executable built by CI (`APDU_STUDIO_COMMIT`), "local build" otherwise. It names
the smart card service with its version when the system gives it, as PC/SC has no call for it:
`WinSCard.dll`'s file version on Windows, `pcscd --version` with pcsc-lite (two seconds at most),
the macOS version for PCSC.framework. It is looked up once, in the background; without it, only
the name is shown.

## Build and run

Rust, at the version `rust-toolchain.toml` names (rustup installs it by itself), then:

```sh
cargo build --release
target/release/ApduStudio [options] [script.apdu]     # target\release\ApduStudio.exe on Windows
```

The release build is two executables with no installer (on Windows, about 10 MB for the window
and 3 MB for `apdustudio-cli`).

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
| `--demo` | Simulated readers instead of PC/SC: a card, and a SAM in a second reader (try them with `examples/first-steps.apdu`, which passes, `examples/demo.apdu`, which fails twice on purpose, and `examples/js/`). The demo card answers SELECT (the master file `3F 00`, the application `F0 41 50 44 55 01`, with or without Le), GET CHALLENGE (8 or 4 bytes), READ RECORD (two records in SFI 2, none in SFI 1: `6A 83`), VERIFY with any PIN or without one (`63 C2`, two tries left, never fewer), GET DATA `80 CA DF 20` (`61 05`) and its GET RESPONSE; other commands get `6D 00`. After them, a simulated phone, `Phone Demo (NFC)`, holds a contactless card whose application answers as the demo card. A demo window takes no agent's calls, and listens for no phone |
| `--theme light`, `--theme dark` | The theme for this run only (else the one chosen in the window, kept between runs) |
| `--show help`, `--show about` | Opens the help or About at start (with `--screenshot`, to capture them) |
| `--show approval` | With `--demo`: the approval an agent's VERIFY asks, to look at it or capture it; nothing is sent |
| `--show phones`, `--show pairing` | Opens the Phones dialog at start; `pairing`, with `--demo`, with a sample of the pairing's code |
| `--help`, `--version` | Open the help, or About with the version, at start: the window has no console. An option it doesn't know is said in the exchanges |
| `script.apdu`, `script.js` | Opens this script at start |

## The window

- **Connection bar** (top): the reader, the share mode and protocol, Connect or Disconnect (with
  what the reader does with the card: power down, reset, leave, eject). The second row shows the
  connection and the card's ATR, and holds the readings: readers' state (up to 64 readers), card
  state, reader info (with or without a card: a direct connection is opened for it when none is
  open) and the contactless card's UID (PC/SC part 3 GET DATA). An empty reader is waited for; Cancel or Esc
  stops waiting. Cards put in or taken out of the selected reader are noted in the exchanges;
  taking out the connected card offers **Reconnect**, which connects again the same way.
- **Script** (left): **Open...** a script, or one of the last ones from the list beside it;
  the commands with their step, expected answer and last result; a command
  to the reader shows "reader" before it. Run, Step (sends the selected command, to the card or
  the reader, and selects the next), Stop, iterations. The selected command is edited below the
  table (where it goes, its bytes, the expected answer, its step); Add, Delete, Up and Down
  change the list.
- **Exchanges** (right): every command and answer of the session, with its time, channel,
  duration, verdict and the meaning of its status word; connections, readings and warnings in
  between. Click an exchange to see its bytes decoded by the standards that define them: the
  command by ISO/IEC 7816-4 (CLA, INS, P1/P2 of the common commands, case, Lc, Le; class FF
  by PC/SC part 3), the status word's category and meaning, and hex and ASCII dumps. Click a
  note with an ATR (Connected, Card state, Readers' state) to see the ATR decoded by ISO/IEC
  7816-3 and 7816-4 (interface bytes, historical bytes, TCK checked), and a contactless
  card's ATR as PC/SC part 3 builds it. Answer data that is BER-TLV (an FCI, an FCP, GET DATA
  objects) is shown object by object, with the ISO/IEC 7816-4 names and codings. Hovering a
  field's bytes (or an ATR) shows them whole, past the eight shown, with **Copy**. **Copy detail**
  copies what the detail decodes as text, one field per line with its clause. **Add to
  script** makes an exchange a row of the script, expecting its answer's length and status
  word (`?? ?? 90 00`): an exploration by hand becomes a test. **Find** shows the entries
  holding a hex or text string, and **Problems only** keeps failures, status words other than
  9000 and 61xx, warnings and errors. **Save...** writes the exchanges shown in a file, as text
  or as JSON lines (`.jsonl`, the fields of the agents' `exchanges` tool); **Copy** copies them.
  The **Decoders** window also sets the library folders, without a script open.
- **Command line** (bottom): an APDU in hex. **Follow 61xx / 6Cxx** (off at first, kept in the
  settings) sends GET RESPONSE after 61xx and the command again with the right Le after 6Cxx;
  every command sent is shown, and the whole answer is what a script compares. The CCID
  escape, the log file and the status line are below it.
- **Help** (F1, or `?` at the top right): a window beside the work, with a topic list and a
  search box. It covers each part of the window, the CCID escape, the readings, the script
  format and the expected answers, the log file, the settings, the options and the keys, and
  shows the version.

| Key | Does |
|---|---|
| Enter | Transmit the command line |
| Up, Down | The command line's history, kept from one session to the next with the CCID escape's and the chosen reader |
| F5, F6 | Run the script, Step |
| Esc | Stop the run, stop waiting for a card or for a reader's answer, or close the help |
| Ctrl+O, Ctrl+S | Open, save the script |
| Shift+Enter | A new line in the JavaScript console (Enter evaluates) |
| F1 | The help: functions, scripts, options, keys |

On macOS, Cmd takes the place of Ctrl.

Colour only marks state: green passed, red failed, amber warning, blue what was sent. Both
palettes are checked by a test for contrast (text 7:1, marks 4.5:1). In the light theme the
panels are a step darker than the white tables and fields they hold. The interface's text is set
in Ubuntu Regular; a command or description too long for its row ends with "…", and the row's
tooltip shows it whole.

## A phone as a contactless reader

A phone with NFC and ApduStudio for Android acts as a contactless reader over the local
network: hold a card against its back. The phone is listed after PC/SC's readers, as
`Phone Pixel 6 (NFC)`, in the window, in `apdustudio-cli` and for agents alike. It sends the
card the commands and brings back the answers; ApduStudio builds the contactless card's ATR as
PC/SC part 3 does, and the phone answers PC/SC's GET DATA (`FF CA`, the UID) itself. The
protocol between them is in [docs/phone-link.md](docs/phone-link.md).

**ApduStudio listens on the network only when you say so.** Nothing listens until you tick
**Listen for the paired phones** in the **Phones...** dialog (a green dot beside the button
says it listens), or give `--phones` to `apdustudio-cli readers`, `send` or `run`; listening
stops when the window closes or the command ends. It listens on port 47400 (`phone_port` in
the [settings](#settings)) and takes connections from the local network only (private IPv4
ranges, link-local, unique local IPv6): a barrier to a relay through the internet, not proof
against a VPN or a tunnel. Only a paired phone gets past the TLS 1.3 handshake, each end
checking the other's certificate. On Windows, the first listening may bring the firewall's
question: allow ApduStudio on private networks. JavaScript scripts still have no network: a
script sees a reader, never the link.

**Pairing.** **Pair a phone...** in the Phones dialog, or `apdustudio-cli phone pair`, shows a
code to scan with the app: the PC's address, the port, the fingerprint of ApduStudio's
certificate, and a token valid once, for two minutes. The window, or the terminal, then asks:
"Pair Pixel 6? It will be able to act as a reader for ApduStudio." The settings keep the
phone's name and its certificate's fingerprint; **Forget**, or `apdustudio-cli phone forget`,
ends the pairing. ApduStudio makes its key and certificate the first time it listens, and keeps
them beside its settings, in `ApduStudio-phone-link.pem`.

What a phone does differently from a USB reader:

- **Power down** is refused, as no call turns the phone's field off: take the card away and lay
  it back, or disconnect with Leave or Reset. Reset turns the phone's reader mode off and on.
- A CCID escape command is a USB reader's own: a phone refuses it.
- A command longer than the phone sends, or an extended APDU when it takes none, is refused
  before it goes, with the phone's limit.
- A card moved away from the phone is lost: the window says so, and **Reconnect** connects
  again once it is back.

An agent reaches phones through the window only: its commands to a phone wait for the same
approval as to any reader, and the phone approves nothing. `apdustudio-cli mcp` alone lists no
phone and opens no port. With `--demo`, the simulated phone is listed and nothing listens.

## Scripts (`.apdu`)

```text
apdustudio-script 1                       <- the format and its version
# A comment.
atr: 3B 88 80 01 00 00 00 00 77 81 80 00 7F

step: Select the master file              <- what the next command does
card: 00 A4 00 00 02 3F 00                <- an APDU, sent to the card with SCardTransmit
expect: 90 00                             <- its expected answer

step: Select the application
card: 00 A4 04 00 06                      <- an indented line continues the one above
      F0 41 50 44 55 01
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
  the lengths must be equal. A difference names the byte, counted from 1, and what the card's
  status word means when it isn't a success: "byte 1 is 6A, expected 90 (SW 6A83: Record not
  found)".
- Before a run, ApduStudio compares the card's ATR with the `atr:` line. `--expert` skips this
  check.
- A VERIFY (interindustry class, INS `20` or `21`) that fails stops the run, so a wrong PIN isn't
  presented again. Failing means not the expected answer when one is given (a wrong-PIN test
  expects `63Cx`), else not `9000`. Whatever the command (a proprietary VERIFY, an
  authentication), an answer that counts tries, `63Cx` or `69 83`, stops it too unless the script
  expects it.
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
  A failed VERIFY doesn't stop a JavaScript script as it stops a `.apdu` one: the script
  decides, as `examples/js/verify-pin.js` does by reading the tries left first.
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
  checks scripts (with `--lib DIR`, the imports from your library folders too);
  `apdustudio-cli run --watch` runs a script again each time it is saved.
- The engine is [QuickJS](https://github.com/quickjs-ng/quickjs), through
  [`rquickjs`](https://crates.io/crates/rquickjs): ES2023 modules, synchronous calls, 256 MB of
  memory per run.

The reference is [docs/js-api.md](docs/js-api.md); [examples/js/](examples/js/) holds examples
that run with `--demo`, among them a library ([examples/js/lib/demo/](examples/js/lib/demo/):
a module of the card's commands, a tag dictionary, a registered decoder and the reading
commands it declares) and a script that imports it (`use-library.js`, run with
`--lib examples/js/lib`); [docs/js-scripts.md](docs/js-scripts.md) holds the design and what
later versions add.

## Running scripts from a terminal

`apdustudio-cli`, shipped beside the window's program, runs scripts without a window, on the
machine the readers are plugged into: from a terminal or another program, on a test bench, in a
CI job that runs on that machine (see below). It uses the window's runner, so a script passes or
fails in both alike, and `--log` writes the same log.

```sh
apdustudio-cli readers                       # the readers, and the card in each (--json too)
apdustudio-cli send "00 A4 00 00 02 3F 00"   # commands in hex, one per argument, judged as a script's
apdustudio-cli run tests.apdu --reader Contactless --iterations 3 --log run.log
apdustudio-cli run examples/demo.apdu --demo # the simulated reader and card
apdustudio-cli run examples/js/verify-pin.js --demo --param pin=31323335 --json
apdustudio-cli init --lib ~/cards             # apdustudio.d.ts and jsconfig.json, for an editor
apdustudio-cli phone pair                    # a code for a phone to scan: it becomes a reader
apdustudio-cli run read.js --phones --reader "Phone Pixel 6"  # listening while it runs
```

`--phones` listens for the paired phones while `readers`, `send` or `run` works, and waits up
to 10 seconds for one to link; `phone list` lists the paired phones (`--json` too) and
`phone forget` forgets one. See [A phone as a contactless reader](#a-phone-as-a-contactless-reader).

`send` takes the options of `run` but those for JavaScript scripts and `--watch`; put a command
written with spaces in quotes. It is a `.apdu` script typed on the command line: each command
is judged by its status word, and the report, the log and `--json` are a run's.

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
| `--timeout SECONDS` | Stop the run after that time, a command the reader hasn't answered too |
| `--param NAME=VALUE` | A JavaScript script's parameter, or the answer to its question |
| `--lib DIR` | A folder of JavaScript libraries, before those set in the window |
| `--decoder MODULE` | A JavaScript module that decodes every exchange, before those set in the window: a file, from the current folder, or a module of the library folders |
| `--no-decoders` | Not the decoders set in the window |
| `--out DIR` | A JavaScript script's output folder (default `out/` beside it) |
| `--allow-read PATH`, `--allow-write PATH` | Let a JavaScript script read or write beyond its folders |
| `--no-input` | Never ask: what isn't given takes its default, else stops the run |
| `--watch` | Run again each time the script, or a module it imports, is saved; Ctrl+C ends |

It prints the report as it goes, and its exit code says how it went: **0** no command or check
failed (warnings don't fail a run), **1** a command or a check failed, **2** the run couldn't
start (no service, reader or card, a `.apdu` script unreadable or with a mistake, another ATR,
a parameter with no value), **3** a JavaScript script stopped on an error of its own, while it
loads as while it runs (a syntax error, an import not found, no `export default`, an
exception, a question with no answer, the time limit), **64** a mistake in the command line. The JSON lines are
described in [docs/js-api.md](docs/js-api.md#json-lines): each exchange has every field (`null`
without a value), and every run ends with a `summary` line holding the exit code. It is a
console program of its own because the window's program can't give a terminal its output and
exit code on Windows. `--version` prints the version and the build.

In continuous integration, the job runs where the readers are. A hosted runner, such as
GitHub's, has no reader and no card: the test bench's machine, with its readers and test cards,
runs the pipeline's own agent (a GitHub Actions self-hosted runner, a GitLab Runner, a Jenkins
agent), and the jobs that need a card go to it. The exit code fails the job, the JSON lines say
why, and the log keeps every byte. A GitHub Actions job for a bench whose runner has the label
`smartcard`, with `apdustudio-cli` on its `PATH`:

```yaml
test-card:
  runs-on: [self-hosted, smartcard]
  concurrency: smartcard                 # one job at a time on the bench's card
  steps:
    - uses: actions/checkout@v4
    - run: >
        apdustudio-cli run tests/card.js --reader Contactless --no-input
        --param key=${{ secrets.TEST_KEY }} --json --log run.log > run.jsonl
    - if: failure()
      run: jq -c 'select(.verdict == "failed" or .type == "summary")' run.jsonl
    - if: always()
      uses: actions/upload-artifact@v4
      with: { name: card-run, path: run.log, retention-days: 7 }
```

The log holds every command and answer: keep it a short time, with test cards and test keys
only. On a hosted runner, `--demo` runs a script on the simulated card: it checks that the
script reads, imports its libraries and runs, not how a card answers.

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
they aren't sent (unless `--dangerously-allow-all-commands`). Antigravity CLI asks before the first use of a
server's tools, except with `-p`, where it can't ask: allow them first with the rule
`mcp(apdustudio/*)` in `permissions.allow` of its settings. The window names the agent as its
client introduces itself (Claude Code, antigravity-client, Codex...).

| Tool | Does |
|---|---|
| `readers` | The readers, the card in each with its ATR, and the reading commands the libraries declare |
| `connect`, `disconnect` | A reader, with the share mode and protocol; the card left, reset or unpowered |
| `send` | One command to the card, or a CCID escape command to its reader: the answer, its status word, and both decoded. It follows 61xx and 6Cxx by default (`follow_up`), where the window and `run` don't: an agent wants the whole answer, and a test script says what it sends |
| `describe` | A script's description and parameters, or a `.apdu` script's commands |
| `run` | A `.apdu` or `.js` script with its parameters: the exchanges and the summary, as `--json` writes them |
| `eval` | JavaScript in the session's engine, with the API and the libraries; its variables last from one call to the next |
| `exchanges` | The session's exchanges, from a given number |
| `reference` | The JavaScript API's declarations (`apdustudio.d.ts`), all or one module's, for an agent that can't read the web or run `init` |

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
DATA and READ BINARY (class `FF`), and the commands the libraries declare as reading once the
person trusts them (see [docs/js-api.md](docs/js-api.md#reading-commands): an agent can write a
library's declarations, so the approval of a declared command has a box to trust them). Any other command (one that writes, verifies
a PIN or authenticates, of a proprietary class, a CCID escape command) waits for the person's
answer in the window: **Send**, **Allow ... for the session** (that CLA and INS, to that card,
until ApduStudio closes), or **Refuse**. A `.apdu` script is asked once, before it runs, with the
commands that don't only read. Without the window, `apdustudio-cli mcp` serves the agent itself
and sends reading commands only. A phone is a reader like the others: its commands go through
the same approval, and an agent reaches phones through the window only.

| Option of `mcp` | Does |
|---|---|
| `--allow CMD` | Without the window, let these commands go too: CLA and INS, then P1 and P2 if they matter, `?` for any hex digit (`--allow "80 60" --allow "8? D6 ?? 01"`); for a session no one watches |
| `--dangerously-allow-all-commands` | Without the window, let every command go, one that writes, verifies a PIN or authenticates too: nothing stops a wrong PIN or key, whose tries can block the card. The agent is told so; test cards only |
| `--no-window` | Serve the agent here even when the window is open (`--demo` does too) |
| `--lib`, `--decoder`, `--no-decoders`, `--allow-read`, `--allow-write` | As for `run`, without the window |

Test cards only: the commands, the answers and what a script prints (keys included) reach the
agent's model. `run` stops after 300 seconds, `eval` and `send` after 60, unless their
`timeout` says otherwise. The agent's scripts ask no question: `params` gives the values, the
defaults the rest.

**A reader that doesn't answer** holds no call. A card may keep its reader waiting, and a reader
may stop answering, until the card is taken out; PC/SC documents no way to end that wait. When the
call passes its time limit, or the agent's client cancels it (or the person stops it in the
window), ApduStudio stops waiting and tells the agent which reader hasn't answered which
command, and what ends it: taking the card out, or unplugging the reader. Until the reader
answers, the calls that need it say that it is busy, while `readers` (which marks it busy),
`exchanges`, `describe` and `reference` answer, and `connect` can choose another reader. The
reader's late answer is told with the next call.

## Settings

The theme chosen in the window (System, Light or Dark), the **Follow 61xx / 6Cxx** box, the
JavaScript library folders, the editor scripts open in, the registered decoders and the paired
phones are kept for the next runs, in `ApduStudio.toml`:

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
decoders = ['C:\cards\lib\mycards\decoder.js']
# the port ApduStudio listens for phones on (47400 when absent)
phone_port = 47400
# the phones paired as readers: name = [its certificate's SHA-256, the day paired]
[phones]
'Pixel 6' = ['A1234567A1234567A1234567A1234567A1234567A1234567A1234567A1234567', '2026-12-19']
```

- The file is written when a setting changes, through a temporary file renamed over the old
  one. If it can't be written, the change still holds for this run and the status line says why.
- A missing file, or a value ApduStudio can't read, gives the system's theme. A file that can't be
  read at all is reported at start.
- `--theme` sets the theme for one run and leaves the file alone.
- The window and `apdustudio-cli phone` read the paired phones from the file again before they
  change them, so that one doesn't write over the other's. ApduStudio's key and certificate for
  the phones are beside the file, in `ApduStudio-phone-link.pem`: removing it makes a new one,
  and every phone must then be paired again.
- A file written by a newer ApduStudio (a higher `version`) is read for what this version knows,
  and never written over.

## The log file

**Start log** writes `ApduStudio.log` (next to the executable on Windows, in the folder ApduStudio was
started from elsewhere), or the file chosen with **...** beside it, which the settings keep. Each command, its answer and its check are written as below, with the
time taken unless `--no-times` is given; a run writes its report, laid out the same way, which
is also what `apdustudio-cli` prints:

```text
Run of demo.apdu, 1 iteration

Iteration 1 of 1
[4] Read record 1, SFI 1
    card    00 B2 01 0C 00
    answer  6A 83  (3 ms)
    expect  90 00
    failed  byte 1 is 6A, expected 90 (SW 6A83: Record not found)

Result: 6 commands, 4 passed, 2 failed
Time: 164 ms in all, 164 ms per iteration
```

ApduStudio flushes every line as it is written. If a write fails, ApduStudio closes the log and
says so; it never keeps logging with lines missing. Errors of the smart card service name their
PC/SC constant and code, such as "The reader has no card (SCARD_E_NO_SMARTCARD, 0x8010000C)".

The window never freezes: every reader call runs on a thread of its own, and Stop or Esc ends a
run after the command in progress. A command the reader doesn't answer is given up half a second
after Stop or Esc (Esc for one sent from the command line, which the status bar says after a
second): the window says which reader hasn't answered which command, and what ends it (taking
the card out, or unplugging the reader). Until the reader answers, what needs it says it is busy,
Readers' state marks it busy, and the connection stays; the reader's late answer is told, and the
connection works again.

## Contributing

How the code is laid out, the tests, the checks before pushing, the workflows and how a release
is published: [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

Copyright 2026 Ialto. ApduStudio is distributed under the Apache License, Version 2.0: see
[LICENSE](LICENSE) and [NOTICE](NOTICE). The Ialto name and logo belong to Ialto and aren't
covered by that licence. The interface's font is under the Ubuntu Font Licence
(`assets/fonts/UFL.txt`).

Names of card families, products and tools (EMV, Calypso, GlobalPlatform, MIFARE, Windows...)
are trademarks of their owners, cited only to say what they are; Ialto isn't affiliated with
them nor endorsed by them. ApduStudio's examples, tests and demo card use made-up values.
