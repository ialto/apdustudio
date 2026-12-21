# Using an Android phone as a contactless reader

**Status:** decided on 2026-12-18; not implemented.

This study describes how ApduStudio could send APDUs through the NFC of an Android phone, as it
does through a contactless PC/SC reader: what the platforms allow, the options, the design
chosen, its security, figures measured on three phones, and the app the person would use. The
reference of what exists stays the README, [js-api.md](../js-api.md) and
[js-scripts.md](../js-scripts.md).

Statements about a platform or a tool cite their source (see [Sources](#sources)); figures come
from [Measurements](#measurements). What wasn't verified is said so.

## Decisions

| Subject | Decision |
|---|---|
| Use | The phone as a contactless reader first; following a session from the phone, read-only, later |
| Platform | Android 10 (API 29) and later, where TLS 1.3 is on by default [S1] and the low-latency Wi-Fi lock exists [S2]. No iOS |
| Link | The local network first; a USB cable, through adb, later |
| Cards | ISO-DEP cards over NFC-A and NFC-B. Other cards later, through PC/SC part 3's storage card commands |
| What crosses the link | APDUs and the ATR, as with a PC/SC reader: the app builds the ATR and answers class FF as PC/SC part 3 says. For the phone's screen only, ApduStudio's words for each command |
| Encryption | TLS 1.3 on every link, both ends pinned by their certificate's fingerprint; `rustls` with its default provider, `aws-lc-rs`, or `ring` if `aws-lc-sys` fails the Linux build |
| Payment cards | Not limited, as through a PC/SC reader; ApduStudio is for test cards |
| Session following | The phone shows what the window shows, test PINs and keys included |
| On the phone | The card shown even with no PC linked; ApduStudio's words with each command; a Stop button always in view |
| Distribution | Google Play only, as "ApduStudio for Android"; no APK on GitHub |
| Code | In this repository, under `android/`, kept in step with ApduStudio by the protocol's version |
| Pairing | By QR code only in the first increment (2026-12-19): a typed code short enough to type would let a machine on the same network pose as the PC. A typed code comes back later, with a design of its own |
| Agents | Through the window only in the first increment (2026-12-19): the window holds the listener and shows it; `apdustudio-cli mcp` alone lists no phone and opens no port |

## Use cases

| Use case | Kept | Why |
|---|---|---|
| The phone as a contactless reader, listed beside the PC/SC readers | First | For whoever has no contactless reader at hand, or wants to see how a phone handles their card: lengths, timing, presence checks |
| Following a session from the phone, read-only | Later | To watch a long run or an agent away from the PC, or show it to a colleague |
| The phone's own secure elements (UICC, eSE), through Android's Open Mobile API | No | Access depends on rules that only the element's issuer sets |
| The phone as a card (HCE) | No | Android picks the service by the AID of the SELECT, the UID is random and the ATS can't be set [S3]; and card emulation is the half of a payment relay attack that cashes out (see [Relay attacks](#relay-attacks)) |
| Reading back the NDEF that ApduStudio wrote to a tag | No | Any NFC app does it |
| Approving an agent's commands on the phone | No | The window's approval is the one guard between an agent and a card's counters; kept on the PC, it never depends on the link's security, and is read on a large screen |

## What the platforms allow

### Android, as a reader

- **Reader mode.** `NfcAdapter.enableReaderMode` keeps the NFC controller in reader mode while
  the activity is in the foreground, and turns card emulation off. Its flags choose the
  technologies polled and can skip the platform's NDEF check and its sounds; an extra sets the
  delay of the presence checks [S4].
- **Sending an APDU.** `IsoDep.transceive` sends a command and returns the answer; the platform
  splits and joins the frames. It blocks, and must not run on the main thread. It throws
  `TagLostException` when the card has left, `IOException` on a failure, and
  `SecurityException` when the tag object is used after the card left the field [S5]; only the
  latest tag object of a card that came back can be used [S6].
- **Lengths.** `getMaxTransceiveLength` gives the most bytes a command can have, and
  `isExtendedLengthApduSupported` whether extended APDUs go; the documentation gives no figure
  [S5].
- **Time.** `setTimeout` sets how long `transceive` waits, in milliseconds; the default isn't
  documented [S5].
- **What the card said at activation.** A type A card's historical bytes and a type B card's
  higher layer response [S5]; ATQA and SAK [S7]; a type B card's application data and protocol
  information [S8]; the card's identifier [S6].
- **No reset.** No call open to an ordinary app turns the field off or resets the card; turning
  NFC on or off is for system and device-owner apps [S4].
- **The antenna.** From Android 14 (API 34), `getNfcAntennaInfo` may give where the phone's NFC
  antennas are, in millimetres [S4] [S9].

### Android, on the network

- **Local network.** An app that targets Android 17 (API 37) needs the runtime permission
  `ACCESS_LOCAL_NETWORK` to open a TCP connection to a local address [S10].
- **TLS 1.3** is supported, and on by default, from Android 10 (API 29) [S1].
- **Wi-Fi's power save.** A Wi-Fi lock in `WIFI_MODE_FULL_LOW_LATENCY` mode (API 29) gives
  Wi-Fi's latency priority while the phone is on an access point, the screen on and the app in
  the foreground [S2].
- **adb** needs USB debugging on, and the computer's key accepted on the phone [S11].
  `adb reverse`, which adb's help lists, carries a connection from the phone to the computer.

### Other platforms

- **iOS.** An app reaches an ISO/IEC 7816 card through the AIDs listed in its Info.plist; a
  SELECT of an AID not listed fails [S12] [S13] [S14]. Only a card of the MIFARE family whose
  AID isn't listed still comes, as `NFCMiFareTag`, which can send ISO 7816 APDUs [S15]. Exploring
  a card whose AIDs aren't known, ApduStudio's main use, would need a build of one's own.
- **Web NFC** reads and writes NDEF only; ISO-DEP and card emulation are out of its scope
  [S16] [S17]. No web page can be the reader.

## The options

ApduStudio reaches a card through two traits, `CardSystem` and `CardLink` (`src/reader.rs`),
which PC/SC and the fake reader implement. Above them nothing changes: the runner, scripts, the
MCP guard, the approvals in the window, the decoders, the log. A phone reader is one more
implementation of the traits. The ways to build it:

| Option | Verdict |
|---|---|
| A reader inside ApduStudio, relayed by an app over the local network | Chosen: no driver, and every ApduStudio feature through the phone |
| The same, over a USB cable through `adb reverse` | Later, for networks that keep the phone and the PC apart; it needs adb and USB debugging [S11] |
| A virtual PC/SC reader on the PC, as vsmartcard's Remote Smart Card Reader does [S18] | Left: a driver to install and maintain on each system |
| A web page with Web NFC | Impossible: NDEF only [S16] [S17] |
| An iPhone app | Left: only the AIDs listed when the app is built [S12] [S13] |
| Bluetooth Low Energy instead of the network | Left: a Bluetooth stack on each system, for the case USB already covers |

## The design

### In ApduStudio

- A module `reader::phone` implements the traits over the link. A composite system lists the
  PC/SC readers, then the paired phones ("Phone Pixel 6 (NFC)").
- It sits in the library, so the window, `apdustudio-cli` (`readers`, `send`, `run`) and agents
  all use phones; agents through the window only, which holds the listener and shows it. Scripts
  and JavaScript libraries work unchanged through a phone.
- The listener is off by default: the **Phones** dialog in the window, `--phones` in a terminal.
  It stops when ApduStudio closes.
- An agent's command to a phone reader goes through the same guard (`src/mcp/guard.rs`) and the
  same approval in the window (`src/app/agent.rs`). The phone approves nothing.
- `--demo` adds a simulated phone, so that the window and the help show one without a phone.

### In the app

- **The ATR.** When a card comes, the app builds its ATR as PC/SC part 3 says for a contactless
  card: `3B 8n 80 01`, the n historical bytes, the check byte [S19]. A type A card whose
  historical bytes are `41 50 44 55` gives `3B 84 80 01 41 50 44 55 05`. A type B card's eight
  historical bytes are the ATQB's application data and protocol information, then a byte whose
  high nibble is the MBLI of the ATTRIB exchange and whose low nibble is 0 [S19]. Android gives
  the first seven [S8] and not the MBLI [S5], so the app sets the eighth byte to 0. For the
  type B card measured, this ATR was the one a contactless PC/SC reader gave.
- **Class FF.** The app answers PC/SC part 3's GET DATA itself: `FF CA 00 00 00` gives the UID
  (a type B card's 4-byte PUPI), `FF CA 01 00 00` a type A card's historical bytes; `6A 81` says
  a function isn't supported, `6C xx` the length to ask for [S19]. The UID comes from
  `Tag.getId()`; for the type B card measured, it was the one a PC/SC reader gave.
- **Every other APDU** goes to the card as it is, and its answer back.
- **While linked**, the app keeps the screen on and holds the low-latency Wi-Fi lock [S2].
- **Nothing of its own.** The app sends no command of its own and has no field to type one.

### The link

One JSON object per line, as on ApduStudio's MCP channel (`src/mcp/channel.rs`), inside TLS
(see [Security](#security)). With made-up values:

```text
phone -> PC  {"hello": 1, "app": "0.1.0", "device": "Pixel 6", "max": 65279, "extended": true}
phone -> PC  {"card": "in", "atr": "3B 84 80 01 41 50 44 55 05"}
PC -> phone  {"id": 7, "apdu": "00 A4 04 00 06 F0 41 50 44 55 01 00", "timeout": 5000}
phone -> PC  {"id": 7, "answer": "6F 08 84 06 F0 41 50 44 55 01 90 00", "ms": 18}
PC -> phone  {"id": 8, "apdu": "FF CA 00 00 00"}
phone -> PC  {"id": 8, "answer": "08 A1 23 45 90 00", "ms": 0}
phone -> PC  {"card": "out"}
```

Besides the APDUs and the ATR, the link carries what a PC/SC service says of a reader (the
phone's limits, a card in or out, an error) and, for the phone's screen, ApduStudio's words for
each command: its name, whether it only reads, who sent it, and the meaning of the status word.
The PC sends; the phone answers and reports. No message lets the phone start a command. Each
side says which versions of the protocol it speaks, and a mismatch names the side to update.

### Errors, lengths and time

- **Errors are named as PC/SC names them**, each with words that help:
  - a card gone is `SCARD_W_REMOVED_CARD`: "The phone lost the card. Hold it still against the
    back of the phone, then Reconnect.";
  - a time out is `SCARD_E_TIMEOUT`. Android reports a card that doesn't answer in time as lost,
    up to about 0.1 s after the time set, so the duration tells a time out from a card gone;
  - a command that fails with the card still there (`IOException`) is
    `SCARD_E_COMM_DATA_LOST`;
  - a stale tag object, the card having left and come back between two commands, is a card
    gone as well; the command isn't sent again by itself;
  - a CCID escape command is `SCARD_E_UNSUPPORTED_FEATURE`.
- **Lengths.** A command longer than the phone's maximum is refused before it is sent, with both
  figures: "This command has 70,000 bytes; the phone sends 65,279 at most." Below that, the card
  can set the limit, and for the longest commands the phone too: when a long command fails, the
  message gives the longest one that went through with this card on this phone.
- **Timeouts.** The timeout bounds the whole command, not each frame, so the app sets it from
  the command's length and expected answer, never shorter than the command needs.
  `reader::phone` keeps a deadline of its own above it, so that a session never waits for ever.
- **The NFC service** can hang: the app calls it off its interface's thread, with a deadline on
  each call. After a card lost to a time out, or a `connect()` that fails on a card just found,
  it turns reader mode off and on once before it says the card can't be reached.
- **Durations** shown are the phone's own measure of `transceive`, without the network.

### The end of a connection

- **Leave.** The app keeps the card connected from one ApduStudio connection to the next, so the
  card keeps its selected application.
- **Reset.** The app turns reader mode off and on, which made each phone measured activate the
  card again, its selected application dropped; `close()` then `connect()` kept it on the
  LG G6. The message says that the phone doesn't tell whether the card lost its power.
- **Unpower** is refused, as no call turns the field off [S4]; the message says to take the card
  away and lay it back.

### Following a session, later

A second page of the app shows the exchanges of a session as they come, on any reader: time,
reader, command, status word and its meaning, verdict. The PC sends the fields of the
`exchanges` tool, which `--json` and **Save...** already write. The phone can't stop a run, send
a command or approve one.

## Security

### A network, for the first time

ApduStudio has no network access today: its channel to agents is a named pipe or a Unix socket,
"never the network", and its JavaScript has none ([js-scripts.md](../js-scripts.md),
`src/mcp/channel.rs`). A phone link changes that, so:

- the listener is off until the person turns it on, and stops when ApduStudio closes;
- only paired phones get past the handshake;
- JavaScript still has no network: a script sees a reader, never the link;
- both ends refuse addresses that aren't local (private IPv4 ranges, link-local, unique local
  IPv6): a barrier to a relay through the internet, not proof against a VPN or a tunnel;
- on Windows, the first listening may bring the firewall's prompt; the README will say so.

### Pairing

1. ApduStudio makes, once, a key and a certificate of its own, kept with its settings.
2. **Pair a phone...** in the window, or `apdustudio-cli phone pair`, shows a QR code: the PC's
   addresses, the port, the SHA-256 fingerprint of its certificate, and a token valid once, for
   two minutes.
3. The app scans it (no typed code in the first increment). It connects over TLS 1.3, checks the
   fingerprint, and sends the token and its own certificate, whose key the phone's keystore
   keeps.
4. The window asks: "Pair Pixel 6? It will be able to act as a reader for ApduStudio."
5. Later connections authenticate both sides by their fingerprints, with no token or password.
   **Forget**, on either side, ends the pairing.

The idea of a QR code that configures the app comes from vsmartcard's remote reader [S18].

### Encryption

Both ends must be authenticated, and the exchanges kept from being changed. Otherwise a machine
on the same network that passed itself off as the PC, by ARP spoofing say, could send the card
writes, or VERIFYs with wrong PINs, past the approval that only the window asks. Wi-Fi's own
encryption keeps out who hasn't the network's key, not the other devices on it.

TLS 1.3 gives both, and confidentiality with them: the suites Android 17 offered, AES-GCM and
ChaCha20-Poly1305, all encrypt. It
runs on every link, USB included, since any program on the PC can reach a port of its loopback.
On the PC: `rustls` with its default provider, `aws-lc-rs`; `rcgen` makes the certificate and
`qrcode` the code [S20]. On the phone: Android's own TLS. Post-quantum key exchange isn't
required, as the traffic of test cards is unlikely to need secrecy for long; Android offers it
from API 37 when an app asks (see [Other observations](#other-observations)).

### Relay attacks

NFCGate, a research tool, captures and relays NFC traffic between two devices through a server
[S21]. NGate, malware built on it, had victims tap their payment card on their own phone while
the attackers' phone, emulating the card, withdrew cash [S22]. An APDU relay is the architecture
of such attacks. What keeps this one from serving them:

- **No card emulation**: the half that pays isn't built.
- **Commands from ApduStudio only**, each shown on the phone, so that the person holding the
  card sees what is sent to it.
- **The foreground only**: reader mode works while the app is in the foreground [S4]; no service
  in the background, nothing while the phone is locked.
- **Pairing by sight**: the QR code read from the PC's screen, then confirmed in the window.
- **The local network only**: both ends refuse addresses that aren't local. Latency can't tell
  a relay: even with the low-latency lock, a legitimate first command after a pause sometimes
  took 60 to 90 ms (see [Wi-Fi](#wi-fi)).

Payment cards aren't limited through a phone, as they aren't through a PC/SC reader: the
protections above hold whatever the card, and ApduStudio is for test cards. The exchanges, which
may hold test PINs and keys, stay in the app's memory and are never written to its storage.

## Measurements

Made on 2026-12-18 with a prototype kept outside this repository: an Android app in reader mode
and a program on the PC that sends lists of APDUs, linked by USB (`adb reverse`), then by Wi-Fi.
Three phones: a Pixel 6 and a Pixel 11 Pro on Android 17 (API 37), and an LG G6 on Android 9
(API 28), below the minimum chosen, for comparison. The Pixels' vendor files set up
STMicroelectronics's NFC stack; the G6's log shows NXP's. Test cards: two of type A, one
of type B. Commands: SELECTs of the MF and of ApduStudio's made-up AID `F0 41 50 44 55 01`,
padded to the lengths tried; and, to see whether a selected application stays selected, the type
B card's own reading commands.

### Phones and cards

| Measure | Pixel 6 | LG G6 | Pixel 11 Pro |
|---|---|---|---|
| `getMaxTransceiveLength`, extended APDUs, default timeout | 65,279 bytes, yes, 618 ms | the same | the same |
| A round trip over USB, no card (median of 200) | 2.5 ms | 11.4 ms | 0.63 ms |
| A 7-byte command, time on the phone, type B / type A card (median of 50) | 9.0 / 4.6 ms | 10.0 / 5.8 ms | 10.1 / 6.0 ms |
| The longest command answered, type B card, timeout of 5 s | 16,393 bytes, in 1.75 s; the card lost at 32,777 | 16,393 bytes, in 1.9 s; lost at 32,777 | 32,777 bytes, in 3.4 s |
| The longest command answered, a type A card | 60 bytes, 61 once in two tries; from 62, the card lost | 61 bytes; from 62, lost | 61 bytes; from 62, the command failed |
| A command over 65,279 bytes | refused by Android before sending | the same | the same |
| A long command at the default timeout | lost after 0.68 s | after 0.65 and 0.73 s | after 0.64 s |
| A long command with a timeout of 300 ms | lost after 0.30 to 0.31 s | after 0.31 s | after 0.32 s |
| The card after a time out | found again by itself, 0.7 to 5.8 s later | not found: the NFC service hung until NFC was turned off and on in the settings | not found in 30 s; found 0.15 to 0.73 s after reader mode off and on |
| `close()` then `connect()` | 11 to 14 ms; the selected application dropped | 110 to 115 ms; kept | 15 to 17 ms; dropped |
| Reader mode off and on | the card found again 62 to 87 ms later; dropped | 0.34 to 0.95 s later; dropped | 152 to 155 ms later; dropped |
| Idle 10 s with the default presence checks, 5 s with one every 50 ms | the selection kept | kept | kept |

The time out rows come from the second type A card on the Pixel 6, and from the type B card on
the other two.

### Wi-Fi

The Pixel 6 and the Pixel 11 Pro, on the same Wi-Fi network, on 5 GHz:

| Measure | Pixel 6 | Pixel 11 Pro |
|---|---|---|
| A round trip without a card, messages back to back | 6.6 ms; 6.9 ms with the low-latency lock | 9.6 ms; 8.4 ms with the lock |
| The first round trip after a pause of 0.2 s or more | 97 ms at the median, 9 to 177 ms | 97 ms at the median, under 20 ms 3 times in 20 |
| The same, with the low-latency lock | 9.4 ms at the median; 4 times in 20 near 62 ms | 14 ms at the median; up to 89 ms |
| A short command's time on the network after a pause of 1 or 5 s | 94 to 210 ms; 12 to 75 ms with the lock | 15 to 112 ms; 9.5 to 59 ms with the lock |

The PC's own `ping` to the Pixel 6, once a second, took 27 to 188 ms, 106 ms on average: a
delay that points to the phone's Wi-Fi power save, as the lock mostly removes it.

### Other observations

- **Placing the card matters.** A type B card lying badly on the Pixel 6 was lost and found again
  about 80 times in 4 minutes; laid flat and still, it answered 50 commands out of 50, and 3,000
  over 11 minutes before that.
- **A command can reach a stale tag object.** Four times in those losses, a command failed 1 to
  2 ms after it was sent, with `SecurityException` "Tag ... is out of date": the card had left
  and come back in between.
- **The timeout bounds the whole command.** On the Pixel 6, with the second type A card, whose
  commands of 4 and 16 KB take 0.4 and 1.5 s: at 3,000 ms both went through; at 300 ms both were
  lost after 0.30 to 0.31 s; at 100 ms, after 0.11 to 0.13 s. With the type B card, long
  commands went at about 9 KB/s: 4 KB in 0.45 s, 16 KB in 1.75 s.
- **The type A card's limit is the card's.** In a contactless PC/SC reader, it answered commands
  of up to 60 bytes, not 61. The other type A card took 16,009 bytes through the Pixel 6.
- **The G6's NFC service can block.** Turning reader mode off and on from the app's main thread
  froze the app until Android reported it not responding; once it took 37 s. On the G6 too,
  `connect()` sometimes failed on a card just found, and reader mode off and on connected it.
- **Presence checks did no harm.** At one every 50 ms, commands took as long as with the default;
  changing the delay means turning reader mode on again, which activates the card again.
- **TLS.** Against `rustls` with `aws-lc-rs`, Android 17's TLS offered x25519, secp256r1 and
  secp384r1, with one key share, for x25519. rustls's default order puts secp384r1 before
  X25519 [S20], so the handshake ended on secp384r1, after a retry as the times suggest: 50 ms
  over USB, 86 ms over Wi-Fi. With the order X25519MLKEM768, X25519, secp256r1, it ended on
  X25519 in 29 and 40 ms (medians of 10, a debug build of the server). Asked
  through `SSLParameters.setNamedGroups` (API 37) [S23], the phone offered X25519MLKEM768, and
  the handshake agreed it. A trust manager that compares the certificate's SHA-256 accepted the
  paired PC and refused another.
- **Size.** On Windows x64, with the release profile, a TLS 1.3 server, a certificate and a QR
  code add 0.9 MB to each executable with `ring`, 1.3 MB with `aws-lc-rs`, for 13 or 14 more
  crates, built with the C compiler that the build already uses.

Not measured yet:

- a phone with another NFC stack, and one with NXP's on Android 10 or later;
- a busier Wi-Fi (an office, a guest network), and the firewall's prompt;
- whether phones fill in `getNfcAntennaInfo`.

## The app

The app is a reader: it sends nothing of its own, has no field to type a command, and approves
nothing. Its screen tells at a glance which PC it serves, whether the card is in place, and what
is sent to the card. The person at the PC glances at it; or a second person holds the card while
someone, a script or an agent drives ApduStudio.

### The reader page

- **The link**: the PC's name and address. **Stop**, always in view, closes the link at once;
  ApduStudio says "The person at the phone stopped the link", and the app links again only when
  the person asks.
- **The card**: absent, or in place with its technology, UID and ATR. A card that isn't ISO-DEP
  is named so: "This card doesn't take APDUs (no ISO-DEP): ApduStudio can't use it through a
  phone yet."
- **The exchanges** of the current link: the command's name and bytes, the answer, the status
  word and its meaning, the phone's duration. A command that isn't a reading command is marked
  in words, with who sent it: typed in the window, a script, or an agent's command approved in
  the window. The names and meanings come from ApduStudio; the app decodes no command, and the
  bytes are always shown.
- **A long command** shows "Hold still" and the time it has taken.
- **With no PC linked**, the page still shows the card laid on the phone and the phone's limits,
  and sends the card nothing: where the card goes, and whether this card and this phone suit
  ApduStudio, can be seen before any pairing.

### Placing the card

- The first time, and whenever the card keeps being lost: "Lay the card flat on the table, and
  the phone on it, screen up."
- From Android 14, the app draws where the antenna is, when the phone gives it [S4] [S9];
  otherwise: "Move the card slowly over the back of the phone until it vibrates."
- The platform's sound at each discovery is turned off [S4]: the app vibrates once when the card
  arrives, twice when it is lost, and tells TalkBack.
- While the app reads, the phone neither pays nor acts as a card, since reader mode turns card
  emulation off [S4]. The help says so.

### Pairing and the PCs

- No account. Phones without NFC don't see the app on Google Play, as it declares NFC a required
  feature [S24]. If NFC is off, a button opens the NFC settings: an app can't turn NFC on
  [S4] [S24].
- The camera is asked for when the person taps **Scan**: pairing needs it, since the first
  increment has no typed code.
  For an app that targets API 37, the local network permission [S10] is asked with a sentence
  that says why.
- The paired PCs are listed, the last one first, and the app links to it when opened.

### Four screens, sketched

With made-up values; `(o)` and `( )` stand for the link's light, `[ ]` for a button. Screen 4
draws the antenna only on a phone that gives its place.

```text
+------------------------------------------+    +------------------------------------------+
| ApduStudio                      Settings |    | ApduStudio                      Settings |
| ---------------------------------------- |    | ---------------------------------------- |
| (o) Linked to DESKTOP-1         [ Stop ] |    | ( ) No PC linked                         |
|     192.168.1.20, Wi-Fi                  |    | Pair this phone with ApduStudio on your  |
| ---------------------------------------- |    | PC to use it as a reader.                |
| Card in place             NFC-A, ISO-DEP |    | [              Pair a PC               ] |
| UID 08 A1 23 45                          |    | ---------------------------------------- |
| ATR 3B 84 80 01 41 50 44 55 05           |    | Card in place             NFC-B, ISO-DEP |
| ---------------------------------------- |    | UID 1A 2B 3C 4D                          |
| Exchanges: 3                             |    | ATR 3B 88 80 01 A1 23 45 67 ..           |
| SELECT                             18 ms |    | Nothing is sent to the card.             |
|   00 A4 04 00 06 F0 41 50 44 55 01 00    |    | ---------------------------------------- |
|   90 00  Success                         |    | This phone                               |
| GET DATA                            6 ms |    | Longest command             65,279 bytes |
|   00 CA DF 20 00                         |    | Extended APDUs                       Yes |
|   DF 20 01 2A  90 00  Success            |    | NFC                                   On |
| VERIFY                  [Verifies a PIN] |    |                                          |
|   00 20 00 01 04 31 32 33 34             |    |                                          |
|   Agent, approved in the window          |    |                                          |
|   90 00  Success                         |    |                                          |
+------------------------------------------+    +------------------------------------------+
         1. Linked, a card in place                   2. No PC: the card and the phone

+------------------------------------------+    +------------------------------------------+
| <- Your PCs                              |    | ApduStudio                      Settings |
| ---------------------------------------- |    | ---------------------------------------- |
| DESKTOP-1                       [ Link ] |    | ! The card keeps losing contact          |
|   Last linked today                      |    |   Lost 6 times in the last minute. Lay   |
| LAB-PC                          [ Link ] |    |   it flat on the table, and the phone    |
|   Last linked 3 days ago                 |    |   on it, screen up.                      |
| ---------------------------------------- |    | ---------------------------------------- |
| Pair a PC                                |    |           +------------------+           |
| In ApduStudio on your PC, open Phones,   |    |           |  +------------+  |           |
| then Pair a phone. Scan the code it      |    |           |  |  antenna   |  |           |
| shows.                                   |    |           |  +------------+  |           |
| [            Scan the code             ] |    |           |                  |           |
|                                          |    |           |   back of the    |           |
| The camera is asked for only when you    |    |           |   phone          |           |
| scan.                                    |    |           +------------------+           |
|                                          |    | Center the card here. The phone vibrates |
|                                          |    | when it finds it.                        |
|                                          |    | ---------------------------------------- |
|                                          |    | (o) Linked to DESKTOP-1         [ Stop ] |
|                                          |    |     Looking for the card again...        |
+------------------------------------------+    +------------------------------------------+
           3. Pairing and the PCs                           4. Placing the card
```

### When something goes wrong

| What happens | What the person reads |
|---|---|
| NFC is off | "NFC is off. Turn it on to use this phone as a reader.", with a button to the NFC settings |
| The phone's NFC stops answering | "The phone's NFC isn't answering. Turn NFC off and on in the settings." |
| The card keeps being lost | "The card keeps losing contact. Lay it flat on the table, and the phone on it." |
| A card lost to a time out | "The card didn't answer within 0.3 s. Looking for it again..." |
| The PC can't be reached | "Can't reach DESKTOP-1 at 192.168.1.20. Is ApduStudio waiting for phones (Phones, in its window)? Is this phone on the same network? Office and guest networks often keep devices apart." |
| The PC's identity changed | "DESKTOP-1 doesn't prove it is the PC this phone paired with. If ApduStudio was reinstalled there, pair again." There is no way to go on anyway |
| The versions differ | "This phone's app speaks version 1 of the link; ApduStudio needs 2.", with a button to Google Play |
| The app leaves the screen | In ApduStudio: "The phone's app left the screen: bring it back to go on." |

### Settings

Vibration on or off; the theme follows the system's, light or dark; About gives the app's
version, the link's version and the licences. No setting for timeouts or presence checks:
ApduStudio sets each command's timeout, and changing the delay of presence checks activates the
card again. English only, as ApduStudio.

### Not in the app

- A field to type commands, scripts, or the approval of a command.
- Exchanges saved or exported: ApduStudio's log keeps them on the PC.
- An account, telemetry, advertising, a service in the background, notifications.
- Screenshots blocked with `FLAG_SECURE` [S25]: people document their tests, and the cards are
  test cards.

### Later in the app

- Following a session (see [The design](#following-a-session-later)).
- A QR code that the phone's own camera opens in the app, through App Links [S26].
- "Waiting for approval in ApduStudio's window", while an agent's command waits there.
- Unpower guided by the phone: "Take the card away, then lay it back."
- The screen dimmed after a minute without an exchange.

## Distribution and maintenance

- **Name.** "ApduStudio for Android": Android's brand guidelines forbid "Android" in an app's
  name and offer "for Android" instead [S27]. Its icon is ApduStudio's.
- **Google Play only.** Play reaches users with no setting, and updates the app by itself, which
  keeps phones in step with the protocol the PC speaks. With Play App Signing, Google keeps the
  key that signs the app on the phones; an upload key signs the bundle sent to Play, and Google
  can reset it if it is lost [S28].
- **No APK on GitHub.** The README's download link and the site take the latest GitHub release.
  A release is made the latest by default, so an Android release would take the PC programs'
  place unless it was made with `make_latest` false [S29]. One channel also keeps every phone
  updated by Play.
- **Not on F-Droid for now.** F-Droid builds apps from source and refuses Google Play services
  [S30]. To keep that door open, the app reads the QR code with ZXing's core library
  (Apache-2.0) [S31], not with Google's ML Kit, whose smaller form goes through Google Play
  services [S32].
- **Code.** Kotlin and Gradle, under `android/` in this repository. The protocol's version keeps
  both sides in step; each has its own version number, the app's tags being `android-vX.Y.Z`.
  `scripts/check.sh` would gain an `--android` option, which needs a JDK and the Android SDK.
- **Maintenance.** Google Play raises the target API level it requires, as it did in 2025 and
  2026 [S33], and
  Android's changes, such as the local network permission [S10], follow.
- **Licence.** Apache-2.0, as ApduStudio. vsmartcard (GPL), NFCGate and Eclipse Keyple are
  sources of ideas, never of code [S18] [S21] [S34].

## Plan

1. **The phone as a reader**, over the local network, as described above, with a simulated phone
   in `--demo`, the tests below, and the protocol written down with its version in
   `docs/phone-link.md`.
2. Following a session from the phone, on the same link.
3. The USB link, if networks keep phones and PCs apart.
4. Finding the PC by mDNS (`mdns-sd`, Apache-2.0 OR MIT [S20]), when its address changes too
   often for a QR code scanned once.
5. Cards that aren't ISO-DEP (memory tags, NFC-F, NFC-V), through PC/SC part 3's storage card
   commands, which the app turns into each family's own; Eclipse Keyple's Storage Card Plugin
   API is a source of ideas [S34].

### Tests without hardware

- **A fake phone.** A test client speaks the protocol over the loopback with TLS and answers from
  `reader::fake`'s card. `cargo test` covers the pairing (a token used twice or expired, a
  fingerprint that doesn't match), a command and its answer, a card gone, a time out, a failure
  with the card still there, a stale tag, a command too long, Stop during a command, Reset, the
  ATR and the answer to `FF CA`.
- **The window** drawn headless in both themes with a phone among the readers, and the pairing
  dialog with its QR code.
- **`--demo`** with its simulated phone, in `tests/cli.rs` like the demo readers.
- **Shared transcripts.** The protocol's test exchanges, kept in this repository, replayed by the
  tests of both ends.
- **The app's screens** in each state, drawn on the JVM in both themes.
- **On phones only**: NFC itself, before each release of the app, with a reading script on test
  cards, through phones with different NFC stacks.
- The golden runs don't change: a phone reader adds no behaviour to the runs they cover.

## Open questions

- **`aws-lc-sys` on Linux.** It builds on Windows with nothing to install. Its build in the
  AlmaLinux 8 container of the Linux release, and the ABI check (`check-linux-abi.sh`), are left
  to the first build. If they fail, `ring` takes its place; rustls deprecated that provider in
  0.23.48 [S20], so it would need an `allow` to pass clippy's `-D warnings`.
- **The measurements still to make** (see [Measurements](#measurements)).

## Sources

Read on 2026-12-18.

- [S1] Android, [Behavior changes in Android 10](https://developer.android.com/about/versions/10/behavior-changes-all) (TLS 1.3 enabled by default) and [SSLSocket](https://developer.android.com/reference/javax/net/ssl/SSLSocket) (TLSv1.3 supported and enabled from API level 29).
- [S2] Android, [WifiManager](https://developer.android.com/reference/android/net/wifi/WifiManager): `WIFI_MODE_FULL_LOW_LATENCY` (API level 29) and its conditions; [WifiManager.WifiLock](https://developer.android.com/reference/android/net/wifi/WifiManager.WifiLock).
- [S3] Android, [Host-based card emulation](https://developer.android.com/develop/connectivity/nfc/hce).
- [S4] Android, [NfcAdapter](https://developer.android.com/reference/android/nfc/NfcAdapter): `enableReaderMode`, its flags, `EXTRA_READER_PRESENCE_CHECK_DELAY`, `FLAG_READER_NO_PLATFORM_SOUNDS`, `enable`, `disable`, `getNfcAntennaInfo`.
- [S5] Android, [IsoDep](https://developer.android.com/reference/android/nfc/tech/IsoDep): `transceive`, `getMaxTransceiveLength`, `isExtendedLengthApduSupported`, `setTimeout`, `getHistoricalBytes`, `getHiLayerResponse`.
- [S6] Android, [Tag](https://developer.android.com/reference/android/nfc/Tag): `getId`; the class description, on a tag that comes back.
- [S7] Android, [NfcA](https://developer.android.com/reference/android/nfc/tech/NfcA): `getAtqa`, `getSak`.
- [S8] Android, [NfcB](https://developer.android.com/reference/android/nfc/tech/NfcB): `getApplicationData`, `getProtocolInfo`.
- [S9] Android, [NfcAntennaInfo](https://developer.android.com/reference/android/nfc/NfcAntennaInfo) and [AvailableNfcAntenna](https://developer.android.com/reference/android/nfc/AvailableNfcAntenna) (API level 34).
- [S10] Android, [Local network permission](https://developer.android.com/privacy-and-security/local-network-permission).
- [S11] Android, [Android Debug Bridge (adb)](https://developer.android.com/tools/adb).
- [S12] Apple, [NFCISO7816Tag](https://developer.apple.com/documentation/corenfc/nfciso7816tag).
- [S13] Apple, [sendCommand(apdu:completionHandler:)](https://developer.apple.com/documentation/corenfc/nfciso7816tag/sendcommand(apdu:completionhandler:)).
- [S14] Apple, the entitlements [com.apple.developer.nfc.readersession.formats](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.nfc.readersession.formats) and [com.apple.developer.nfc.readersession.iso7816.select-identifiers](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.nfc.readersession.iso7816.select-identifiers).
- [S15] Apple, [NFCMiFareTag](https://developer.apple.com/documentation/corenfc/nfcmifaretag).
- [S16] Chrome, [Interact with NFC devices on Chrome for Android](https://developer.chrome.com/docs/capabilities/nfc).
- [S17] W3C Community Group, [Web NFC](https://w3c-cg.github.io/web-nfc/) (its former address, w3c.github.io/web-nfc, points there).
- [S18] vsmartcard, [Remote Smart Card Reader](https://frankmorgner.github.io/vsmartcard/remote-reader/README.html) and [Android Smart Card Emulator](https://frankmorgner.github.io/vsmartcard/ACardEmulator/README.html): both under GPL version 3.
- [S19] PC/SC Workgroup, [Part 3, Requirements for PC-Connected Interface Devices](https://pcscworkgroup.com/specifications/download/), revision 2.01.09 (June 2007): §3.1.3.2.3.1, table 3-5, the ATR of a contactless smart card; §3.2.2.1.3, GET DATA. Its amendment 1 and its supplement 2 (2.02.00) leave both as they are.
- [S20] crates.io: [rustls](https://crates.io/crates/rustls) 0.23.49, [ring](https://crates.io/crates/ring) 0.17.14 and its [repository](https://github.com/briansmith/ring), [aws-lc-rs](https://crates.io/crates/aws-lc-rs), [rcgen](https://crates.io/crates/rcgen) 0.14.12, [qrcode](https://crates.io/crates/qrcode) 0.15.0, [mdns-sd](https://crates.io/crates/mdns-sd) 0.23.1, [aws-lc-sys](https://crates.io/crates/aws-lc-sys) 0.47.0 with aws-lc-rs 1.19.0: their licence fields; and rustls 0.23.49's source as published there, where `crypto::ring::default_provider` is deprecated since 0.23.48, `prefer-post-quantum` is among the default features, and the aws-lc-rs provider's `DEFAULT_KX_GROUPS` put X25519MLKEM768 first, then secp384r1, X25519 and secp256r1.
- [S21] [NFCGate](https://github.com/nfcgate/nfcgate): Apache-2.0.
- [S22] ESET, [NGate Android malware relays NFC traffic to steal cash](https://www.eset.com/blog/en/research/ngate-android-malware-relays-nfc-traffic-to-steal-cash) (22 August 2024).
- [S23] Android, [SSLParameters](https://developer.android.com/reference/javax/net/ssl/SSLParameters): `getNamedGroups` and `setNamedGroups`, added in API level 37.
- [S24] Android, [NFC basics](https://developer.android.com/develop/connectivity/nfc/nfc) (`uses-feature` for NFC and Google Play), [`<uses-feature>`](https://developer.android.com/guide/topics/manifest/uses-feature-element) (Google Play's filtering), [Settings](https://developer.android.com/reference/android/provider/Settings) (`ACTION_NFC_SETTINGS`).
- [S25] Android, [WindowManager.LayoutParams](https://developer.android.com/reference/android/view/WindowManager.LayoutParams): `FLAG_SECURE`.
- [S26] Android, [About App Links](https://developer.android.com/training/app-links/about) and [Verify App Links](https://developer.android.com/training/app-links/verify-android-applinks).
- [S27] Android, [Brand guidelines](https://developer.android.com/distribute/marketing-tools/brand-guidelines): "Android" in app names.
- [S28] Google Play Console Help, [Use Play App Signing](https://support.google.com/googleplay/android-developer/answer/9842756): Google keeps the app signing key; the upload key, and its reset when lost.
- [S29] GitHub: [Releases API](https://docs.github.com/en/rest/releases/releases) (`make_latest`, the latest release), [Linking to releases](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases).
- [S30] F-Droid, [Inclusion Policy](https://f-droid.org/docs/Inclusion_Policy/).
- [S31] [ZXing](https://github.com/zxing/zxing): Apache-2.0, in maintenance mode.
- [S32] Google, [ML Kit barcode scanning](https://developers.google.com/ml-kit/vision/barcode-scanning/android) and [Google code scanner](https://developers.google.com/ml-kit/vision/barcode-scanning/code-scanner).
- [S33] Google Play, [target API level requirements](https://support.google.com/googleplay/android-developer/answer/11926878).
- [S34] Eclipse Keyple: [the project](https://github.com/eclipse-keyple) (EPL-2.0), its [Storage Card Plugin API](https://github.com/eclipse-keyple/keyple-plugin-storagecard-java-api) (MIT) and [Distributed Remote](https://github.com/eclipse-keyple/keyple-distributed-remote-java-lib) library (EPL-2.0).
