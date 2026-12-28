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
3. Start the window (`./ApduStudio`, or ApduStudio in Applications on macOS), choose the reader
   and press **Connect**. Click the Connected note in the exchanges: the card's ATR is decoded
   byte by byte. For a contactless card, **Card info** gives its UID, beside the ATR.
4. Send a command that only reads, the SELECT of the master file for one: type
   `00 A4 00 00 02 3F 00` in the command line, at the bottom, and press Enter. Click the
   exchange to see the command and the answer decoded. A command that writes, presents a PIN or
   authenticates goes too: a wrong PIN or key counts against the card's tries, and can block it.

Without a card, `--demo` gives simulated readers, a card's and a SAM's, and two simulated
phones, one holding a contactless card, the other a storage card:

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

ApduStudio works with any card, and doesn't ask which. What you do with it is your
responsibility: having the right to read or change the card, and what becomes of the data it
holds. That data can go to three places: an agent's model, ApduStudio's log if you start one, and
on some phones Android's own NFC log.

## Download

The latest release's files: [github.com/ialto/apdustudio/releases/latest](https://github.com/ialto/apdustudio/releases/latest).

| Where | What | Kept |
|---|---|---|
| **Releases** (one per `vX.Y.Z` tag) | `ApduStudio-macos-arm64.dmg`: the window as a Mac application, `ApduStudio.app`, with the licences. `ApduStudio-windows-x64.zip`, `ApduStudio-linux-x64.tar.gz`, `ApduStudio-macos-arm64.tar.gz`: both programs in each, `ApduStudio` and `apdustudio-cli`, with the licences (`LICENSE`, `NOTICE`, the crates' in `THIRD-PARTY-NOTICES.txt`) and the examples. `SHA256SUMS.txt`, their SHA-256 | For good |
| **Actions**, a Build (or CI with "build") run started by hand, Artifacts | The same files, in `ApduStudio-Windows`, `ApduStudio-Linux`, `ApduStudio-macOS` | 90 days |

A release's `SHA256SUMS.txt` tells a file came whole: `sha256sum -c --ignore-missing
SHA256SUMS.txt` on Linux, `shasum -a 256 -c --ignore-missing SHA256SUMS.txt` on macOS,
`Get-FileHash ApduStudio-windows-x64.zip` on Windows (compare with its line). The releases after
1.4.0 also attest each file: the attestation, signed through GitHub, says the file was built by
this repository's Release workflow, and from which tag and commit. GitHub's CLI checks it:

```sh
gh attestation verify ApduStudio-macos-arm64.dmg --repo ialto/apdustudio
```

None of the files is signed with a certificate Windows or macOS knows, so each system asks
before the first start:

- **Windows:** unzip it in a folder, `C:\Tools\ApduStudio` say (add it to the `PATH` to type
  `apdustudio-cli` anywhere). SmartScreen may warn on the first start ("More info", then "Run
  anyway").
- **macOS (Apple silicon):** open `ApduStudio-macos-arm64.dmg` and drag ApduStudio onto
  Applications. The application isn't signed with an Apple Developer ID nor notarized by Apple:
  it is signed ad hoc, which names no developer, so macOS can't tell who made it and stops its
  first start after the download. Allow it once, either by removing the download's quarantine in
  Terminal:

  ```sh
  xattr -dr com.apple.quarantine /Applications/ApduStudio.app
  ```

  or by opening it once, then in System Settings, Privacy & Security, choosing Open Anyway beside
  the message about ApduStudio (before macOS 15, Control-click it in Applications and choose
  Open). It then starts like any application, without a terminal. For `apdustudio-cli` and the
  examples, unpack the archive (a double-click, or `tar -xzf ApduStudio-macos-arm64.tar.gz`):
  the folder `ApduStudio-macos-arm64` holds both programs; remove its quarantine as well,
  `xattr -dr com.apple.quarantine ApduStudio-macos-arm64`.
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
- **Log file.** On Windows the log goes next to the program. Elsewhere it goes to the folder
  ApduStudio was started from, or to your home folder when that is `/` or can't be written in, as
  for the application opened from Finder.

| Option | Effect |
|---|---|
| `--expert` | A run doesn't check the card's ATR against the script's `atr:` line |
| `--no-times` | No durations in the log |
| `--command-buffer N`, `--response-buffer N` | The longest command / answer, 1000–65536 bytes (default 65536) |
| `--demo` | Simulated readers instead of PC/SC: a card, and a SAM in a second reader (try them with `examples/first-steps.apdu`, which passes, `examples/demo.apdu`, which fails twice on purpose, and `examples/js/`). The demo card answers SELECT (the master file `3F 00`, the application `F0 41 50 44 55 01`, with or without Le), GET CHALLENGE (8 or 4 bytes), READ RECORD (two records in SFI 2, none in SFI 1: `6A 83`), VERIFY with any PIN or without one (`63 C2`, two tries left, never fewer), GET DATA `80 CA DF 20` (`61 05`) and its GET RESPONSE; other commands get `6D 00`. After them, a simulated phone, `Phone Demo (NFC)`, holds a contactless card whose application answers as the demo card, and a second, `Phone Demo 2 (NFC)`, an NFC-V storage card: 8 blocks of 4 bytes that READ BINARY reads and UPDATE BINARY writes (`FF B0 00 00 04` gives "APDU"), and a transparent exchange of an ISO/IEC 15693 Read Single Block (`FF C2 00 01 0C 5F 46 04 20 4E 00 00 95 03 02 20 00 00`, the frame `02 20 00`, block 0), which the card answers `00 41 50 44 55`; the phone checks each command in the order [docs/phone-link.md](docs/phone-link.md) gives. A demo window takes no agent's calls, and listens for no phone |
| `--theme light`, `--theme dark` | The theme for this run only (else the one chosen in the window, kept between runs) |
| `--show help`, `--show about` | Opens the help or About at start (with `--screenshot`, to capture them) |
| `--show approval` | With `--demo`: the approval an agent's VERIFY asks, to look at it or capture it; nothing is sent |
| `--show phones`, `--show pairing` | Opens the Phones dialog at start; `pairing`, with `--demo`, with a sample of the pairing's code |
| `--show card-info` | With `--demo`: connects to the demo's phone and shows its Card info in the detail |
| `--help`, `--version` | Open the help, or About with the version, at start: the window has no console. An option it doesn't know is said in the exchanges |
| `script.apdu`, `script.js` | Opens this script at start |

## The window

- **Connection bar** (top): the reader, the share mode and protocol, Connect or Disconnect (with
  what the reader does with the card: power down, reset, leave, eject). The second row shows the
  connection and the card's ATR, and holds the readings: readers' state (up to 64 readers), card
  state, reader info (with or without a card: a direct connection is opened for it when none is
  open) and card info: through a PC/SC reader, the card's ATR and the contactless card's UID
  (PC/SC part 3 GET DATA); through a phone, what the phone told of the card, decoded by ISO/IEC
  14443-3. An empty reader is waited for; Cancel or Esc
  stops waiting. Cards put in or taken out of the selected reader are noted in the exchanges,
  during a run too, between its commands; taking out the connected card loses the connection,
  as the top line says, and offers **Reconnect**, which connects again the same way. **Run**
  connects again too, before its first command, when the connection's card was taken out,
  changed or activated again on a phone and a card is in the reader: the exchanges say so before
  the run, with the card's ATR, and whether it is another card. With no card in the reader, the
  run doesn't start, and says to put one in. A command sent alone (**Send**, **Step**) doesn't
  connect again, nor does an agent's: it may count on what the card held, an application
  selected or a sector authenticated.
- **Script** (left): **Open...** a script, or one of the last ones from the list beside it;
  the commands with their step, expected answer and last result; a command
  to the reader shows "reader" before it. Run, Step (sends the selected command, to the card or
  the reader, and selects the next), Stop, iterations. The selected command is edited below the
  table (where it goes, its bytes, the expected answer, its step); Add, Delete, Up and Down
  change the list.
- **Exchanges** (right): every command and answer of the session, with its time of day, channel,
  duration, verdict and the meaning of its status word, and under the time its number (`#12`, the
  one a phone shows with the command); connections, readings and warnings in between. A long note,
  or why a command got no answer, wraps within the list; a command's bytes stay on their line, and
  the detail shows them whole. A line with the day comes before the session's first entry and
  before the first of each new day, in the list and in what Copy and Save... write. Click an
  exchange to see its bytes decoded by the standards that define them: the command by ISO/IEC
  7816-4 (CLA, INS, P1/P2 of the common commands, case, Lc, Le; class FF by PC/SC part 3, its
  amendment and its supplement for contactless cards, whose transparent exchange's data objects
  are named, in the command and its answer), the
  status word's category and meaning, and hex and ASCII dumps. Readers' state, Card state, Reader
  info and Card info are each one line in the exchanges, and the detail opens on what they read,
  in columns; Copy, Save... and Find hold it too, indented under the line. Click a note with an
  ATR (Connected, Card state, Readers' state) to see the ATR decoded by ISO/IEC 7816-3 and 7816-4
  (interface bytes, historical bytes, TCK checked), and a contactless card's ATR as PC/SC part 3
  builds it. Answer data that is BER-TLV (an FCI, an FCP, GET DATA objects) is shown object by
  object, with the ISO/IEC 7816-4 names and codings. Hovering a field's bytes (or an ATR) shows
  them whole, past the eight shown, with **Copy**. **Copy detail** copies what the detail decodes
  as text, one field per line with its clause. **Add to script** makes an exchange a row of the
  script, expecting its answer's length and status word (`?? ?? 90 00`): an exploration by hand
  becomes a test. **Find** shows the entries holding a hex or text string, and **Problems only**
  keeps failures, status words other than 9000 and 61xx, warnings and errors. **Save...** writes
  the exchanges shown in a file, as text or as JSON lines (`.jsonl`, the fields of the agents'
  `exchanges` tool); **Copy** copies them. The **Decoders** window also sets the library folders,
  without a script open.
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

The menu beside **?**, at the top right, chooses the theme: System (light or dark, as the system
is), Light or Dark, kept for the next runs; `--theme` sets one for a single run. Colour only
marks state: green passed, red failed, amber warning, blue what was sent. Both palettes are
checked by a test for contrast (text 7:1, marks 4.5:1). In the light theme the panels are a step
darker than the white tables and fields they hold. The interface's text is set in Ubuntu
Regular; a command or description too long for its row ends with "…", and the row's tooltip
shows it whole.

## A phone as a contactless reader

A phone with NFC and ApduStudio for Android acts as a contactless reader over the local
network: hold a card against its back. The phone is listed after PC/SC's readers, as
`Phone Pixel 6 (NFC)`, in the window, in `apdustudio-cli` and for agents alike. It sends the
card the commands and brings back the answers; it builds the contactless card's ATR as PC/SC
part 3 does, and answers PC/SC's GET DATA (`FF CA`, the UID) itself. A storage card (MIFARE
Ultralight or Classic, one of the FeliCa family, an ISO/IEC 15693 tag) is served too, by PC/SC's
class FF commands, as a USB reader whose firmware maps them serves it. The protocol between them
is in [docs/phone-link.md](docs/phone-link.md).

### Installing and pairing

To start:

1. Install ApduStudio for Android on the phone: Android 10 or later, with NFC, and a camera to
   pair. No release ships it yet: build it from `android/`, as
   [android/README.md](android/README.md) says. Its settings choose its theme, System (the
   phone's), Light or Dark, and turn its tones and vibrations off.
2. In the window, open **Phones...**, then **Pair a phone...**, and scan the QR code with the
   app. Pair the phone if its screen shows the value the window asks about.
3. Tick **Listen for the paired phones**, if it isn't. The phone links, and its reader is chosen
   when the reader chosen isn't there (a paired phone that isn't linked, say). Hold a card
   against the phone's back, and **Connect**.

**Pairing.** **Pair a phone...** in the Phones dialog, or `apdustudio-cli phone pair`, shows a
QR code to scan with the app: the PC's addresses, the port, the fingerprint of ApduStudio's key,
and a token valid for two minutes. The code is shown as a QR code only, never as text to type or
copy. The phone then shows a value of four groups of four characters, and the window, or the
terminal, asks: "A phone that calls itself "Pixel 6" asks to pair. Pair it only if its screen
shows C145 444E A191 87A5. It will then be able to act as a reader for ApduStudio." The value
comes from the token and the two keys: a device that read the code over your shoulder, or on a
shared screen, shows another. A second device presenting the code while you are asked stops the
pairing, as three wrong codes do; with no answer within two minutes, the phone is told nobody
answered. A phone that stops pairing while you are asked withdraws the question, and the code
stays valid until its two minutes end, to be scanned again. `apdustudio-cli phone pair` asks on
a terminal only. The settings keep the phone's name, as ApduStudio shows it
everywhere, to agents too: on one line, 40 characters at most, spaces and line breaks made one
space, without the characters that show nothing or could make it read as another text (format
characters, the bidirectional controls and the invisible tags among them, unassigned and
private-use ones; a name left empty is shown "Phone", the next "Phone (2)", their readers "Phone
(NFC)" and "Phone (2) (NFC)"). They keep its key's fingerprint too, and the days it paired
and last linked, which the Phones dialog and `apdustudio-cli phone list` show; **Forget**, or
`apdustudio-cli phone forget`, ends the pairing. Forgotten while it is linked, the phone is told
so, its link ends at once, and it forgets this PC too. A phone that forgets this PC while it is
linked tells it, and ApduStudio forgets the phone too and says so; one forgotten while it
isn't linked stays here, with the day it last linked, until you forget it.

**ApduStudio's key.** ApduStudio makes its key and certificate the first time it listens. The
key makes this PC for every paired phone, so it is kept apart from the settings, for you alone:
on Windows in `%LOCALAPPDATA%\ApduStudio\phone-link.key` (the local profile, which a domain
doesn't copy to its servers), encrypted for you by Windows (DPAPI); on Linux in
`$XDG_DATA_HOME/apdu-studio/` (else `~/.local/share/apdu-studio/`) and on macOS in
`~/Library/Application Support/ApduStudio/`, readable by you only. Nothing of it goes to the
log, `--json`, scripts or agents. **New identity...** in the Phones dialog, or
`apdustudio-cli phone new-identity`, makes another, if the key may have leaked: every paired
phone is forgotten then, and pairs again.

### Listening on the network

**ApduStudio listens on the network only when you say so.** Nothing listens until you tick
**Listen for the paired phones** in the **Phones...** dialog (a green dot and the adapter beside
the button say it listens, and where), or give `--phones` to `apdustudio-cli readers`, `send` or
`run`, which says it on its standard error; listening stops when the window closes or the
command ends. When it stops, each linked phone is told first, and the exchanges say so
("Listening for phones is off: Pixel 6 was told, and its link ended.", or "the link to Pixel 6
ended" when the message couldn't go out); with phones paired and no reader listed, the window
says to turn listening on. It listens on port 7816 (`phone_port`
in the [settings](#settings)); if another program holds that port, ApduStudio says so and tries
no other: choose one in the settings.

The link is IPv4 only. ApduStudio listens on the local IPv4 addresses (private, RFC 1918, or
link-local) of this PC's Wi-Fi and Ethernet adapters that are connected, four at most, each
named where it is shown (`Wi-Fi 192.168.1.20`), and the pairing's code carries those addresses,
those of the adapter holding the default route first (the 0.0.0.0/0 route of the lowest metric;
on macOS, the address the PC sends from towards the internet). No other adapter listens: not a
VPN's tunnel, an overlay network's, a dial-up link, a virtual machine's or a container's. Nor
does an Ethernet adapter that isn't hardware, a virtual switch's on Windows (Hyper-V's, WSL's)
or a bridge on Linux, unless no Wi-Fi adapter (the PC's hotspot included) and no hardware
Ethernet adapter has a local address, and it holds the default route (Hyper-V's External switch,
or a bridge, carries the PC's own address on the network). On macOS, only its name tells a
virtual machine's host-only adapter, and it never listens. A TAP-based VPN's adapter passes as
Ethernet all the same: the window and the terminal say so beside the adapters they name, as
phones beyond the network might reach ApduStudio through it; turn listening off while such a VPN
is connected. Without a Wi-Fi or Ethernet address, ApduStudio says which adapters it left out,
and why, and doesn't listen.
It takes a connection only when both ends are local IPv4 addresses, a second barrier to a relay
through the internet, not proof against a tunnel. A connection has 5 s for its TLS 1.3
handshake and 5 s more for its first message, and at most 4 wait at a time: a slow or silent
peer on the network can't keep a phone out. Only a paired phone gets past the handshake, each
end checking the other's key, or, while a pairing is open, a phone that comes to pair, whose
code then decides; every handshake is a full one: a phone forgotten since it linked can't
resume its last session. A phone ApduStudio doesn't know reads why, the TLS alert
`access_denied`, so the app can ask to pair again. On Windows, the first listening may bring
the firewall's question: allow ApduStudio on **private networks** only; ApduStudio adds no rule
itself. On macOS, ApduStudio only takes the phones' connections, which needs no Local Network
permission; with the firewall on, macOS may ask whether ApduStudio may accept incoming
connections: allow it. JavaScript scripts still have no network: a script sees a reader, never
the link.

### The cards a phone serves

- **Card info** shows what the phone told of the card as it found it, which a PC/SC reader keeps
  to itself, decoded by ISO/IEC 14443-3: a type A card's UID, ATQA and SAK; a type B card's PUPI,
  application data and protocol information (its largest frame, its frame waiting time, its bit
  rates, NAD and CID). An NFC-F or NFC-V card's own values show as bytes; a storage card's facts
  add the longest command the phone takes for it and the longest frame it sends the card at once.
  The exchanges show one line, with the card's UID (a type B card's PUPI, an NFC-F card's IDm),
  which the detail opens on: the fields in columns, as an ATR's, then the ATR the phone built,
  decoded. Nothing is sent to the card, and no connection is needed; the log keeps it all. Android
  gives the SAK of the last cascade level only, and of the ATS the historical bytes only. Scripts
  read the same with `reader().contactless` and decode it with `decode.contactless`; agents find
  it in `readers` and `connect`.
- The phone answers GET DATA itself for any card, with values of its own beyond part 3's: P1
  `F0` to `F8` give what it told of the card (the ATQA, the SAK, a type B card's application
  data and protocol information, the PMm and system code of an NFC-F card, the DSFID and
  response flags of an NFC-V card, the higher-layer response), which the decoders name as
  ApduStudio's own. Any other class FF command to an ISO-DEP card gets `6A 81`, and none reaches
  the card.
- A card moved away from the phone is lost: the window says so, and **Reconnect** connects
  again once it is back. A connection is bound to the card as the phone activated it: once the
  phone activates a card again, laid again or reset, the connection says so until it
  reconnects.

### Storage cards

- **A storage card**, one that doesn't follow ISO/IEC 14443-4 (MIFARE Ultralight or Classic, one
  of the FeliCa family, an ISO/IEC 15693 tag, an NFC-A or NFC-B memory card), is a card like any
  other: present, with the ATR PC/SC part 3 builds for it (its standard and Android's guess of its
  name in it), over T=1.
- It takes PC/SC's class FF commands, which the phone carries out with the class Android offers
  for the card, as a USB reader's firmware does: GET DATA, READ BINARY and UPDATE BINARY (pages or
  blocks), LOAD KEYS (kept in the phone's memory until the link ends) and GENERAL AUTHENTICATE (a
  MIFARE Classic sector), and the transparent exchange of PC/SC's supplement for contactless cards
  (`FF C2 00 01`), which carries a frame of the card's family to it as it is, and its answer back.
  A command of another class gets `68 00`.
- ApduStudio makes none of them up: they come from your commands, scripts and libraries, and the
  same script reaches the card through a PC/SC reader that maps the same commands.
  [docs/phone-link.md](docs/phone-link.md) says what each does on a phone, and where a phone's
  answers differ from a PC/SC reader's.

### Where a phone differs from a USB reader

- **Power down** is refused, as no call turns the phone's field off: take the card away and lay
  it back, or disconnect with Leave or Reset. The window's Disconnect resets the card instead:
  the phone activates it again, which drops its selected application and what was verified (a
  PIN, say). It ends the connection and says so; if the reset fails (the link down, say), Reset
  chosen too, it leaves the card as it is, with a warning. A script or an agent that asks for
  Power down is told the phone can't, its connection still open. Reset turns the phone's reader
  mode off and on, and the phone doesn't tell whether the card lost its power.
- A CCID escape command is a USB reader's own: a phone refuses it, and an agent's is refused
  before you are asked to approve it.
- A command longer than the phone sends, or an extended APDU when it takes none, is refused
  before it goes, with the phone's limit; for a storage card, longer than the phone takes for
  it ("This command has 300 bytes; the phone takes 283 at most for this card."). When a long
  command fails, ApduStudio says the longest that went through with that card.
- The phone is told, for its screen, each command's name, whether it only reads, who sent it
  (you, a script, or an agent, and whether you approved it), and its exchange's number: the
  one the window shows under each exchange's time, which its saved exchanges and the agents'
  `exchanges` tool list it by, or a count from 1 in `apdustudio-cli`. The numbers have gaps
  (the notes between the exchanges take some). A GET RESPONSE has its command's number (the
  window lists it apart, with a number of its own), and a command skipped or refused before
  it went takes one too, as each is listed. An agent's command reads as the guard judged it
  for the call (a library's reading command you trusted reads), and is approved only when you
  approved it in the window, for the call or for the session: not when `--allow` let it go.
- Each command gives the card 10 s, or the time set in the Phones dialog (**Time a card has
  for each command**, `phone_timeout` in the settings), or less when a run's `--timeout` or an
  agent's time limit is shorter. If the phone doesn't answer within that time and 5 s more,
  ApduStudio ends the link, and the phone links again. Within 2 s of a command that failed
  with the card still on the phone, the phone may give a reading command (as the guard judges
  it) about 1.5 s only, so that a card lifted during a loop of reads doesn't hold the next
  command for the whole time; the error then says so: "The card didn't answer within 1.57 s,
  which the phone shortened after a failed command, ..."
- A command's time, in the exchanges and the report, a script's `took` and JSON's `ms`, is the
  phone's measure of the card's exchange, without the network's, which varies and can take tens
  of milliseconds over Wi-Fi; 0 when the phone answered alone, as to GET DATA of the UID. The
  exchange's detail gives both: the card's time and the whole, with the network.
- Stop or Esc, an agent's cancel or time limit, or `--timeout` stops a phone's command: the
  phone is told, and the command ends as the phone says. Stopped before the card had it, the
  command fails and nothing reached the card. Stopped while the card had it, the phone
  activates the card again: the command fails, whether the card received it isn't known, and
  the connection says so until it reconnects. If the card answered as the phone stopped, the
  answer is the command's. A phone's command is never left waiting as a USB reader's can be.
- Each link is told in the exchanges, once, where it came in and the phone's reader as it
  begins: "Pixel 6 linked over Wi-Fi 192.168.1.20: its reader is ready." So is its end, and why,
  a connection open or not; one that ends without a word from the phone reads "The link to
  Pixel 6 ended: its connection closed, as when the app leaves the phone's screen or the network
  drops." So is each change of its reader while the link stays, a connection open or not:
  "Pixel 6's reader isn't there. The phone's app left the screen: bring it back to go on." (or
  its NFC off, or not answering), then "Pixel 6's reader is ready again." A card on the phone
  when its reader goes, its link ended or its reader off, is told removed, unless a connection
  to it waits for the phone. A card on the phone as it links again is told put in, as in a
  reader plugged in again: the link's end took the reader, and its card, from the PC.
- While the phone isn't there with its card still activated (its link ended, its app left the
  screen, or its NFC is off), its connection waits, as the top line says ("Waiting for the
  phone"), and its commands fail. It goes on only if the phone comes back with the card still
  activated, as after a cut in the network with the app on the screen. A phone activates its
  card again when its app comes back to the screen or its NFC is turned on again: the
  connection is then lost, as when the card was taken away, and **Reconnect** connects to it
  again. An app that leaves the screen with its link up tells its card gone as it goes: the
  connection is lost at once, and the card told removed, then put in as the app comes back.
- The reader is there while the phone is linked, with its app on the screen and its NFC on;
  otherwise connecting says what to do. A link that ends during a command fails it, and
  ApduStudio doesn't send it again: whether the card received it isn't known. Two connections
  to one phone take turns.

### Agents

An agent reaches phones through the window only: its commands to a phone wait for the same
approval as to any reader, which names the phone, and the phone approves nothing. What you allow
for the session ends once the phone activates a card again, laid again or reset: another card of
the same product has the same ATR. `apdustudio-cli mcp` alone lists no phone and opens no port.
With `--demo`, the simulated phones are listed and nothing listens. While the window doesn't
listen, an agent's `readers` says how many paired phones it leaves out; a paired phone that isn't
linked reads "paired, not linked". `connect` to an NFC-F card says that its frames go through the
transparent exchange (`FF C2 00 01`), which waits for your approval.

### When a phone doesn't link

If the phone keeps trying to link and the window tells no link, nothing reaches ApduStudio, which
can't see why. Check two things:
- The phone is on the network of an address named beside **Phones...**. A guest Wi-Fi often
  keeps its devices apart, and mobile data reaches no PC.
- The firewall lets ApduStudio take connections there. On Windows, closing the firewall's
  question, or answering **Block**, leaves inbound rules that block the program. In **Windows
  Defender Firewall with Advanced Security**, under **Inbound Rules**, they bear the program's
  name with a block sign. Open each, choose **Allow the connection** and keep it to the
  **Private** profile; or delete them, and Windows asks again at the next listening. A copy of
  ApduStudio in another folder (a new download, a build of your own) is another program to the
  firewall, which asks again. On macOS, the firewall's **Options...** in **System Settings**,
  **Network**, list ApduStudio. On Linux, the distribution's firewall (ufw, firewalld) must let
  the local network reach TCP port 7816, or the one set in `phone_port`.

**Versions of the link.** The phone and ApduStudio speak the highest version of the link they
both know. With none in common, ApduStudio says which to update, ApduStudio or the app on the
phone, and the phone says the same. A link that ends on an error says so in the window's log;
the log file, when one is open, keeps the details, the phone's own words cleaned as its name is.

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
- A command whose error ends the connection stops the run: each command after it would fail at
  once. Such errors come when the card was taken out, reset or left without power, when the
  reader or the smart card service went away, or when a phone's link ended. Connect again
  (**Reconnect** in the window), then run the script again. The window's **Run** connects again
  by itself before the first command, when a card is in the reader, never during a run.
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
apdustudio-cli phone pair                    # a code for a phone to scan, then a question
apdustudio-cli run read.js --phones --reader "Phone Pixel 6"  # listening while it runs
```

`--phones` listens for the paired phones while `readers`, `send` or `run` works, and waits up
to 10 seconds for one to link; `phone list` lists the paired phones (`--json` too),
`phone forget` forgets one, and `phone new-identity` gives this PC a new key (every phone pairs
again). See [A phone as a contactless reader](#a-phone-as-a-contactless-reader).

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

The log holds every command and answer, keys and PINs included: keep it a short time, and only
where the card's data may go. On a hosted runner, `--demo` runs a script on the simulated card: it checks that the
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
| `readers` | The readers, the card in each with its ATR and what a phone told of it, and the reading commands the libraries declare |
| `connect`, `disconnect` | A reader, with the share mode and protocol (`connect` decodes the ATR, and what a phone told of the card); the card left, reset or unpowered |
| `send` | One command to the card, or a CCID escape command to its reader: the answer, its status word, and both decoded. It follows 61xx and 6Cxx by default (`follow_up`), where the window and `run` don't: an agent wants the whole answer, and a test script says what it sends |
| `describe` | A script's description and parameters, or a `.apdu` script's commands |
| `run` | A `.apdu` or `.js` script with its parameters: the exchanges and the summary, as `--json` writes them |
| `eval` | JavaScript in the session's engine, with the API and the libraries; its variables last from one call to the next |
| `exchanges` | The session's exchanges, from a given number |
| `reference` | The JavaScript API's declarations (`apdustudio.d.ts`), all or one module's, for an agent that can't read the web or run `init` |

Each answer comes as text, and, but for `disconnect`, `reference`, an error and a `.apdu`
script's `describe`, as a structured part (`structuredContent`) that holds as much: some
clients give the agent that part alone. There, `run` and `eval` give their JSON lines as
objects (`lines`) and what the script wrote on its error output (`errors`), `send` the
follow-up's exchanges (`legs`) and the command and answer decoded (`decoded`), `connect` the
share mode, the protocol, the ATR decoded and what a phone told of the card (`contactless`, the
fields of `reader().contactless`, bytes in hex), `readers` the same for each phone's card, the
libraries' reading commands, the
person's `--allow` and a busy reader's unanswered command; the words the text adds (a
connection made on the way, a time limit passed, a command a reader hasn't answered, the
window open or closed) are in `notes`.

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
in the exchanges, the status bar names it, and Esc (or **Stop**) stops its call. The person
comes first: while the window waits for their answer (a script's form or question, a wait for
a card), a call that needs the card is answered at once that it didn't start, and why; while
their run or command goes on, it waits up to 5 seconds, then is answered the same. The
exchanges say so, and the agent calls again later. `readers`, `exchanges`, `describe` and
`reference` go meanwhile; About and the Phones dialog don't hold a call, and a phone that asks
to pair holds it as a question does. Minimized, the window serves the agents all the same: when
a command waits for the person's answer, or a phone asks to pair, its taskbar button flashes
until they come to it, and the window stays where it is.

**Reading only, by default.** Commands that read go at once: SELECT, READ BINARY, READ RECORD,
GET DATA, GET CHALLENGE and GET RESPONSE in the ISO/IEC 7816-4 interindustry class, PC/SC's GET
DATA and READ BINARY (class `FF`), and the commands the libraries declare as reading once the
person trusts them (see [docs/js-api.md](docs/js-api.md#reading-commands): an agent can write a
library's declarations, so the approval of a declared command has a box to trust them). Any other command (one that writes, verifies
a PIN or authenticates, of a proprietary class, a CCID escape command) waits for the person's
answer in the window, which names the reader the command goes to: **Send**, **Allow ... for the
session** (that CLA and INS, and the P1 and P2 that tell PC/SC's `FF C2` commands apart, to that
card in that reader, until ApduStudio closes, the connection ends or the card is taken out), or
**Refuse**. For a CCID escape command, **Allow CCID escape commands for the session** lets every
escape command from any agent go to that reader until ApduStudio closes, whatever card it holds;
a reader of another name asks again, and a command to the reader with a control code of the
agent's choice asks each time, its code shown. CCID escape commands are the reader maker's own:
they can change the reader's settings and, on some readers, reach the card too, and ApduStudio
can't tell what they do. The
approval shows each command whole, as the card would get it, with nothing on hover only; a
transparent exchange's, each frame it carries, and its data whole when they don't all read as
BER-TLV objects. Allowed for the session, a transparent exchange lets any frame go, one that
writes included, as its button says. A `.apdu` script is asked once, before it runs, with the
commands that don't only read. Without the window, `apdustudio-cli mcp` serves the agent itself
and sends reading commands only. A phone is a reader like the others: its commands go through
the same approval, and an agent reaches phones through the window only.

| Option of `mcp` | Does |
|---|---|
| `--allow CMD` | Without the window, let these commands go too: CLA and INS, then P1 and P2 if they matter, `?` for any hex digit (`--allow "80 60" --allow "8? D6 ?? 01"`); for a session no one watches. `--allow "FF C2"` would let the agent send any frame to a contactless card through a transparent exchange, one that writes, locks or presents a password included: the frame isn't judged |
| `--dangerously-allow-all-commands` | Without the window, let every command go, one that writes, verifies a PIN or authenticates too: nothing stops a wrong PIN or key, whose tries can block the card. The agent is told so |
| `--no-window` | Serve the agent here even when the window is open (`--demo` does too) |
| `--lib`, `--decoder`, `--no-decoders`, `--allow-read`, `--allow-write` | As for `run`, without the window |

Any card may be on the reader, a test card or a real one: you answer for the cards you use and
for what you have the agent do with them. The commands, the answers and what a script prints
(keys included) reach the agent's model. `run` stops after 300 seconds, `eval` and `send` after 60, unless their
`timeout` says otherwise. That limit is the card's: the time the person takes to answer an
approval in the window doesn't count. An approval waits for them 10 minutes at most, then goes:
nothing is sent, and the agent reads why and to call again once they are there. Given late, an
approval may find that the phone has forgotten the MIFARE Classic sector it authenticated: the
command then answers `69 82`, and the sector needs authenticating again. Whatever
happens, a command of a call that stopped or passed its time limit never goes, approved or not.
The agent's scripts ask no question: `params` gives the values, the defaults the rest.

**A reader that doesn't answer** holds no call. A card may keep its reader waiting, and a reader
may stop answering, until the card is taken out; PC/SC documents no way to end that wait. When the
call passes its time limit, or the agent's client cancels it (or the person stops it in the
window), ApduStudio stops waiting and tells the agent which reader hasn't answered which
command, and what ends it: taking the card out, or unplugging the reader. A phone is told to
stop the command instead, and the call ends as the phone says. Until the reader
answers, the calls that need it say that it is busy, while `readers` (which marks it busy),
`exchanges`, `describe` and `reference` answer, and `connect` can choose another reader. The
reader's late answer is told with the next call. In the window, the agent is told only of the
commands its calls sent: a reader the person's command keeps is marked busy, and the window
tells the person its late answer.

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
version = 2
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
# the port ApduStudio listens for phones on (7816 when absent)
phone_port = 7816
# the time a card has for each command through a phone, in ms (10000 when absent)
phone_timeout = 5000
# the phones paired as readers: name = [its key's fingerprint (SHA-256), the day paired, the day
# it last linked]
[phones]
'Pixel 6' = ['A1234567A1234567A1234567A1234567A1234567A1234567A1234567A1234567', '2026-12-19', '2026-12-20']
```

- The file is written when a setting changes, through a temporary file renamed over the old
  one. If it can't be written, the change still holds for this run and the status line says why.
- A missing file, or a value ApduStudio can't read, gives the system's theme. A file that can't be
  read at all is reported at start.
- `--theme` sets the theme for one run and leaves the file alone.
- The window and `apdustudio-cli phone` read the paired phones from the file again before they
  change them, so that one doesn't write over the other's. ApduStudio's key for the phones isn't
  in the file: see [ApduStudio's key](#a-phone-as-a-contactless-reader).
- A file written by a newer ApduStudio (a higher `version`) is read for what this version knows,
  and never written over. The file says `version = 2` once it holds a paired phone,
  `phone_port` or `phone_timeout`, else `version = 1`: ApduStudio 1.4.0 reads a version 1 file
  whole and writes it, and leaves a version 2 file alone, so going back to it loses no phone.

## The log file

**Start log** writes `ApduStudio.log` (next to the executable on Windows, in the folder ApduStudio
was started from elsewhere, or your home folder when that is `/` or read-only), or the file chosen
with **...** beside it, which the settings keep. Each command, its answer and its check are
written as below, with the time taken unless `--no-times` is given; a run writes its report, laid out the same way, which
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
