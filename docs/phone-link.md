# The phone link: protocol version 2

**Status:** version 2, 2026-12-23: version 1, approved on 2026-12-19, and the cards that don't take
APDUs ([the study](studies/phone-storage-cards.md)). Version 1 was never released: no program
speaks it.

This is the contract between ApduStudio and ApduStudio for Android, the app with which an
Android phone serves ApduStudio as a contactless reader ([the study](studies/smartphone.md),
decided on 2026-12-18). It says what goes over the link, in which order, and what each end does
with it, so that either end can be built from this text alone. The transcripts and vectors in
[`tests/phone-link`](../tests/phone-link/README.md) play its exchanges in the tests of both
ends.

## 1. Conventions

- The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY mean what RFC 2119 and RFC 8174 say,
  and only when they are in capitals.
- **The PC** is ApduStudio: its library, where the window or `apdustudio-cli` listens (§3.1).
  **The phone** is ApduStudio for Android. **The person** is whoever uses ApduStudio or holds
  the phone.
- **A link** is a connection on which a paired phone serves as a reader. **A pairing
  connection** is one on which a phone asks to be paired; once the person accepts, it goes on as
  a link.
- **An ISO-DEP card** takes APDUs, over ISO/IEC 14443-4: Android's `IsoDep` reaches it. **A
  storage card** is any other card the phone finds: a type A memory card, a type B card without
  ISO-DEP, an NFC-F card (the FeliCa family, JIS X 6319-4), an NFC-V card (ISO/IEC 15693). PC/SC
  part 3 gives such a card an ATR, and has the reader turn class FF commands into the card's own
  (§3.2.2.1); the phone does as a reader's firmware does.
- **An activation** is the time a card spends activated by the phone, from its arrival (or the
  phone activating it again) to its loss (§8.2).
- Bytes are written as hex pairs, `90 00`. The values in examples are made up for ApduStudio:
  the AID `F0 41 50 44 55 01`, the `DF 20` counter, the RID `A1 23 45 67 89`, the names
  DESKTOP-1 and Pixel 6.
- What ISO/IEC 7816-4, ISO/IEC 14443 and PC/SC define is said here in our own words. Section
  numbers in the form "part 3, §3.2.2.1.3" point to PC/SC part 3, revision 2.01.09 [PCSC3].
- Times are in milliseconds (ms) unless said otherwise.

## 2. Overview

The phone connects to the PC; the PC never connects to the phone. One TCP connection carries
TLS 1.3, both ends authenticated by certificates pinned when they paired. Inside, one JSON
object per line. The PC sends commands; the phone answers them, and reports its reader and the
card. No message lets the phone send a command, approve one, or reach anything of the PC but
its own reader.

```text
phone                                         PC, listening on 7816
  |--- TCP, TLS 1.3, both certificates ------->|
  |--- hello (versions, app, device) --------->|
  |<----------------- hello (version, name) ---|
  |--- reader (ready) ------------------------>|
  |--- card (in: ATR, UID, limits) ----------->|
  |<----------------- command (id 1, APDU) ----|
  |--- response (id 1, answer, duration) ----->|
  |<----------------- meaning (id 1) ----------|
  |<----------------- ping --------------------|
  |--- pong ---------------------------------->|
  |--- card (out) ---------------------------->|
  |<----------------- bye ---------------------|
```

A first connection pairs: the phone scans a QR code that the PC shows, which names the PC's key
and holds a one-time token; the phone and the window show the same comparison value, and the
person confirms in the window; the connection then goes on as a link (§4).

## 3. Transport

### 3.1 The listener

- **Who listens.** ApduStudio's window, and `apdustudio-cli` where it offers phones. The MCP
  server alone (`apdustudio-cli mcp`) never listens and lists no phone: agents reach phones
  through the window, which holds the listener and shows it.
- The PC MUST NOT listen until the person turns the listener on or opens a pairing. It MUST
  stop listening, and end its links with `bye` `closing`, when the person turns it off or the
  program that listens ends. While it listens, it says so where the person sees it.
- **Port.** The one in the PC's settings: TCP 7816 by default (unassigned in IANA's registry on
  2026-12-19). The QR code and each `hello` carry it. The PC never listens on another by itself:
  if the port is taken, it says so, and where the setting is, and listens on nothing. The paired
  phones know the port, and a port that moved would lose them.
- **Addresses.** The link is IPv4 only. The PC MUST listen only on the local addresses (§3.2)
  of the interfaces that count, which it gives in the QR code and in `hello` (§4.1), and never
  on every interface (`0.0.0.0`): a VPN or a mesh network may have an interface that the system
  counts as private, through which peers far away reach the PC, and a virtual machine's adapter
  lets the PC's virtual machines reach it. An interface counts when it is up, has a local IPv4
  address, and is:
  - a Wi-Fi adapter, whether or not the system marks it as hardware: the PC's mobile hotspot is
    a virtual Wi-Fi adapter (Wi-Fi Direct's, on Windows), and the phones on it are on a network
    the PC makes, within radio range. A Wi-Fi Direct adapter with no address listens nowhere;
  - an Ethernet adapter that the system marks as hardware; or, only when no adapter of these two
    kinds counts,
  - the Ethernet adapter, not hardware, that holds the default route: the route to `0.0.0.0/0`
    with the lowest metric in the system's routing table. That is the adapter of a virtual
    switch or a bridge that holds the PC's own address on the local network, its hardware
    adapter then having none (Hyper-V's External switch, a Linux bridge). The PC MUST NOT take
    instead the adapter of the source address the system picks towards an outside address: a
    VPN that takes all traffic through two routes, to `0.0.0.0/1` and `128.0.0.0/1`, captures
    that choice while `0.0.0.0/0` stays on the Wi-Fi.

  Tunnels, the loopback and every other adapter don't count. How each system says it, and what
  was measured:

  | System | Wi-Fi or Ethernet | Hardware (for Ethernet) | The default route | Checked |
  |---|---|---|---|---|
  | Windows | `GetAdaptersAddresses`: `IfType` 71 (`IF_TYPE_IEEE80211`) or 6 (`IF_TYPE_ETHERNET_CSMACD`), `OperStatus` up | `GetIfEntry2`: `InterfaceAndOperStatusFlags.HardwareInterface` set | `GetIpForwardTable2(AF_INET)`: the rows whose `DestinationPrefix` is `0.0.0.0/0`; the lowest of the row's `Metric` plus its interface's (`GetIpInterfaceEntry`: `Metric`); its `InterfaceIndex` | Measured on one Windows 11 PC on 2026-12-19: types, the hardware mark, the default route and its metrics |
  | Linux | `/sys/class/net/<name>/type` 1, and the interface up; Wi-Fi when `/sys/class/net/<name>` also holds `wireless` or `phy80211` | A `device` link in `/sys/class/net/<name>`; an interface under `/sys/devices/virtual/net` (a bridge, TAP or TUN, a container's) isn't hardware | `/proc/net/route`: the rows whose `Destination` and `Mask` are 0; the lowest `Metric`; its `Iface` | Not measured |
  | macOS | `SCNetworkInterfaceGetInterfaceType`: `IEEE80211` or `Ethernet` | By the interface's name: `bridge`, `utun`, `vnic`, `vmnet`, `vmenet` and the like aren't hardware. So a non-hardware Ethernet adapter never counts on macOS, not even as the last resort | Not read from the table: the source address the system picks towards an outside address only orders the addresses (the QR code's first), and never chooses one | Not measured, neither the hardware test nor the order |

  When those addresses change, the PC listens on the new ones, and gives them in the next
  `hello`. The Phones dialog shows each interface it listens on, by the name and description
  the system gives it, with its addresses, so that the person can tell an adapter that passes
  as hardware (a VPN's, say); and it says so when no interface counts.
- **Before TLS.** On each TCP connection it accepts, the PC MUST also check that the phone's
  address and the address the phone reached are both local (§3.2), and otherwise close the
  connection at once, before the TLS handshake: a second barrier, should the first fail.
- **Limits.** The PC MUST close a connection whose TLS handshake hasn't ended within 5 s of its
  start, or whose first message hasn't come whole within 5 s of the handshake's end. Each is one
  deadline, which what arrives doesn't move: a peer that sends a byte now and then is closed when
  it passes, as one that sends nothing. The PC MUST hold at most 4 connections at a time that
  haven't sent their first message, and close the others at once.
- **TCP.** Both ends SHOULD turn Nagle's algorithm off (`TCP_NODELAY`): the messages are small,
  and each command waits for its answer.
- **The phone** MUST connect only to local addresses (§3.2). It tries each address it knows for
  the PC, the last one that worked first; it MAY try them at the same time. It gives each 5 s to
  connect and keeps the first connection whose TLS handshake succeeds, closing the others. A
  phone that reaches the PC at none of them says so, and that scanning a new QR code (pairing
  again, §4.2) gives it the PC's addresses now.
- **Android's local network permission.** On Android 17 and later, an app that targets API 37
  needs the runtime permission `ACCESS_LOCAL_NETWORK` to connect to a local address (study). The
  app asks for it at the first pairing, once a QR code reads `ok` and before it connects, with a
  sentence that says why: "To reach the PC whose code you scanned, ApduStudio for Android needs
  your local network. It connects to that PC only." Refused, the phone connects to nothing: the
  PC sees nothing, and its phone reader stays not linked. The phone says "Without local network
  access, this phone can't reach your PC.", then "ALLOW IT IN ANDROID'S SETTINGS: THE KEY BELOW
  OPENS THEM", with a key to them, and says the same whenever it would link without the
  permission. The transcript
  `pair-no-local-network` plays it.

### 3.2 Local addresses

An IPv4 address is local when it lies in one of these blocks:

| Block | What it is |
|---|---|
| `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16` | Private networks (RFC 1918) |
| `169.254.0.0/16` | Link-local (RFC 3927) |

An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is judged by its IPv4 address. No other address is
local in this version: no other IPv6 address (a unique local IPv6 address may be a VPN's), not
`100.64.0.0/10`, the shared address space that some VPNs use, and not the loopback, as a program
on the PC is no phone. Tests MAY allow the loopback. The vectors `local_address` give examples.

This keeps out a relay through the internet. It proves nothing against a VPN or a tunnel that
hands out private addresses, nor against a stranger on the same Wi-Fi: the handshake and the pins
stand there (§12).

### 3.3 TLS

- TLS 1.3 (RFC 8446), and nothing earlier: both ends MUST refuse an earlier version. On Android,
  the socket enables `TLSv1.3` alone.
- The PC is the TLS server and the phone the client. The PC MUST ask for a client certificate on
  every connection, and refuse a connection without one; the phone MUST present its own.
- Each end keeps its TLS library's cipher suites: `rustls` with its `aws-lc-rs` provider on the
  PC, Android's own TLS on the phone (the study's choices).
- **Key exchange.** The PC SHOULD prefer, in this order, X25519MLKEM768, X25519 and secp256r1.
  Android's client sends one key share, for X25519, and rustls's default order (with aws-lc-rs:
  X25519MLKEM768, secp384r1, X25519, secp256r1) puts secp384r1 before X25519, which cost a
  second round trip in the study. The phone keeps Android's groups; it MAY
  offer X25519MLKEM768 where Android lets an app ask for it (API 37). A post-quantum exchange
  isn't required.
- **No early data, no resumption.** Both ends MUST refuse early data (0-RTT), which the network
  can replay. The PC MUST NOT issue session tickets or keep sessions to resume (rustls's server
  does both by default): every connection makes a full handshake, with both certificates. A
  resumed handshake would let a phone past the pins without its certificate being checked. As a
  second barrier, the PC judges the phone again at its first message, by the fingerprint of the
  key the connection authenticated, whatever the handshake decided (§5.3).
- The phone connects to an address and MUST NOT check names in the PC's certificate. Neither end
  sends ALPN.
- The end that closes a connection sends TLS's `close_notify`, then closes TCP.

### 3.4 Certificates, and what is pinned

- Each end has one key pair and one self-signed X.509 certificate, with an ECDSA key on the P-256
  curve, signed with ECDSA and SHA-256. The PC makes them once. The phone makes its key in the
  Android Keystore, which never lets it out, and uses the certificate the Keystore makes for it.
- Only the key in a certificate means anything here: its names, serial number, extensions and
  dates are ignored, and an end MUST NOT refuse a certificate for its dates. A certificate SHOULD
  be valid until 9999-12-31 23:59:59, RFC 5280's value for "no expiry", so that no library
  balks at it.
- **The fingerprint** of a certificate is the SHA-256 of the DER encoding of its
  SubjectPublicKeyInfo: 32 bytes (on Android, `PublicKey.getEncoded()` gives that encoding). It
  names the key, and stays the same if the certificate is made again on the same key.
- **The comparison value** of a pairing is the first 8 bytes of the SHA-256 of 80 bytes: the
  pairing's token (16 bytes, §4.1), then the PC's fingerprint, then the phone's (32 bytes each),
  written as 16 upper-case hex digits in four groups of four: `C145 444E A191 87A5`. The phone
  computes it once it has read the QR code, before it connects; the PC once the handshake has
  authenticated the phone's key. Each pairing's token gives another value. The person compares
  the two when pairing (§4.2); the vectors `comparison` give cases.
- **What is pinned.** Each end keeps the fingerprint of each peer it paired with: the phone
  keeps the PC's, the PC keeps the phone's. An end looks only at the first certificate the other
  sends, builds no chain and knows no certificate authority. The handshake's own signature
  proves that the other holds the key; the fingerprint says whether it is the one paired with.
  The vectors `fingerprint` give fingerprints.
- **The phone** judges the PC during the handshake, by the fingerprint it keeps for the PC it
  links to or, when it pairs, the one in the QR code. If the PC fails, the phone MUST end the
  handshake and send nothing.
- **The PC** judges the phone during the handshake. Outside a pairing, it MUST refuse a phone
  whose fingerprint it doesn't keep, with TLS's alert `access_denied`. While a pairing is open
  (§4.1), it accepts a phone it doesn't know, which may then send `pair` and nothing else
  (§5.3). It records the fingerprint of the key the handshake authenticated, never one a message
  gives, and judges the phone by it again at its first message (§3.3).
- **A phone refused.** In TLS 1.3 the phone sends its certificate in its last flight, once it
  has checked the PC's CertificateVerify and Finished, and its handshake is complete when it has
  sent its own Finished. The PC's `access_denied` therefore reaches the phone at its first read
  after its handshake completed, under the keys of the handshake in which the PC proved its key.
  Only such an alert, read after the phone's handshake completed and before the PC's first
  message, is the PC's refusal: the phone MUST then forget that PC (§4.4). An `access_denied`
  that comes during the handshake isn't the PC's: anyone who holds the PC's certificate, which
  isn't secret, can send one before the PC's key is proven. The phone MUST take it as a PC it
  didn't reach, and keep the PC (§11.3). After the PC's first message, the alert only ends the
  link. With Android's `SSLSocket`, the handshake has completed once `startHandshake()` has
  returned: an alert that `startHandshake()` throws came during the handshake.

## 4. Pairing

### 4.1 The QR code

**Pair a phone...** in the window, or `apdustudio-cli phone pair`, opens a pairing and shows its
QR code. The PC MUST listen while a pairing is open. There is no code to type in this version.

- **The token**: 16 bytes from a cryptographically secure random generator, made for each
  pairing. A pairing stays open, and its token valid, until a phone pairs with it, the person
  closes its dialog or stops the terminal's command, 120 s pass, or it stops on an error
  (§4.2). Opening a pairing ends the one before: one pairing is open at a time. The PC MUST NOT
  write a token anywhere: not in a log, a transcript, `--json`'s output or the settings. It
  keeps it in memory only, and after a pairing that succeeded, for 120 s more and for the phone
  it paired (§4.2).
- **The text** of the QR code, all of it upper case so that QR's alphanumeric mode holds it:

  ```text
  APDUSTUDIO-PAIR:1:<port>:<token>:<fingerprint>:<address>+<address>
  ```

  | Field | Written as |
  |---|---|
  | `APDUSTUDIO-PAIR:` | The prefix |
  | `1` | The format, in decimal |
  | port | In decimal, with no leading zero: `7816` |
  | token | 32 hex digits, no spaces |
  | fingerprint | The PC's (§3.4), 64 hex digits, no spaces |
  | addresses | 1 to 4 local IPv4 addresses of the PC (§3.2), in dotted decimal with no leading zeros, joined by `+`, the likeliest first |

  For example (on one line):

  ```text
  APDUSTUDIO-PAIR:1:7816:3C7A19E2058B41D60F9327AE5C18F46B:90D4B36DAAF379104E31811387A31D45
  8992A63772E962F9509580E7635018CC:192.168.1.20+10.0.0.5
  ```

- **The PC's addresses** are those it listens on (§3.1), the one with the default route first
  (on macOS, the one the system picks as source towards an outside address).
- **Reading a QR code.** The phone reads the text in any case, and judges, in this order:
  1. without the prefix: `not_a_code`, "This QR code isn't an ApduStudio pairing code.";
  2. a format other than a positive decimal number with no leading zero: `not_a_code`; a format
     above 1: `newer`, "This pairing code comes from a newer ApduStudio: update ApduStudio for
     Android.";
  3. anything that doesn't follow the table above (a field missing or too many, a port of 0 or
     above 65,535, a token or a fingerprint of another length, a host name, an address that
     isn't four decimal numbers up to 255, more than 4 addresses): `not_a_code`;
  4. an address that isn't local: `not_local`, "This code gives an address outside the local
     network: ApduStudio for Android connects only on the local network.";
  5. otherwise `ok`.

The vectors `pairing_qr` and `pairing_read` give QR codes and their readings.

### 4.2 The pairing exchange

1. The phone reads the QR code (§4.1). Once it reads `ok`, and before it connects, the phone
   computes the pairing's comparison value from the code's token and fingerprint and its own key
   (§3.4), shows it until the pairing ends, and says: "Pair only with a PC you control. While
   linked, it can send any command to the card you lay on this phone."
2. The phone connects (§3.1) and, during the handshake, accepts the PC only if its fingerprint is
   the QR code's. When no pairing is open, a PC that doesn't know the phone refuses its
   certificate with `access_denied` (§3.4): the phone reads the alert once its handshake has
   completed, the PC's key checked, and takes that refusal as `no_pairing`. An `access_denied`
   during the handshake isn't the PC's (§3.4): the phone takes it as a PC it didn't reach.
3. The phone sends `pair` (§6.1), with the token, as its first message.
4. The PC answers, then closes the connection:
   - `error` `version` if they share no version (§7);
   - `error` `no_pairing` if no pairing is open, to a phone it knows (it refused any other in
     the handshake): none was, it expired, its dialog was closed, a phone paired with it, or it
     stopped;
   - `error` `wrong_code` if the token isn't the open pairing's; the PC compares in constant
     time. The third wrong token stops the pairing, and the window says so: "A device sent 3
     wrong pairing codes: pairing stopped. Start again." If the window's question then waits
     for another phone (item 5), the PC withdraws it and sends that phone `error`
     `pairing_stopped`;
   - `error` `pairing_stopped` if another connection already presented this token with
     another key, and the person hasn't answered yet: the pairing stops, the PC withdraws its
     question and sends the same error to the other connection. The window says "Two devices
     tried to pair with this code. Pairing stopped: start again.", and each phone "Another
     device tried to pair at the same time: pairing stopped. Start again."

   A `pair` with the token from the key that presented it before is the same phone trying
   again, not a second device: the PC closes the older connection if it is still open, sending
   nothing on it, and goes on with the new one. Its question to the person stays as it was, and
   its 120 s still count from the first `pair`.

   Once the person has accepted, the PC keeps the token in memory for 120 s after the pairing
   ended, for the phone it paired only: a `pair` with it from that key gets `paired` again at
   once, with no second question, and the connection goes on as a link, since the first `paired`
   may not have reached the phone (the transcript `pair-retry-after-accept`). From any other
   key, that token is answered as when no pairing is open.
5. Otherwise the PC asks the person, naming the device as it names itself and showing the
   comparison value it computes from the token, its own fingerprint and that of the key the
   handshake authenticated: "A phone that calls itself "Pixel 6" asks to pair. Pair it only if
   its screen shows C145 444E A191 87A5. It will then be able to act as a reader for
   ApduStudio." In a terminal, `apdustudio-cli phone pair` asks the
   same, and only on a terminal: with a standard input that isn't one, it refuses.
6. The person accepts: the PC keeps the phone (§4.3), the pairing ends, and the PC sends
   `paired`; the connection is then a link, as after `hello` (§5.3). The person refuses:
   `error` `refused`. No answer within 120 s of the `pair` message: `error` `no_answer`. Either
   ends the pairing, and the PC closes the connection. While the question waits:
   - the person closes the pairing (its dialog, or stops the terminal's command), or opens
     another: the PC withdraws the question, sends the waiting phone `error` `refused`, and
     closes the connection;
   - another device sends the third wrong token: `error` `pairing_stopped` (item 4);
   - the connection drops: the question stays, for the phone's retry (item 7);
   - the phone sends `bye`, or `error` (`protocol`, the only one it sends): the PC withdraws the
     question, the window says "The phone stopped pairing.", and the PC closes the connection.
     The pairing stays open, as before any `pair`, until its time runs out: a next `pair` gets
     a question of its own.
7. The phone waits up to 130 s from its first `pair` for `paired` or `error`; there are no pings
   before the link (§11.1). On `paired`, it keeps the PC (§4.3) and goes on as on a link. If the
   connection ends before either, the phone connects again and sends the same `pair`, until
   those 130 s have passed (the transcripts `pair-retry` and `pair-retry-after-accept`); after
   that, it says the pairing didn't finish, and to scan a new code.

On `no_pairing`, the phone says: "This QR code was used already, or expired: show a new one in
ApduStudio. If you didn't pair another device, forget it there." A paired phone MAY pair again:
the PC replaces what it keeps for that fingerprint.

Why a comparison value: the device's name is whatever the device says, and the QR code is on a
screen that others may see (a screen share, a photograph). A device that read it and presents the
token first makes the window show a value drawn from its own key, which isn't the one on the
person's phone. To make the two match, it would need a key whose value, for this token, is the
phone's: a search of about 2^64 keys on average, which can start only once the QR code is seen,
and must end within the pairing's 120 s. A value seen on a phone's screen at an earlier pairing
is worth nothing, since each token gives another. Both screens show all four groups: people tend
to compare the first and the last.

### 4.3 What each end keeps

| | The PC | The phone |
|---|---|---|
| Its identity | Its key, in a file of its own, apart from the settings (§12) | Its key in the Android Keystore, which doesn't let it out (StrongBox where the phone has it) |
| Each peer paired | The phone's fingerprint, its device name, when it was paired, when it last linked | The PC's fingerprint, name, port and addresses (from `paired`, then each `hello`), when it was paired, when it last linked |
| Never | A token, anywhere | A token, once used |

The PC keys its phones by fingerprint. Two phones of the same model are two readers, which the
PC MUST name apart: it keeps the second one's name numbered, from 2, when it pairs it ("Pixel 6
(2)"), so that the readers are "Phone Pixel 6 (NFC)", "Phone Pixel 6 (2) (NFC)", "Phone Pixel 6
(3) (NFC)"...

**New identity**, in the PC's Phones dialog, makes a new key for a key that may have leaked:
every phone must then pair again. A phone whose PC presents another key says: "DESKTOP-1 doesn't
prove it is the PC this phone paired with. If 'New identity...' was chosen in its Phones dialog,
or ApduStudio reinstalled, pair again." There is no way to go on anyway.

### 4.4 Forgetting

- **Forget**, on either end, removes the peer from what that end keeps, and acts at once.
- If they are linked at that moment, the end that forgets sends `bye` `forgotten` and closes. The
  other end MUST then forget too, so that both ends agree, and say so: "DESKTOP-1 forgot this
  phone: pair again to use it."
- Forgotten on the PC while not linked: at the phone's next try, the PC refuses its certificate
  with `access_denied`, which the phone reads once its handshake has completed, the PC's key
  proven (§3.4); or, if a pairing is open there, the PC answers its `hello` with `error`
  `not_paired`. The phone MUST then forget the PC, and say: "DESKTOP-1 no
  longer knows this phone: pair again."
- Forgotten on the phone while not linked: the PC isn't told. Its entry stays until the person
  forgets the phone there, and shows when the phone last linked.

## 5. Messages

### 5.1 Framing

- One message per line: a JSON object (RFC 8259) in UTF-8, then one line feed (`0A`). No line
  feed inside a message (JSON escapes those in strings), no carriage return, no empty line, no
  byte order mark. Spaces between JSON's tokens are allowed.
- A line holds at most 262,144 bytes, line feed included. A receiver MUST NOT keep more of a
  line than that: a longer line is a protocol error, found once the limit is passed.
- Each message has a field `type`, which says what it is (§6).
- A receiver MUST ignore a field it doesn't know, whatever its value, so that a later edition of
  version 2 can add an optional field; and a field that doesn't apply to the message's case (a
  `card` `out` with an `atr`), whatever its value too. These are protocol errors: bytes that
  aren't UTF-8; a line that isn't one JSON object; a key written twice in one object, at any
  depth; a `\u` escape whose four digits aren't all ASCII hex digits (`0` to `9`, `A` to `F`,
  `a` to `f`: not another script's digits, nor fullwidth letters); a lone surrogate (§5.2); an
  unknown `type`; a required field missing; a known field of the wrong type (`null` included)
  or out of its range; a word outside a field's list (an open word of the right form excepted,
  §5.2); a message from the wrong end.
- The line's object is level 1, and each object or array inside a value one level deeper. A
  sender MUST NOT nest deeper than 16 levels; a receiver MAY take a deeper value as a protocol
  error.
- A sender writes each message whole, and flushes it at once.
- The vectors `message` give lines that are messages, and lines that are protocol errors.

### 5.2 Values

| Kind | Written as | Examples |
|---|---|---|
| Bytes | A string of upper-case hex pairs separated by one space, with nothing before or after; empty for no bytes | `"6F 08 84 06 F0 41 50 44 55 01 90 00"`, `""` |
| Integer | A JSON number of decimal digits only: no sign, no fraction (not even `.0`), no exponent; from 0 to 2^53 − 1 unless the field says less | `5000` |
| Boolean | `true` or `false` | |
| Text | A JSON string | `"Pixel 6"` |
| Word | A string from the field's list | `"ready"` |
| Open word | A string of 1 to 32 characters among lower-case ASCII letters, digits and `_`. The field names the words known in this version; a receiver MUST ignore a word of this form that it doesn't know, so that a later word needs no new version (§7) | `"mifare_classic"` |

- Bytes in any other form (lower case, no spaces, two spaces, a tab) are a protocol error. The
  vectors `hex` say which forms pass.
- **Text lengths**, in Unicode code points once JSON's escapes are read: a character outside the
  Basic Multilingual Plane counts 1, though it takes 2 UTF-16 units (Kotlin's `String.length`).
  `device` 1 to 40, `pc` 1 to 64, `app` 1 to 32, `show.name` 0 to 64, the `text` of `meaning` and
  `error` 0 to 500. A longer text is a protocol error. So is a `\u` escape of a surrogate that
  isn't half of a pair, a high one then a low one: the string would be no Unicode text.
- **Cleaning text.** Before any text from the other end reaches a person, a log, `--json`'s
  output or an agent (the reader's name that MCP's `readers` gives, say), the end cleans it, by
  Unicode's general categories:
  1. it removes every character of categories Cf (format characters: among them the
     bidirectional controls, the zero-width characters, the soft hyphen, and the tag characters
     U+E0001 and U+E0020 to U+E007F, which carry hidden text to a language model), Cn
     (unassigned, noncharacters included), Co (private use) and Cs (surrogates), and these
     characters, which show nothing but can carry data: the variation selectors U+FE00 to
     U+FE0F and U+E0100 to U+E01EF, U+180B to U+180F, the combining grapheme joiner U+034F, and
     the Hangul fillers U+115F, U+1160, U+3164 and U+FFA0. It leaves nothing in their place: a
     zero-width joiner or a variation selector inside a word leaves the word joined;
  2. then each run of characters of categories Cc (controls), Zl, Zp (the line and paragraph
     separators) and Zs (spaces, the no-break space U+00A0 included) becomes one space,
     U+0020, between two characters kept, and nothing at either end.

  The categories are those of the Unicode version the end's platform has; the vectors `clean`
  use only characters whose treatment hasn't changed since Unicode 6.3. The end shows the result
  as plain text, never as markup, on one line. Whether to trim combining marks stacked on one
  character is each end's choice: the protocol neither requires nor tests it.
- The PC names the phone's reader from `device` cleaned so, never from the raw text; a `device`
  that cleaning empties gives "Phone (NFC)", and a second one "Phone (2) (NFC)" (§4.3).

### 5.3 The course of a connection

```text
                  the phone                                 the PC
TLS done          sends pair or hello                       waits for it, 5 s at most
after pair        waits for paired or error, 130 s          asks the person; paired or error
after hello       waits for hello or error                  hello, or error (not_paired, version)
on the link       reader first, then card if one is in
                  card, reader, response, pong              command, cancel, reset, meaning, ping
the end           bye or error, then close                  bye or error, then close
```

1. The phone's first message is `pair` or `hello`. The PC sends nothing before it.
2. The PC judges the versions first (§7), then the phone, by the fingerprint of the key the
   connection authenticated, whatever the handshake decided (§3.3). A phone it doesn't keep got
   past the handshake only because a pairing is open (§3.4): it may send `pair`, and on any other
   message the PC answers `error` `not_paired`, then closes; the pairing stays open. Outside a
   pairing, such a phone, which the handshake should have refused, gets `error` `not_paired`
   whatever it sends.
3. The link starts with the PC's `hello` or `paired`. The phone's first message on it MUST be
   `reader`; then, if a card is on the phone, its `card` message, once the card is told (§8.2).
   `bye` and `error` may come from either end at any point of the link, before `reader` too, and
   end it as they do anywhere else; any other message before `reader` is a protocol error.
4. **One request at a time.** The PC MUST NOT send a `command` or a `reset` while another awaits
   its `response`. The first request on a link has the `id` 1, and each next one the last plus
   1, commands and resets alike. The phone MUST NOT queue a request: one that comes while
   another awaits its response is a protocol error, which names both `id`s, and the phone sends
   nothing of it to the card.
5. The phone sends one `response` to each request. A `response` for an `id` that awaits none is
   a protocol error.
6. **Card first, then response.** Before a request's `response`, the phone sends the `card` and
   `reader` messages that the request brought about and that it knows of then, so that when a
   call returns in ApduStudio, its view of the card is current. Stop on the phone is the one
   exception (§11.2).
7. After each `response` to a `command` whose outcome is `ok`, the PC MUST send `meaning` for
   it, before any other message, as soon as it has read the response: the phone MAY show the
   time between the two as the link's round trip.

A protocol error ends the connection: the end that finds it sends `error` `protocol`, with a
`text` that says what was wrong, and closes.

## 6. The messages

### 6.1 From the phone

**`pair`**: the first message of a pairing connection.

| Field | Type | Content |
|---|---|---|
| `versions` | Array of 1 to 16 integers, each ≥ 1 | The versions of this protocol the phone speaks |
| `app` | Text | The app's version, `0.1.0` |
| `device` | Text | The phone's model as Android gives it (`Build.MODEL`), never a name the person gave the phone; cut to 40 code points (§5.2), never inside a character |
| `max_command` | Integer, 4 to 65,544 | Once the phone knows its limits (below): the longest command it sends |
| `extended` | Boolean | With `max_command`: whether it sends commands in extended form |
| `token` | Bytes, 16 | The token of the QR code |

**`hello`**: the first message of a link. The fields of `pair` without `token`.

**The phone's limits.** Android gives `IsoDep.getMaxTransceiveLength()` and
`IsoDep.isExtendedLengthApduSupported()` only through a card connected, though they are the
phone's, not the card's. So the app records them at the first ISO-DEP card, keeps them, and from
then on sends them in each `pair` and `hello`, both or neither, so that ApduStudio can show them
before any card. They are ISO-DEP's only. Each `card` `in` gives its own card's limits: those are
the figures ApduStudio judges a command by (§9.2).

**`reader`**: the reader's state, sent first on a link, then at each change.

| Field | Type | Content |
|---|---|---|
| `state` | Word | `ready`: reader mode is on, cards may come. `away`: the app left the screen, reader mode is off. `nfc_off`: NFC is off in the phone's settings. `nfc_stuck`: the phone's NFC service doesn't answer |

Before a state other than `ready`, the phone sends `card` `out` for a card that was in.

**`card`**: a card came, left, or was activated again (§8).

| Field | Type | When | Content |
|---|---|---|---|
| `state` | Word | Always | `in`: a card is activated, an ISO-DEP card or a storage card (§8.2). `out`: the card of that number left, or its activation ended |
| `card` | Integer ≥ 1 | Always | The activation's number (§8.2) |
| `cause` | Word | `in` | `arrived`: the card came into the field, came back after a loss, or is on the phone as a link starts. `reset`: the phone activated it again without it leaving (§8.2) |
| `tech` | Word | `in` | `A` or `B`: ISO/IEC 14443 type A (NFC-A) or type B (NFC-B). `F`: NFC-F, the FeliCa family (JIS X 6319-4). `V`: NFC-V (ISO/IEC 15693). An ISO-DEP card is `A` or `B` |
| `uid` | Bytes, 0 to 10 | `in` | `Tag.getId()`: a type A card's UID, a type B card's PUPI; an NFC-F card's IDm and an NFC-V card's UID, 8 bytes each. An NFC-V UID keeps the order in which Android gives it, which is the order the card sends it in, least significant byte first, as the ATQA does (§8.1) |
| `atr` | Bytes, 5 to 20 | `in` | The ATR as §8.3 builds it |
| `historical` | Bytes | `in`, ISO-DEP card of type A | `IsoDep.getHistoricalBytes()`, all of them |
| `atqa` | Bytes, 2 | `in`, type A | `NfcA.getAtqa()`, in the order Android gives it (§8.1) |
| `sak` | Bytes, 1 | `in`, type A | The low byte of `NfcA.getSak()` |
| `application_data` | Bytes, 4 | `in`, type B | `NfcB.getApplicationData()` |
| `protocol_info` | Bytes, 3 or more | `in`, type B | `NfcB.getProtocolInfo()` |
| `pmm` | Bytes, 8 | `in`, type F | `NfcF.getManufacturer()`: the PMm |
| `system_code` | Bytes, 2 | `in`, type F | `NfcF.getSystemCode()` |
| `dsfid` | Bytes, 1 | `in`, type V | `NfcV.getDsfId()` |
| `response_flags` | Bytes, 1 | `in`, type V | `NfcV.getResponseFlags()` |
| `hi_layer_response` | Bytes, 1 or more | `in`, ISO-DEP card of type B; optional | `IsoDep.getHiLayerResponse()`: what the card adds to its answer to ATTRIB, which a PC/SC reader doesn't pass on. Absent when Android gives none (null, or no bytes) |
| `storage_classes` | Array of 1 to 8 open words, none twice | `in`; optional | The classes for a card's memory that Android offers for this tag: `mifare_classic` (`MifareClassic`) and `mifare_ultralight` (`MifareUltralight`). Absent when it offers none. Its list is open (below) |
| `max_frame` | Integer, 1 to 65,514 | `in`, a storage card | The longest frame the phone sends the card: `getMaxTransceiveLength()` of the class that serves it (§8.5). **Its presence says that the card is a storage card**; an ISO-DEP card has none |
| `max_command` | Integer, 4 to 65,544 | `in` | The longest command the phone takes for the card. ISO-DEP: `IsoDep.getMaxTransceiveLength()`, 65,544 at most. A storage card: `max_frame` + 30, what the longest transparent exchange puts around a frame, its lengths in their shortest form (§8.7); the PC takes each figure as it comes, and checks neither by the other |
| `extended` | Boolean | `in` | Whether the phone takes extended form. ISO-DEP: `IsoDep.isExtendedLengthApduSupported()`. A storage card: true, the phone reading those commands itself |

`hi_layer_response` and `storage_classes` are optional: an end that doesn't know them ignores
them (§5.1), and a sender leaves either out rather than send it empty. ApduStudio shows them
with the card's other facts; nothing else depends on them.

- `storage_classes` tells the person whether this phone can reach the card's memory. Android
  offers such a class only on a phone that implements it; on another phone the same card
  offers `NfcA` only. A class missing therefore says nothing of the card, only of the phone.
- Its words are open words (§5.2), unlike other fields' words: a receiver ignores one it
  doesn't know, so that a class a later Android offers needs no new version (§7). A value that
  isn't an open word's form, `null`, or a word given twice, known or not, is a protocol error.

**`response`**: the end of a request.

| Field | Type | When | Content |
|---|---|---|---|
| `id` | Integer | Always | The request's |
| `outcome` | Word | Always | How it ended (§9.6) |
| `answer` | Bytes, 2 to 65,538 | `ok` of a command | The answer as the card gave it, its status word included, or the phone's own to a class FF command (§8.4) and to any command for a storage card (§8.5). `IsoDep` giving fewer than 2 bytes is `failed`, not `ok` |
| `us` | Integer | Always | The phone's own measure of `IsoDep.transceive`, in microseconds, without the network; for a storage card, of the calls that reached the card, together (§8.5); for a reset, from reader mode turned off to the card activated or given up; 0 when nothing reached the card (a class FF command the phone answers alone, a refusal). The PC gives it as the command's time, to the person, scripts and agents alike, and says it is the phone's measure; its own, with the network, comes apart, in the exchange's detail |
| `nfc_timeout` | Integer ≥ 1 | `timeout` of a command; optional | The NFC timeout the phone set for the command, when it bounded it below the one §9.3 computes: W, after a failure (§9.3). Absent otherwise, and on any other outcome |

**`pong`**: the answer to `ping`. No field.

**`bye`** and **`error`**: as from the PC (§6.3).

### 6.2 From the PC

**`hello`**: the answer to the phone's `hello`; the link starts. **`paired`**: the answer to
`pair` once the person accepted; the link starts. Both have these fields:

| Field | Type | Content |
|---|---|---|
| `version` | Integer | The version chosen (§7) |
| `app` | Text | ApduStudio's version, `1.5.0` |
| `pc` | Text | The PC's name, its host name |
| `port` | Integer, 1 to 65,535 | The port it listens on |
| `addresses` | Array of 1 to 4 texts | Its local IPv4 addresses now (`192.168.1.20`), the likeliest first |

The phone SHOULD replace the port and addresses it keeps for the PC with these.

**`command`**: an APDU for the card (§9).

| Field | Type | Content |
|---|---|---|
| `id` | Integer ≥ 1 | The request's number |
| `card` | Integer | The activation the command is for |
| `apdu` | Bytes, 4 to 65,544 | The command, as ApduStudio sends it |
| `timeout` | Integer, 1 to 600,000 | How long the card may take, in ms (§9.3) |
| `show` | Object | For the phone's screen only (§9.5) |
| `reading` | Boolean; optional | True for a reading command, whose NFC timeout the phone may bound after a failure (§9.3) |

`reading` is optional. The PC SHOULD send it, true, on each command its guard counts as
reading, those whose `show.reads` is true (§9.5): the reading commands of ISO/IEC 7816-4's
interindustry classes, PC/SC's in class FF, and those a library declares. It MAY leave it out,
which only bounds fewer commands, and MUST NOT send it on any other. The phone uses it only to
shorten a reading command's time after a failure (§9.3): it approves nothing by it, a class FF
command has no time to shorten, and a phone that doesn't bound commands
ignores it. `show.reads` can't serve: `show` is for the screen, and the phone acts on none of
it (§9.5).

**`cancel`**: stop the command `id` (§9.4). Field: `id`.

**`reset`**: activate the card again (§10.2). Fields: `id`, a request's number like a
command's; `card`, the activation.

**`meaning`**: ApduStudio's words for the status word of a command's `ok` response, for the
phone's screen. Fields: `id`; `text`, "Success".

**`ping`**: a sign of life (§11.1). No field.

### 6.3 From either end

**`bye`**: the link ends normally; the sender closes the connection after it.

| `reason` | Sent by | When |
|---|---|---|
| `stopped` | The phone | The person pressed Stop on the phone (§11.2) |
| `closing` | Either | The listener was turned off, ApduStudio ends, or the app ends |
| `forgotten` | Either | The person forgot the other end (§4.4) |
| `replaced` | The PC | A new link from the same phone takes this one's place (§11.3) |
| `silent` | Either | Nothing came for 12 s (§11.1) |

**`error`**: the connection ends on an error; the sender closes it after this message.

| `code` | Sent by | When |
|---|---|---|
| `version` | The PC | No version in common (§7); the message has `versions` |
| `not_paired` | The PC | During a pairing, a message other than `pair` from a phone the PC doesn't keep (§5.3) |
| `no_pairing` | The PC | A `pair` while no pairing is open (§4.2) |
| `wrong_code` | The PC | A `pair` with a token that isn't the open pairing's |
| `pairing_stopped` | The PC | Two connections presented the token of one pairing: both get it (§4.2) |
| `refused` | The PC | The person refused the pairing |
| `no_answer` | The PC | Nobody answered the pairing within 120 s |
| `no_response` | The PC | The phone didn't answer a request in time (§9.3) |
| `protocol` | Either | A protocol error (§5.1, §5.3) |

| Field | Type | Content |
|---|---|---|
| `code` | Word | As above |
| `text` | Text | What happened, in English. The receiver writes it to its log only, cleaned (§5.2), never to the window, the phone's screen or an agent; it shows the person its own words for the code (§10.3) |
| `versions` | Array of integers | With `version` only: the versions the PC speaks |

## 7. Versions

- This document is version 2. Version 1, which served ISO-DEP cards only, was never released: an
  end speaks version 2 alone. The phone lists the versions it speaks in `pair` or `hello`; the PC
  chooses the highest it speaks as well, and names it in `paired` or `hello`. A phone that is
  given a version it didn't list MUST take it as a protocol error.
- `pair` and `hello` keep their `type` and their `versions`, of the same type, in every version,
  and `error` `version` its `versions`. The PC reads those two first: when it shares no version
  with the phone, it answers `error` `version` whatever the rest of the message holds, so that
  the person learns which side to update. A line that §5.1 doesn't read as one JSON object, or a
  `versions` that isn't an array of 1 to 16 integers each ≥ 1, stays a protocol error. When they
  share a version, the PC reads the rest by the version it chose: a phone therefore writes its
  `pair` or `hello` so that each version it lists reads it. The vectors `version` with a `line`
  give a case.
- No version in common: the PC answers `error` `version` with the versions it speaks, and closes.
  Each end then tells the person which side to update: the one whose highest version is the
  lower. On the phone: "This phone's app speaks version 2 of the link; ApduStudio needs 3:
  update ApduStudio for Android.", with a button to Google Play. In ApduStudio: "ApduStudio
  speaks version 2 of the phone link; this phone's app needs 3: update ApduStudio." The vectors
  `version` give cases.
- A new version is needed for any change that an end of version 2 couldn't ignore: a new
  message, a new word in a field's list (but an open word, §5.2), a field that becomes
  required, a change of meaning. An optional field that an older end can ignore
  doesn't need one. An end SHOULD go on speaking the previous version while phones or PCs that
  need it are about.
- The protocol's versions are apart from the programs' (`vX.Y.Z` for ApduStudio,
  `android-vX.Y.Z` for the app). Each program's About says the versions of the link it speaks.

## 8. The reader and the card

### 8.1 What ApduStudio shows of a phone

The PC SHOULD list each paired phone as a reader while its listener is on, linked or not, after
the PC/SC readers, as "Phone Pixel 6 (NFC)": "Phone ", the `device` cleaned (§5.2) and
numbered when another paired phone has that name ("Pixel 6 (2)", §4.3), then " (NFC)". The
MCP server alone lists no phone (§3.1). A phone reader's state, and what a connection to it
gives:

| What the PC knows | Reader state | Connecting gives |
|---|---|---|
| Not linked | `SCARD_STATE_UNAVAILABLE` | `SCARD_E_READER_UNAVAILABLE`: "Phone Pixel 6 isn't linked: open ApduStudio for Android on it." |
| `reader` `away` | `SCARD_STATE_UNAVAILABLE` | `SCARD_E_READER_UNAVAILABLE`: "The phone's app left the screen: bring it back to go on." |
| `reader` `nfc_off` | `SCARD_STATE_UNAVAILABLE` | `SCARD_E_READER_UNAVAILABLE`: "The phone's NFC is off: turn it on in the phone's settings." |
| `reader` `nfc_stuck` | `SCARD_STATE_UNAVAILABLE` | `SCARD_E_READER_UNAVAILABLE`: "The phone's NFC isn't answering: turn NFC off and on in the phone's settings." |
| `reader` `ready`, no card | `SCARD_STATE_EMPTY` | `SCARD_E_NO_SMARTCARD` |
| `card` `in` | `SCARD_STATE_PRESENT`, with the ATR | A connection, protocol T=1; asked for T=0 only, `SCARD_E_PROTO_MISMATCH` |

A connection's status (`SCardStatus`) is present, powered and specific, T=1, with the ATR. A
storage card is a card like any other here, T=1 included, as through a PC/SC reader: ApduStudio
sends it what the person's commands and scripts say, and knows no more of it.

A card's `atqa` keeps the order in which Android gives its two bytes, which is the order the card
sends them in: ISO/IEC 14443-3 sends the least significant byte first, so an ATQA often written
`00 04` comes as `04 00`. ApduStudio only shows it, and turns it around nowhere.

### 8.2 Activations

- **Polling.** The phone's reader mode polls NFC-A, NFC-B, NFC-F and NFC-V
  (`NfcAdapter.FLAG_READER_NFC_A`, `_NFC_B`, `_NFC_F` and `_NFC_V`), with
  `FLAG_READER_SKIP_NDEF_CHECK`, so that Android sends the card nothing of its own. The phone
  serves every card it finds, by the first of these classes that Android lists for its tag:

  1. `IsoDep`: an ISO-DEP card, of type A or B, whatever else is listed. A card with a memory
     card's emulation beside its ISO-DEP side is served by its APDUs: part 3 forbids a reader to
     map commands for a card that understands them (§3.2.2.1).
  2. `MifareClassic`, then `MifareUltralight`: a type A storage card whose memory Android
     reaches.
  3. `NfcV`, `NfcA`, `NfcB`, `NfcF`: any other storage card.

  The class chosen is the only one the phone connects to for the card's stay: Android connects a
  tag to one class at a time.
- **Settling.** The phone tells a card by its `card` `in`. For a card that came into the field,
  it SHOULD send that message only once the card has stayed in place about 500 ms, and check then that it is still there. Laying a card on a phone or lifting it makes it
  come and go: the phone may find it and lose it within about 1 s. Told at once, each such flap
  reached the PC as an activation, which could end a connection to the card; a card that lay
  still was never lost (measured on a Pixel 6). A card gone before it has stayed is never told:
  no `card` message, no number, and no loss of its own. A card found again in place and lifted
  while it settles is the loss of the card told before, whose `card` `out` was already sent.
  While a card settles, the PC knows no card: a request naming the activation before it gets
  `no_card`, that activation's `card` `out` having been sent before, never `stale` (§9.1).
- Two cases are told at once, the card having lain on the phone through them:
  - a card activated again, of cause `reset` (below);
  - a card found again during a command, which ends as `stale` (§9.3): `card` `out`, then
    `card` `in` of cause `arrived` with a new number, before the response (§5.3).
- A card that the phone finds again while it lies there, with no command in flight (Android
  reports it as a new tag), has ended its activation: the phone sends `card` `out` at once, and
  tells the card again, with a new number, once it has settled.
- The phone gives a card a number, the `card` of its messages, when it tells it. The numbers
  told, as the PC sees them, MUST NOT repeat while the app runs: the first is drawn at random
  between 1 and 2^31 − 1 when the app starts, and each next one is the last told plus 1. A card
  never told takes none: a phone that numbers a card as it finds it gives the number back if
  the card goes before it is told, and the next card told takes it. So the numbers on a link
  follow each other. A random start keeps a number from one run of the app from meaning another
  card in the next.
- The phone keeps a card connected (`connect()` of its class) from one ApduStudio connection to the
  next and across links, so that the card keeps its selected application. Its activation number
  stays the same for as long as it stays activated.
- `cause` `arrived`: the card came into the field, or the phone found it again after losing it
  (it sent `card` `out` first), or a link starts with the card on the phone. `cause` `reset`:
  the phone activated the card again without it leaving and without `card` `out`, after a
  `reset` request (§10.2), after interrupting a command (§9.4), or after an
  `IllegalStateException` with the card still there (§9.3).
- The phone SHOULD notice a card that left with no command in flight within 1 s, and send
  `card` `out`. Android tells nothing by itself in reader mode: checking that the card is there
  once a second is enough (`isConnected()` of its class). The check may reach a storage card, and
  disturb what a script has under way: the phone SHOULD leave it out while a sector is
  authenticated (§8.5) or a transparent session is open (§8.7), until 30 s have passed since the
  last command, and for 3 s after a transparent exchange outside a session. A card that left is
  then found lost at the next command, or by the check once it comes back.
- An ApduStudio connection is bound to the activation that was current when it was made, or when
  it last reconnected. When that activation ends:
  - with `card` `out`, the connection's calls give `SCARD_W_REMOVED_CARD` until it reconnects;
  - with `card` `in` of cause `reset` and no `out` before it, they give `SCARD_W_RESET_CARD`
    until it reconnects.
- A Reconnect binds the connection to the current activation, as a Reconnect through a PC/SC
  reader goes on with the card now in it. With Leave it sends nothing; with Reset it sends
  `reset` for the current activation, and binds the connection to the activation the reset
  brings.
- When a link ends and another starts, the phone announces its card again (a card still
  settling, once it is told). With the same number, the connections bound to it go on; with
  another, they give `SCARD_W_REMOVED_CARD`. While no link is up, their calls give
  `SCARD_E_READER_UNAVAILABLE`.

### 8.3 The ATR

**An ISO-DEP card.** The phone builds the ATR as PC/SC lays it out for a contactless card that
takes APDUs (part 3, §3.1.3.2.3.1):

| Byte | Value | Meaning |
|---|---|---|
| TS | `3B` | Direct convention |
| T0 | `8n` | TD1 follows; n historical bytes, n ≤ 15 |
| TD1 | `80` | TD2 follows; T=0 |
| TD2 | `01` | Nothing follows; T=1 |
| T1 to Tn | | The historical bytes |
| TCK | | The exclusive-or of the bytes from T0 to the last historical byte |

- **Type A**: the historical bytes of the card's answer to select (ATS), as
  `IsoDep.getHistoricalBytes()` gives them. If there are more than 15, the ATR takes the first
  15, ApduStudio's choice where part 3 is silent; GET DATA still gives them all (§8.4).
  Historical bytes `41 50 44 55` give `3B 84 80 01 41 50 44 55 05`.
- **Type B**: 8 bytes: the 4 bytes of application data of the card's answer to request (ATQB),
  the first 3 bytes of its protocol information, then a byte whose high nibble is the MBLI that
  the card gave in its answer to ATTRIB, and whose low nibble is reserved, 0. Android gives
  neither the answer to ATTRIB's MBLI nor a way to read it, so this byte is `00`. Application
  data `A1 23 45 67` and protocol information `00 81 71` give
  `3B 88 80 01 A1 23 45 67 00 81 71 00 59`.

**A storage card.** The phone builds the ATR that part 3 lays out for one (§3.1.3.2.3.2, table
3-6), 20 bytes: `3B 8F 80 01`, then 15 historical bytes, then TCK as above. The historical bytes
are `80 4F 0C`, PC/SC's RID `A0 00 00 03 06`, SS, NN NN, and `00 00 00 00`. SS is the standard and
NN NN the card's name, by the tables of the supplement [PCSC3N]:

| The class that serves the card | SS | NN NN |
|---|---|---|
| `MifareClassic` | `03`, ISO/IEC 14443-3 type A | When `getType()` is `TYPE_CLASSIC`, by `getSize()`: `00 26` for 320 bytes, `00 01` for 1,024, `00 02` for 4,096. Otherwise `00 00` |
| `MifareUltralight` | `03` | By `getType()`: `00 03` Ultralight, `00 3A` Ultralight C, `00 00` otherwise |
| `NfcA` | `03` | `00 00`, no name given |
| `NfcB` | `07`, ISO/IEC 14443-3 type B | `00 00` |
| `NfcF` | `11`, FeliCa | `00 3B`, FeliCa |
| `NfcV` | `0B`, ISO/IEC 15693-3 | `00 00` |

The name is Android's classification: the phone sends the card nothing to learn it. An NFC-V card
gives `3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63`.

The PC MUST take the ATR as the phone gives it, builds none of its own for a phone, and decodes
it as one from any PC/SC reader. The other fields of `card` (UID, technology, historical bytes,
ATQA and SAK or ATQB's fields, `hi_layer_response`, `storage_classes`, and an NFC-F or NFC-V
card's own fields) are for showing and logs. The vectors `atr` give cases.

### 8.4 Class FF: the reader's own commands

A command whose class byte is `FF` is for the reader, as with any PC/SC reader: ISO/IEC 7816-4
leaves that value out of the classes a card command may have. The phone MUST answer every such
command itself, and never send it to a card as it came. ApduStudio makes none of them up: they
come from the person's commands, scripts and libraries, as they would for a PC/SC reader. Each
choice below follows part 3 and its supplements; where they are silent, the choice is the
phone's, and said.

- **An ISO-DEP card** has one of them, GET DATA; any other instruction gets `6A 81`, function not
  supported. None reaches the card, and `us` is 0.
- **A storage card** has GET DATA and the commands of §8.5.

**GET DATA** (`FF CA`; part 3, §3.2.2.1.3) is the same for both. The phone checks, in this order:

1. A command that isn't 5 bytes, with no data and a short Le: `67 00`, wrong length.
2. P2 other than `00`, or P1 not in the table: `6B 00`, wrong P1-P2.
3. The data, by P1. A fact that the card's kind doesn't have, or that Android didn't give, and an
   empty UID: `6A 81`.

   | P1 | The data | For |
   |---|---|---|
   | `00` | `uid`: the UID, the PUPI or the IDm, in the order the card sent it | Every card |
   | `01` | `historical`: the historical bytes of the ATS, all of them | An ISO-DEP card of type A |
   | `F0` | `atqa` | Type A |
   | `F1` | `sak` | Type A |
   | `F2` | `application_data` | Type B |
   | `F3` | `protocol_info` | Type B |
   | `F4` | `pmm` | NFC-F |
   | `F5` | `system_code` | NFC-F |
   | `F6` | `dsfid` | NFC-V |
   | `F7` | `response_flags` | NFC-V |
   | `F8` | `hi_layer_response` | An ISO-DEP card of type B |

   Part 3 defines `00` and `01`. `F0` to `F8` are ApduStudio's own: they give what the `card`
   message says (§6.1), so that a script can use it.
4. Le `00` or equal to the data's length: the data, then `90 00`. Le longer: the data, then
   `62 82`, end of data before Le bytes, with no padding, as part 3's table says. Le shorter:
   `6C xx` alone, where xx is the data's length, with no data: ISO/IEC 7816-4's `6C xx` asks
   for the command again with that Le, which ApduStudio does by itself (§9.1).

For an ISO-DEP card of type A whose UID is `08 A1 23 45` and historical bytes `41 50 44 55`:

| Command | Answer |
|---|---|
| `FF CA 00 00 00` | `08 A1 23 45 90 00` |
| `FF CA 00 00 08` | `08 A1 23 45 62 82` |
| `FF CA 00 00 02` | `6C 04` |
| `FF CA 01 00 00` | `41 50 44 55 90 00` |
| `FF CA F1 00 00` | `20 90 00` |
| `FF CA F4 00 00` | `6A 81` |
| `FF CA 02 00 00` | `6B 00` |
| `FF CA 00 00` | `67 00` |
| `FF B0 00 00 10`, `FF D6 00 00 04 01 02 03 04`, `FF 82 ...`, `FF 86 ...`, `FF 00 00 00 00` | `6A 81` |

A type B card answers `FF CA 01 00 00` with `6A 81`. The transcript `get-data` and the vectors
`get_data` give more.

### 8.5 Storage cards: part 3's commands

The phone answers every command for a storage card itself, calling the class that serves the card
(§8.2) when the command needs it. It checks, in this order:

1. A class other than `FF`: `68 00`, class not supported (part 3, table 3-7): the card takes no
   APDU.
2. An instruction that the table below doesn't give for the class: `6A 81`.
3. The command's form, then P1-P2, then the rest, in the order each command gives. `FF C2` alone
   has P1-P2 before its form: they say which command it is (§8.7).

| Command | `MifareClassic` | `MifareUltralight` | `NfcV` | `NfcA`, `NfcB`, `NfcF` |
|---|---|---|---|---|
| GET DATA (`FF CA`) | §8.4 | §8.4 | §8.4 | §8.4 |
| READ BINARY (`FF B0`) | A block | Pages | Blocks (§8.6) | `6A 81` |
| UPDATE BINARY (`FF D6`) | A block | A page | A block (§8.6) | `6A 81` |
| LOAD KEYS (`FF 82`) | Yes | Yes | Yes | Yes |
| GENERAL AUTHENTICATE (`FF 86`) | A sector | `6A 81` | `6A 81` | `6A 81` |
| `FF C2 00 00`, MANAGE SESSION | §8.7 | §8.7 | §8.7 | §8.7 |
| `FF C2 00 01`, TRANSPARENT EXCHANGE | `6A 81` | §8.7 | §8.7 | §8.7 |

**When a call fails.** With the card still there, Android says neither that the card refused nor
that the frame was lost: the phone answers `6F 00`, no precise diagnosis, with no data, and the
card stays activated. After a write, `6F 00` leaves it unknown whether the card wrote: read it
back. With the card gone, the outcome is `lost` (§9.3).

**READ BINARY**, `FF B0 P1 P2 Le` (part 3, §3.2.2.1.8). P1-P2 is the number of a page or a block,
not a byte's address. The form is a short Le or an extended one of 256 at most: any other, `67 00`.
The limit of 256 bytes is ApduStudio's: at a few milliseconds a frame, more would keep the card
and the person waiting with nothing to show; a script reads on from there.

- `MifareUltralight`: Le bytes from page P1-P2 on, by as many calls of `readPages` as needed, each
  giving 4 pages, 16 bytes; what comes beyond Le is left out. Le `00`: 16 bytes, one call. Part
  3's "until the end" would need the memory's size, which this class doesn't give. Pages go from 0
  to 255: a first page beyond gives `6A 82`, and a read that goes past the last one gives what was
  read and `62 82`. Within them, the card decides what a page beyond its memory gives: many start
  again from page 0.
- `MifareClassic`: block P1-P2, 16 bytes, by `readBlock`. In this order: a block above 255, the
  most Android takes, `6A 82`; a block whose sector isn't the one authenticated, `69 82`, with no
  call; Le above 16, `6C 10`. Then Le `00` or 16: the block; Le from 1 to 15: its first Le bytes.
  `getBlockCount` bounds nothing: Android guesses it, and some cards have more blocks than it says.

**UPDATE BINARY**, `FF D6 P1 P2 Lc data` (part 3, §3.2.2.1.9), short Lc and no Le; any other form,
`67 00`.

- `MifareUltralight`: page P1-P2, 4 bytes, by `writePage`. In this order: a page above 255,
  `6A 82`; another length, `67 00`.
- `MifareClassic`: block P1-P2, 16 bytes, by `writeBlock`. In this order: a block above 255,
  `6A 82`; a block whose sector isn't the one authenticated, `69 82`; another length, `67 00`; none
  of them with a call.

**LOAD KEYS**, `FF 82 P1 P2 Lc key` (part 3, §3.2.2.1.4), keeps a key in the phone's memory, with
no call. The checks: a form other than a short Lc and its data, `67 00`; P1's bit 7, a reader key,
`69 83`; bit 6, a key sent encrypted, `69 85`; bit 5, non-volatile memory, `69 87`; bit 4, `6B 00`
(the low four bits don't count, as part 3 says); P2, the key's number, above `0F`, `69 88`; a key
of other than 6 bytes, `69 89`. Then `90 00`. A key replaces the one of the same number. The keys
last as long as the link: the phone drops them when it ends, and MUST NOT write them to its
storage or its log. They serve any card of the link. A LOAD KEYS shows on the phone's screen like
any command, key included, and stays among its exchanges as long as they do (§12): as the PIN of a
VERIFY does, and as in ApduStudio's window: with a real card's keys, mind who sees the screen.

**GENERAL AUTHENTICATE**, `FF 86 00 00 05 01 MSB LSB type number` (part 3, §3.2.2.1.6), for
`MifareClassic`. The checks: a form other than these 10 bytes, `67 00`; P1-P2 other than `00 00`,
`6B 00`; a version byte other than `01`, `6A 80`; a key type other than `60` (key A) and `61` (key
B), the values part 3 gives, `69 86`; a block above 255, `65 81`; a key number above `0F`,
`69 88`; no key loaded under that number, `69 84`. Then the phone calls
`authenticateSectorWithKeyA` or
`authenticateSectorWithKeyB` for the block's sector (`blockToSector`): `90 00` when Android says
yes, `69 82` when it says no, for a sector the card doesn't have too. The card keeps one sector
authenticated at a time: the phone remembers the last one that succeeded, and forgets it when an
authentication or any call fails, when its own check that the card is there runs again (§8.2), as
the check may start the card anew, when the activation ends, and when the link ends, with the keys:
on the next link, reading a block of it gives `69 82`.

**The measure.** `us` is the sum of the calls that reached the card, 0 when there was none.

### 8.6 NFC-V: an ISO/IEC 15693 card's blocks

Android has no class for an NFC-V card's memory, but ISO/IEC 15693-3 gives every maker's cards the
same commands for it. The phone builds them, and sends them by `NfcV.transceive`, which adds the
CRC. A frame is the flags `22` (the high data rate; the card addressed by its UID, so that no
other answers), the command, the UID as `uid` gives it, then the parameters:

| Command | Frame |
|---|---|
| Read Single Block, blocks 0 to 255 | `22 20`, the UID, the block |
| The same, from block 256 on | `22 30`, the UID, the block in 2 bytes, least significant first |
| Write Single Block, blocks 0 to 255 | `22 21`, the UID, the block, the data |
| The same, from block 256 on | `22 31`, the UID, the block in 2 bytes, least significant first, the data |
| Get System Information | `22 2B`, the UID |

An answer begins with its flags. Bit 0 set says an error, whose code is the next byte; clear, the
data follow. An answer that is neither (empty, an error without its code, a read without data)
counts as a call that failed (§8.5).

- **READ BINARY**: Le bytes from block P1-P2 on, one frame per block, as many as needed; what comes
  beyond Le is left out, and the size of a block is what the card gives. Le `00`: to the end of the
  memory, 256 bytes at most.
- **The end of the memory** is what the card says, never what its silence might mean. When a block
  gives error `10`, the card doesn't have it. When it gives another error, or the call fails, the
  phone asks once for the number of blocks (Get System Information, when bit 2 of its information
  flags says that the memory's size is there), and the memory ends before that number. A number
  that denies a block this command has just read counts as none. At the end:
  no byte read, `6A 82`; Le `00`, the bytes read and `90 00`; another Le, the bytes read and
  `62 82`.
- **Otherwise** the read fails with the status word of the block's error, and no data: a memory
  read in part never passes for a whole one.

  | The card's error | Status word |
  |---|---|
  | `01`, the command isn't supported | `6A 81` |
  | `10`, the block doesn't exist | `6A 82` |
  | `12`, the block is locked | `69 86` |
  | `13`, the block wasn't programmed | `65 81` |
  | `15`, the block is protected in read | `69 82` |
  | Any other, or a call that failed | `6F 00` |

- **UPDATE BINARY**: block P1-P2, as many bytes as a block has. When the phone hasn't read a block
  of this card since its activation, it reads the one to write first, to learn that size; if that
  read doesn't give the block, the command answers as a READ BINARY of that block would, and
  nothing is written.
  Data of another length: `67 00`, and nothing is written. Then one frame, and `90 00`, or the
  status word of the card's error.
- **A write without an answer** may have been done (`6F 00`). Some cards answer a write only when
  asked in a way that Android doesn't offer: read the block back.

Reading 8 bytes from block 0 of a card whose blocks have 4:

```text
command   FF B0 00 00 08
frames    22 20 (UID) 00  ->  00 41 50 44 55
          22 20 (UID) 01  ->  00 01 02 03 04
answer    41 50 44 55 01 02 03 04 90 00
```

### 8.7 The transparent exchange

PC/SC's supplement for contactless cards [PCSC3C] has the reader carry a frame that the
application built, and the card's answer, as they are. This is how a script talks to a card whose
commands part 3 doesn't cover: an NFC-F card, or an NFC-V card beyond its blocks. The phone reads
nothing in the frame.

`FF C2 P1 P2 Lc data`, with or without Le, short or extended; Le isn't judged, and the answer comes
whole. The checks, in this order: P1 other than `00`, or P2 above `03`, `6B 00`; P2 `02` (switch
protocol) or `03` (increment and decrement, amendment 1 [PCSC3A]), or P2 `01` for `MifareClassic`,
`6A 81`; no data, or another form, `67 00`.

The data are BER-TLV data objects, a length in any of BER's definite forms, a longer one than
needed included, with nothing between them: a `00` or `FF` where a tag should be isn't an object.
The phone reads them all before it does anything. Its answer is the generic error status,
`C0 03 nn SW1 SW2`, then what the command gives, then `90 00`. With no error, nn is `00` and the
status word `90 00`. When an object is refused, nn is its number, from `01`, and nothing is sent to
the card. The first one refused is told. An object that isn't listed, or is given twice: `6A 81`; a
wrong length: `67 00`. Data that aren't such objects, or lack the one the command needs: nn `00`,
`6A 80`.

**MANAGE SESSION** (P2 `00`) takes the start and the end of a session (`81 00`, `82 00`), and the
version (`80 03` and 3 bytes), which gives `80 03 01 00 00`: version 1.0 of the supplement. At least
one object is needed. During a session the phone leaves out its own check that the card is there
(§8.2), as the supplement has the reader stop what it does by itself; an exchange needs no session.
A session ends with the activation and with the link too.

**TRANSPARENT EXCHANGE** (P2 `01`) takes:

| Object | Value | On the phone |
|---|---|---|
| `95`, needed | The frame, 1 to `max_frame` bytes; another length, `67 00` | Sent by `transceive` of the class that serves the card, as it came |
| `5F 46` | 4 bytes, a time in microseconds, least significant byte first | The time allowed for the answer: below |
| `90` | 2 bytes, `00 00`: Android adds and checks the CRC and the parity. Another value, `6A 81` | Nothing |
| `91`, `92` | 1 byte, `00`: whole bytes only. Another value, `6A 81` | Nothing |

What the frame and the answer hold is what Android's class takes and gives:

| Class | The frame | The answer |
|---|---|---|
| `NfcA`, `MifareUltralight`, `NfcB` | The command, whole bytes, without its CRC | Without its CRC |
| `NfcF` | From the length byte on, which counts itself; no preamble, sync code or CRC | The same |
| `NfcV` | From the flags byte on, without the CRC | The same |

- **The card answers**: `C0 03 00 90 00`, `97` with the answer, `90 00`. The length of `97` is
  BER's: one byte up to 127, `81 xx` to 255, `82 xx xx` beyond.
- **The call fails with the card still there**: `C0 03 nn 64 01 90 00`, no answer from the card, nn
  being the number of `95`, as in the supplement's own example. With the card gone, `lost`.
- **Time.** Without a timer, the class's own limit holds. A timer longer than it raises it, where
  the class has `setTimeout`; a shorter one changes nothing, as Android's limit counts the phone's
  own work too, which a time computed for the card alone doesn't. `NfcB` and `NfcV` keep Android's
  limit whatever the timer says. So a script written for a PC/SC reader, whose timer is needed
  there, goes through a phone as it is. The command's NFC timeout bounds the whole (§9.3).
- **Not for `MifareClassic`**: `6A 81`. After an authentication, the frames are the NFC
  controller's business.

A frame `02 20 00` (ISO/IEC 15693-3's Read Single Block, block 0) to an NFC-V card that answers
`00 41 50 44 55`, with a timer of 20 ms:

```text
command   FF C2 00 01 0C 5F 46 04 20 4E 00 00 95 03 02 20 00 00
answer    C0 03 00 90 00 97 05 00 41 50 44 55 90 00
```

## 9. Commands

### 9.1 A command and its response

- ApduStudio sends `command` with the activation its connection is bound to. When that activation
  is the current one and the reader is ready, the phone: refuses a command too long (§9.2);
  answers a class FF command itself (§8.4), and any command for a storage card (§8.5), calling
  Android's class for the card when the command needs it; for any other, sets the NFC timeout
  (§9.3) and calls `IsoDep.transceive`; and answers `response`. It makes each call off its
  interface's thread, and measures it.
- Otherwise it sends nothing to the card. It answers `no_card` when no activation told is
  current: no card is activated, or the card is still settling (§8.2), which the PC can't name
  yet. It answers `stale` when another activation, told, is current. Such a command crossed the
  phone's `card` messages on the wire.
- The phone sends a command to an ISO-DEP card as it came, whatever its content. It decodes none,
  and never sends one of its own: no GET RESPONSE, no SELECT. ApduStudio follows the
  status words `61 xx` and `6C xx` itself when its follow-up setting is on (off by default), as
  with any reader: one call may then send two commands or more, each a request of its own (the
  transcript `get-response`).
- **Reading.** ApduStudio sets `reading` (§6.2) from the same decision of its guard as
  `show.reads` (§9.5): never true where `show.reads` is false. What the phone does with a
  command hangs on `reading` alone, which may shorten its NFC timeout after a failure (§9.3),
  never on `show`, which is only for its screen.
- **One at a time.** The phone has one command in flight at most (§5.3). On the PC, two
  connections to one phone reader take turns: a call waits while another connection's request
  awaits its response, as calls to one PC/SC reader do.
- After a command's `ok` response, ApduStudio sends `meaning`; the phone shows it beside the
  bytes, and ignores a `meaning` whose `id` it doesn't know.

### 9.2 Lengths

Both ends read a command's form as ISO/IEC 7816-4 lays out its cases. With n the command's
length and B5 its fifth byte:

| The command | Case | Nc, the data's length | Ne, the answer's length expected |
|---|---|---|---|
| n = 4 | 1 | 0 | 0 |
| n = 5 | 2, short | 0 | B5, `00` meaning 256 |
| B5 ≠ `00`, n = 5 + B5 | 3, short | B5 | 0 |
| B5 ≠ `00`, n = 6 + B5 | 4, short | B5 | The last byte, `00` meaning 256 |
| B5 = `00`, n = 7 | 2, extended | 0 | Bytes 6 and 7, `00 00` meaning 65,536 |
| B5 = `00`, L = bytes 6 and 7 ≠ 0, n = 7 + L | 3, extended | L | 0 |
| B5 = `00`, L ≠ 0, n = 9 + L | 4, extended | L | The last two bytes, `00 00` meaning 65,536 |
| Anything else | None: sent as it is | | Taken as 256 |

The extended cases are a command's extended form. The vectors `apdu` give cases.

- **Too long.** A command is too long for an activation when it has more bytes than its
  `max_command`, or when it is in extended form and `extended` is false. The PC MUST NOT send
  one: it fails the call with `SCARD_E_INVALID_PARAMETER`, with both figures: "This command has
  300 bytes; the phone sends 261 at most." or "This command uses extended length, which this
  phone doesn't send.", and for a storage card, "This command has 300 bytes; the phone takes 283
  at most for this card." The phone MUST check as well, and answer `too_long` without sending it.
- **Shorter limits.** Below the phone's figure, the card may set a lower limit, and for the
  longest commands the phone too. In the study, one type A card failed every command of 62 bytes
  or more on all three phones, and a command of 32,777 bytes to a type B card went through on
  one phone and was lost on the two others. Neither end can know such a limit in advance.
  ApduStudio sends, and when a command fails (`lost`, `failed`, `timeout`) it SHOULD say the
  longest command that went through with this card (the same UID) on this phone during the
  link: "The card was lost during a 70-byte command; commands of up to 60 bytes went through
  with this card on this phone."
- **The answer** comes as the card gave it. ApduStudio applies its own limit to it, as with any
  reader: `SCARD_E_INSUFFICIENT_BUFFER` for an answer longer than the buffer kept for it.

### 9.3 Time limits

- **`timeout`** is how long the card may take, in ms, which ApduStudio chooses for each command:
  10,000 by default, a setting in the window; `run --timeout` or an agent's time limit when
  shorter. Neither end's `hello` gives a default: each command carries its own.
- **The NFC timeout.** Android's timeout bounds the whole command, not each frame (study). So
  before each command the phone MUST call `IsoDep.setTimeout` with the NFC timeout (or W, after
  a failure, below): `timeout` plus ⌈(n + Ne + 2) / 4⌉ ms, where n is the command's length and
  Ne as in §9.2. This allows for a transfer at 4 KB/s, less than half the 9 KB/s measured. A
  12-byte SELECT with Le `00` and a `timeout` of 5,000 gives 5,068 ms. Both ends compute it the
  same way; the vectors `nfc_timeout` give cases.
- **A time out or a loss.** Android reports a card that doesn't answer in time as lost, up to
  about 0.1 s after the NFC timeout. So a `TagLostException` or an `IOException` that comes at
  least the NFC timeout less 10 ms after the call began is `timeout`. One that comes earlier is
  `lost` if the card is gone, and `failed` if it is still there, which the phone checks at once.
  A `SecurityException` (a tag object out of date) is `stale`. An `IllegalStateException` says
  the tag object isn't connected, so nothing went to the card: after the phone's own `close()`
  it is `interrupted` (§9.4); otherwise it is `lost` if the card is gone, and if the card is
  still there, the phone connects to it again, announces a new activation (`card` `in`, cause
  `reset`) and answers `failed`. The vectors `classify` give cases.
- **A storage card's command** may take several calls to Android's class, or none (§8.5). Its NFC
  timeout, computed as above, bounds them all together, and the card's presence alone decides how a
  failure ends, where an ISO-DEP command's is judged by the time it took:
  - each call keeps the class's own limit, which the phone reads (`getTimeout`) as it connects,
    before it sets any; a timer object may raise it (§8.7). The phone sets it (`setTimeout`)
    before a call when it has to change, and never beyond what is left of the NFC timeout. `NfcB`
    and `NfcV` have neither method: Android's own limit holds;
  - a call that throws `TagLostException` or another `IOException` with the card still there
    doesn't fail the command: the phone answers `ok` with a status word that says so (§8.5), and
    the card stays activated. With the card gone, it is `lost`. When the exception came at least
    the NFC timeout less 10 ms after the first call began, a card that seems gone may only have
    kept silent: the phone also turns reader mode off and on once, after its `card` `out`, as
    after a time out below. It does so too when its check of the card doesn't return within 1 s,
    which counts as a card gone: `lost`;
  - between two calls, once the NFC timeout has passed, the phone makes no other, and answers
    `6F 00`, with no data: the card is still there;
  - so a storage card's command never ends as `timeout`, nor as `failed` but after an
    `IllegalStateException`;
  - `reading` changes nothing: there is no `failed` to bound a command after.
- **After a time out** the phone sends `card` `out`, then turns reader mode off and on once to
  find the card again: one phone measured found it by itself, one only that way, one not at all
  until NFC was turned off and on.
- **After a failure.** A command that fails with the card still there (`failed`) is often the
  sign of a card being lifted: it may still pass the phone's check, then carry no whole command,
  so that the next command waits its whole NFC timeout (10 s, measured on a Pixel 6). So for
  2 s after a `failed` on an activation, counted again from each further one:
  - the phone MAY check that the card is there before each command for that activation. If it
    isn't there, the check fails, or the check doesn't return within 1 s, the phone sends `card`
    `out` and answers `no_card` without sending the command; after a check that didn't return,
    it turns reader mode off and on, as after a time out;
  - it MAY bound the NFC timeout of a command sent with `reading` (§6.2) to W, the NFC timeout
    computed with `min(timeout, 1500)` in place of `timeout`: 1.5 s, and the same allowance for
    the transfer. A 5-byte GET DATA with Le `00` and a `timeout` of 10,000 gives 1,566 ms in
    place of 10,066. The vectors `nfc_timeout` with `bounded` give cases;
  - it MUST NOT bound any other command. Past W the phone turns reader mode off and on, and a
    command that writes, cut off midway, may leave the card's data half written.

  A bounded command is like any other, with W as its NFC timeout: the phone calls
  `IsoDep.setTimeout` with W, and the classification of a failure, the phone's own deadline and
  what follows a time out take W. It never sends the command again. When it times out, its
  `timeout` response carries `nfc_timeout`, W, if W is less than the NFC timeout both ends
  compute, that is when `timeout` exceeds 1,500; a response with any other outcome carries none,
  the bounded command's `ok` included. ApduStudio's deadline stays that NFC timeout plus
  5,000 ms (below). The PC uses `nfc_timeout` only in its words for a `timeout` (§10.1), and
  only when it is less than the NFC timeout it computed: it ignores one equal or greater, and
  one on another outcome, a field that doesn't apply to the message's case (§5.1), whatever its
  value; neither is a protocol error.
- **The phone's own deadline.** The phone MUST NOT call the NFC service from its interface's
  thread, and keeps a deadline on each call to it: 5 s for turning reader mode on or off, the NFC
  timeout plus 2,000 ms for `transceive` (for a storage card's command, for all its calls
  together), each counted from when the call to the NFC service starts, not from when the phone
  queued it, so that a call waiting behind a long command doesn't use up its time. When a deadline passes, the phone sends `card` `out`, `reader` `nfc_stuck`,
  then the response `nfc_stuck`.
- **ApduStudio's deadline.** If no response comes within the NFC timeout plus 5,000 ms of the
  command, or 15,000 ms of a `reset`, the PC fails the call with `SCARD_E_TIMEOUT`, sends
  `error` `no_response` and closes the link: the phone links again, from a clean state. So no
  response comes late: the link that would carry it has ended, and the next one starts with no
  request (§11.2).

### 9.4 Stop during a command

- When ApduStudio stops waiting for a command (the window's Stop or Esc, an agent's cancel or
  time limit, `run --timeout`), the PC sends `cancel` with the command's `id`, and waits for its
  response as before, within the same deadline.
- If the command hasn't reached the NFC service, the phone drops it and answers `cancelled`:
  nothing went to the card.
- If it is in a call to the card's class (`IsoDep.transceive`, or a storage card's calls, §8.5),
  the phone calls the class's `close()` from another thread, which ends the call (Android
  documents it), makes no other, then connects to the card again. The card may have
  received the command, and may have lost its selected application: phones differ (study). Once
  the phone has called `close()`, the activation has ended, whatever `transceive` then gives:
  the phone sends `card` `in` with a new number and cause `reset` (or `card` `out` if the card
  doesn't connect again), then its response: `interrupted` if the call ended without an answer;
  `ok` with the answer if the card answered as the phone closed it (the transcript
  `cancel-after-answer`).
- **A storage card's command of several calls** (§8.5) that is stopped before its last one answers
  `interrupted`, and drops what it had read, even if the card answered the call that `close()`
  ended: a part of a memory never passes for the whole. It answers `ok` only when that answer needs
  no further call (the transcript `storage-cancel-part`). Stopped between a write's reading of its
  block and the write itself, it has written nothing.
- The phone answers a `cancel` within 1 s. A `cancel` whose `id` awaits no response, because the
  response crossed it, is ignored; ApduStudio takes that response as the command's.
- ApduStudio fails the call with `SCARD_E_CANCELLED`, with words that say whether the card may
  have received the command (§10.1); after an `ok` that came with a new activation, it returns
  the answer. Either way, its connections then give `SCARD_W_RESET_CARD` until they reconnect
  (§8.2), so that the next command doesn't reach a card whose state changed unseen.
- A `reset` can't be cancelled: it ends within 10 s (§10.2).

### 9.5 The words for the phone's screen

`show`, in each `command`, carries what ApduStudio's window shows of the command. With the
command's `timeout` (its deadline) and the `meaning` that follows its answer, these are the
words the study gives the phone's screen for each command:

| Field | Type | Content |
|---|---|---|
| `name` | Text | ApduStudio's name for it: "SELECT", "PC/SC GET DATA"; empty when it has none |
| `reads` | Boolean | True when ApduStudio's guard counts it as a reading command |
| `from` | Word | `person`: typed in the window or in a terminal. `script`: a script run in the window or by `apdustudio-cli`. `agent`: an MCP client |
| `approved` | Boolean | True for an agent's command that isn't a reading command, which the person approved in the window |
| `exchange` | Integer | The call's number: the one ApduStudio's window gives the call's first command, in its transcript and in the MCP `exchanges` tool, and shows beside it. The commands of one call share it (GET RESPONSE after `61 xx`, the command again after `6C xx`), even where the window lists a GET RESPONSE as an entry of its own. It may be 0, and it may skip numbers: the window numbers its notes too. In `apdustudio-cli` without a window, the number its own `exchanges` tool gives the call, or in a run a count from 1. It doesn't restart with a link, as `id` does |

A command that doesn't read says what it does by its name ("VERIFY", "UPDATE BINARY"). The link's
round trip is the phone's to measure: from its `response` to the `meaning` that follows (§5.3).

The phone MAY show any of these words, beside the command's bytes, which it always shows; it
needs none of them to send the command. It MUST NOT act on them: they change nothing in what
goes to the card. They describe approvals made in the window; the phone approves nothing.
A phone that shows `exchange` shows the number as it comes: the person finds the call in the
window by it. A GET RESPONSE shows its call's number, not the one the window may give its own
entry.

### 9.6 Outcomes

| `outcome` | Request | What happened | Reached the card | The card after |
|---|---|---|---|---|
| `ok` | Command | The card answered; or the phone answered itself: class FF, or any command for a storage card, whose status word then says what came of it (§8.5) | Yes, or as the status word says; no when `us` is 0 | Unchanged; after a cancel that closed the connection, `card` `in` of cause `reset`, or `out`, sent before (§9.4) |
| `ok` | Reset | The card was activated again | | `card` `in`, cause `reset`, sent before |
| `lost` | Command | The card left during the command | Maybe | `card` `out`, sent before |
| `timeout` | Command | An ISO-DEP card didn't answer within the NFC timeout, or W after a failure (`nfc_timeout`, §9.3) | Maybe | `card` `out` before; found again later perhaps |
| `failed` | Command | The command failed with the card still there (a storage card: after an `IllegalStateException` only, §9.3) | Maybe | Unchanged; after an `IllegalStateException`, `card` `in` of cause `reset`, sent before (§9.3) |
| `stale` | Command, reset | Since the activation the request names, another was told and is current: the card left and came back, or the phone found it again (§8.2) | No | A new activation, announced |
| `no_card` | Command, reset | The activation the request names ended, and none told since is current: no card is activated, or the next card is still settling, found again in place or not (§8.2) | No | `card` `out`, sent before; a card settling is told once it has settled |
| `too_long` | Command | Too long for this phone and card (§9.2) | No | Unchanged |
| `cancelled` | Command | Stopped before it reached the NFC service | No | Unchanged |
| `interrupted` | Command | Stopped during `transceive` | Maybe | `card` `in` of cause `reset`, or `out`, sent before; on the phone's Stop, neither: the link ends right after (§11.2) |
| `nfc_stuck` | Command, reset | A call to the NFC service didn't return in time | Maybe | `card` `out` and `reader` `nfc_stuck`, sent before |

## 10. Errors, and the end of a connection to the card

### 10.1 Errors as PC/SC names them

ApduStudio gives the errors of a phone reader the codes a PC/SC service would give, with words
that say what happened and what to do. The texts below are what ApduStudio says; the codes and
their cases are normative. A figure in them is the command's own: "10 s" is its `timeout`, 10 s
by default (§9.3), and "1.57 s" the `nfc_timeout` of its response. Seconds with two decimals are
rounded half up from the whole milliseconds, the hundredths being (ms + 5) / 10 in whole
numbers: 1,500 ms gives "1.50 s", 1,565 ms "1.57 s", 1,564 ms "1.56 s". A language's formatting
of a fraction may round 1.565 down, held as a binary number just below it: the ends compute the
hundredths in whole numbers.

| Case | Code | What ApduStudio says |
|---|---|---|
| `lost` | `SCARD_W_REMOVED_CARD` | "The phone lost the card. Hold it still against the back of the phone, then Reconnect." |
| `timeout` | `SCARD_E_TIMEOUT` | "The card didn't answer within the 10 s allowed it, and the phone lost it; it is looking for it again. Reconnect once it is found." |
| `timeout` with `nfc_timeout` less than the NFC timeout (§9.3) | `SCARD_E_TIMEOUT` | "The card didn't answer within 1.57 s, which the phone shortened after a failed command, and was lost; the phone is looking for it again. Reconnect once it is found." |
| `failed` | `SCARD_E_COMM_DATA_LOST` | "The command failed on its way to or from the card; the phone still saw the card. If it moved, hold it still against the back of the phone." |
| `stale`; `no_card` to a command; a connection whose activation ended with `out` | `SCARD_W_REMOVED_CARD` | "The card left the phone (and may have come back): Reconnect." |
| A connection whose activation ended with a `reset` it didn't ask | `SCARD_W_RESET_CARD` | "The phone activated the card again: Reconnect." |
| `too_long`, or refused by the PC (§9.2) | `SCARD_E_INVALID_PARAMETER` | "This command has 300 bytes; the phone sends 261 at most." |
| `cancelled` | `SCARD_E_CANCELLED` | "Stopped before it reached the card." |
| `interrupted` | `SCARD_E_CANCELLED` | "Stopped while the card had it: whether the card received it isn't known. Reconnect to go on." |
| `nfc_stuck` | `SCARD_E_READER_UNAVAILABLE` | "The phone's NFC isn't answering: turn NFC off and on in the phone's settings." |
| No response by ApduStudio's deadline | `SCARD_E_TIMEOUT` | "The phone didn't answer in time; ApduStudio ended the link." |
| The link ended while a request awaited its response | `SCARD_E_READER_UNAVAILABLE` | "The link to the phone ended during this command: whether the card received it isn't known. ApduStudio didn't send it again." |
| Stop on the phone during a command | `SCARD_E_CANCELLED` | "The person at the phone stopped the link during this command." |
| A reader not linked, `away`, `nfc_off`, `nfc_stuck` | `SCARD_E_READER_UNAVAILABLE` | As §8.1 |
| No card | `SCARD_E_NO_SMARTCARD` | |
| `no_card` to a reset: the card wasn't found again | `SCARD_E_NO_SMARTCARD` | "The card wasn't found again after the reset: lay it back on the phone." |
| Unpower or Eject | `SCARD_E_CANT_DISPOSE` | "A phone can't cut a card's power: take the card away from the phone, then lay it back." |
| An escape command (`SCardControl`), refused at once, before any approval is asked | `SCARD_E_UNSUPPORTED_FEATURE` | "A phone reader takes no escape commands." |
| A reader attribute ApduStudio can't give | `SCARD_E_UNSUPPORTED_FEATURE` | |
| T=0 only asked for | `SCARD_E_PROTO_MISMATCH` | |
| An answer longer than the buffer kept for it | `SCARD_E_INSUFFICIENT_BUFFER` | |

`SCARD_E_CANCELLED` is ApduStudio's own: it never calls `SCardCancel`, so no PC/SC service gives
it. Through a PC/SC reader ApduStudio uses it for a command it stopped waiting for that the
reader hasn't answered; through a phone, the phone answers at once, so the reader is free again.
The vectors `outcome` give the code of each outcome.

### 10.2 Leave, Reset, Unpower

- **Leave** sends nothing: the phone keeps the card connected and its selected application.
- **Reset** (a Reconnect or a Disconnect with Reset) sends `reset`. The phone turns reader mode
  off and on, which made each phone measured activate the card again and drop its selected
  application, and waits up to 3 s for the card. It sends `card` `in` with a new number and cause
  `reset`, then the response `ok`; or `card` `out`, then `no_card`. It answers within 10 s.
  ApduStudio SHOULD say that the phone doesn't tell whether the card lost its power.
- **Unpower** and **Eject** fail with `SCARD_E_CANT_DISPOSE`, and send nothing over the link:
  no call open to an app cuts the field.

### 10.3 The link's own errors, in words

What each end tells the person of the link's errors, of the ways a link ends, of its reader
coming and going, and of a command that times out. As in §10.1, the texts are what the ends
say; the cases are normative. The transcripts check which case the phone tells the person of
(`phone.expect` `told`).

| Case | ApduStudio says | The phone says |
|---|---|---|
| Two devices presented one pairing's token, or another device sent the third wrong token while the question waited (`pairing_stopped`) | "Two devices tried to pair with this code. Pairing stopped: start again.", or for the wrong tokens as the next row | "Another device tried to pair at the same time: pairing stopped. Start again." |
| A wrong token (`wrong_code`); the third stops the pairing | At the third: "A device sent 3 wrong pairing codes: pairing stopped. Start again." | "This isn't the code ApduStudio shows now: scan the code on its screen." |
| No pairing open (`no_pairing`, or while pairing the PC's `access_denied`, read after the handshake, §3.4) | | "This pairing code was used already, or expired: 'Pair a phone...' shows a new one in ApduStudio's Phones dialog. If you didn't pair another phone with it, forget that phone there." |
| The person refused, or closed the pairing or opened another while the question waited (`refused`) | | "The person at the PC refused to pair this phone." |
| The phone stopped pairing (`bye` or `error` while the question waited) | "The phone stopped pairing." | |
| Nobody answered (`no_answer`) | "Nobody answered: pairing stopped." | "Nobody answered in ApduStudio's window within two minutes: scan a new code to ask again." |
| Forgotten on the other end (`bye` `forgotten`; at the next link, `not_paired`, or the PC's `access_denied` read after the handshake, §3.4) | "Pixel 6 forgot this PC: pair again to use it." | "DESKTOP-1 forgot this phone: pair again to use it." |
| The PC closed the link (`bye` `closing`: its phones turned off, or ApduStudio ends; §3.1) | When listening goes off: "Listening for phones is off: Pixel 6 was told, and its link ended." | "DESKTOP-1 closed the link: 'Listen for the paired phones' was turned off in ApduStudio's Phones dialog, or ApduStudio ended. This phone keeps trying, and links again once it listens." |
| The phone closed the link (`bye` `closing`: the app ends) | "Pixel 6 closed the link." | |
| The person stopped the link on the phone (`bye` `stopped`, §11.2) | "The person at Pixel 6 stopped the link." | |
| Nothing came from the phone for 12 s: the PC ends the link (`bye` `silent`, §11.1) | "The link to Pixel 6 ended: nothing came from the phone for 12 s." | |
| The link ended with no `bye`, a connection to the card open or not: its connection closed or was cut, as when the app leaves the phone's screen or the network drops (§11.2) | "The link to Pixel 6 ended: its connection closed, as when the app leaves the phone's screen or the network drops. Pixel 6 links again by itself while ApduStudio for Android is open on it." | Off the screen: "The link to DESKTOP-1 ended while this app was off the screen (some Android versions cut an app's network then).", adding once it has linked again "This phone linked again; the exchanges are kept." On the screen, it links again (§11.3) |
| The phone's reader goes while the link stays up, after the link's first `reader`, a connection open or not (§8.1): the app left the screen (`reader` `away`) | "Pixel 6's reader isn't there. The phone's app left the screen: bring it back to go on." | |
| The same: NFC turned off (`reader` `nfc_off`) | "Pixel 6's reader isn't there. The phone's NFC is off: turn it on in the phone's settings." | |
| The same: NFC not answering (`reader` `nfc_stuck`) | "Pixel 6's reader isn't there. The phone's NFC isn't answering: turn NFC off and on in the phone's settings." | |
| The reader is back on the same link (`reader` `ready` after another state) | "Pixel 6's reader is ready again." | |
| An `access_denied` during the handshake (§3.4) | | Nothing of a refusal: the phone keeps the PC and tries again, as when it didn't reach it (§11.3) |
| The PC's key isn't the one paired with | | As §4.3 |
| No version in common (`version`) | As §7 | As §7 |
| A command while another is in flight (`protocol`, from the phone) | "The phone ended the link: a command came while another was in flight." | "ApduStudio sent a command while another was in flight: the link ended." |
| Another protocol error | "The link to the phone ended: it sent something this ApduStudio doesn't read." | "The link to DESKTOP-1 ended: it sent something this app doesn't read." |
| A command got no answer (`timeout`, §9.3), its NFC timeout shortened after a failure (`nfc_timeout`) or not | As §10.1 | In its list: "NO ANSWER WITHIN 10.00 S", or shortened "NO ANSWER WITHIN 1.57 S, SHORTENED AFTER A FAILED COMMAND"; on its fault panel: "NO ANSWER IN TIME", then "IT HAD 10.00 S" and "MORE TIME? APDUSTUDIO › PHONES › TIME A CARD HAS FOR EACH COMMAND, OR THE RUN'S --TIMEOUT", or shortened "IT HAD 1.57 S, SHORTENED AFTER A FAILED COMMAND" and "LOOKING FOR IT AGAIN; APDUSTUDIO KNOWS IT LEFT"; with large fonts, the fault panel gives its lines one below the other, each under its name, and the time is "10.00 S" under "TIME IT HAD", or shortened "1.57 S, SHORTENED AFTER A FAILED COMMAND". The seconds, with two decimals rounded half up as §10.1 says, are the command's `timeout`, 10.00 s by default, or when shortened its `nfc_timeout`, 1.57 s, which includes the transfer's allowance (§9.3) |
| The link ended during a command: outcome unknown | As §10.1 | "LINK ENDED DURING A COMMAND", then "Whether the card received the last command isn't known." |
| Local network access refused | | As §3.1 |

ApduStudio tells each change of a phone's reader after the link's first `reader`; the same state
again tells nothing. The phone shows its reader's state on its own screen. When the reader goes,
or the link ends, with a `bye` or without, ApduStudio tells the card it last saw there removed,
as for a card taken out of a PC/SC reader, unless a connection to that card waits for the
phone, which has its own words. The card on the phone when its reader comes back, on this link
or the next, is told put in, unless a connection that waited goes on with it.

A call in flight when the link ends fails as §10.1 says, whatever ended it.

### 10.4 Where a phone reader differs from a PC/SC reader

None of these is an error; scripts, tests and comparisons with a PC/SC reader should expect
them:

- **GET DATA with an Le shorter than the data**: the same status word, `6C xx`, but a PC/SC
  reader may send the data's first bytes before it, where the phone sends none (§8.4). For the
  UID `08 A1 23 45`, `FF CA 00 00 02` gives `6C 04` from the phone, and may give `08 A1 6C 04`
  from a PC/SC reader, as one we tested did. With its follow-up setting on,
  ApduStudio sends `FF CA 00 00 04` after the phone's answer and returns the whole UID; it
  follows only an answer without data, so the reader's comes back as it is. With Le `00`,
  equal or longer, both answer alike.
- **`FF CA 01 00 00` on a type B card**: `6A 81` (§8.4). A PC/SC reader may answer otherwise:
  one we tested answered `6F 00`.
- **GET DATA with P1 `F0` to `F8`**: the card's facts, ApduStudio's own values (§8.4); a PC/SC
  reader answers them its own way, `6B 00` for one.
- **Other class FF commands to an ISO-DEP card**: `6A 81`, and none reaches the card (§8.4).
- **Class FF on a storage card**: part 3 leaves choices to each reader, and readers differ among
  themselves. The phone's are in §8.5 to §8.7: 16 bytes for a READ BINARY of a MIFARE Ultralight
  card with Le `00`, `6A 81` for what it doesn't carry out, `6F 00` or `64 01` when a call failed
  and Android doesn't say why; 256 bytes at most per READ BINARY, `67 00` for an extended Le that
  asks for more, where part 3 allows 65,536. A script that gives Le, up to 256, reads alike through
  both.
- **A card's short answers** (an acknowledgement of 4 bits, say) come through a transparent
  exchange as Android gives them, in a whole byte, with no `92`: Android doesn't say how many
  bits came.
- **A storage card's name** in its ATR is Android's guess of its type (§8.3); a PC/SC reader may
  read more of the card, and name it otherwise.
- **The ATR**: a type A card's takes 15 historical bytes at most; a type B card's last
  historical byte is `00`, Android not giving the MBLI (§8.3).
- **T=1 only**: asked for T=0 alone, `SCARD_E_PROTO_MISMATCH`.
- **Unpower and Eject**: `SCARD_E_CANT_DISPOSE`. Reset turns reader mode off and on, and doesn't
  tell whether the card lost its power (§10.2).
- **No escape commands**: `SCARD_E_UNSUPPORTED_FEATURE`.
- **Lengths**: the phone's and the card's limits, refused before sending with
  `SCARD_E_INVALID_PARAMETER`, and lower limits found only by failing (§9.2).
- **A time limit per command** (§9.3), which a PC/SC reader doesn't have; for a reading command
  just after a failed one, about 1.5 s.
- **The reader comes and goes** with the link: `SCARD_E_READER_UNAVAILABLE` while it isn't
  linked (§8.1).
- **Durations**: a command's time is the phone's measure (`us`), without the network, and 0 when
  nothing reached the card.

## 11. Keepalive, the end of a link, reconnecting

A link starts once the PC has sent its `hello` and the phone its first `reader` (§5.3).
ApduStudio then says where the phone reached it, by the kind of the PC's adapter and its address
(§3.1), and the reader's state: "Pixel 6 linked over Wi-Fi 192.168.1.20: its reader is ready.",
or with the words of §8.1 when the reader isn't ready. These words are informative.

### 11.1 Keepalive

- On a link, the PC sends `ping` whenever it has sent nothing for 5 s, and the phone answers
  `pong` at once, even during a command: its network work MUST NOT wait for its NFC calls. Only
  the PC pings, and only on a link: not while a pairing waits for the person. The PC ignores a
  `pong` it didn't ask for.
- Each end ends a link on which it has received nothing for 12 s: `bye` `silent`, then it
  closes.

### 11.2 The end of a link

- **Stop on the phone**, always in view, ends the link at once. If a command is in flight, the
  phone interrupts it (§9.4) and answers `interrupted` without waiting for the card, then sends
  `bye` `stopped` and closes. It announces no new activation before `interrupted`, unlike §9.4's
  `cancel`, which announces one: the link's end takes the reader, and the card with it, from
  the PC (§8.1). ApduStudio says "The person at Pixel 6 stopped the link." (§10.3). The phone
  links again only when the person asks.
- **The app leaving the screen** stops reader mode (Android allows it only in the foreground):
  the phone sends `card` `out` and `reader` `away`, if its network still lets it. Whether the
  link lasts depends on the Android version. Some versions cut an app's network as soon as it
  leaves the screen, or the screen goes off, and the link ends within seconds, as Android 17 did
  on the Pixel 6 we tested. Others keep it until they freeze or stop the app's process. Either
  way no `bye` comes: the PC sees the connection reset or closed, or nothing at all until 12 s
  have passed (§11.1), and takes it as any link that ends without one, telling the person as
  §10.3 says. The phone's reader goes (§8.1), and a call in flight fails as the next item says.
- **Coming back to the app** isn't a Stop: the phone links again by itself (§11.3). An automatic
  link to the same PC keeps the exchanges the phone shows (in memory, §12). After a Stop the
  phone never links again by itself.
- **A link that ends while a request awaits its response** fails the call with
  `SCARD_E_READER_UNAVAILABLE` (§10.1): whether the card received the command isn't known. The
  PC MUST NOT send it again on the next link; the person or the script decides. On the phone, a
  command in flight when the link ends goes to its end, and its result is dropped; the phone
  starts the next link once it has ended. The transcript `drop-during-command` plays it.

### 11.3 Reconnecting

- A phone has one link at a time to a PC, and links to one PC at a time. A new link from a phone
  that has one replaces it: the PC sends `bye` `replaced` on the old one. A request that awaited
  its response on the old link fails as in §11.2.
- The phone SHOULD link again by itself while in the foreground, when a link ends otherwise than
  by its own Stop, `bye` `forgotten`, `error` `not_paired` or `version`, the PC's refusal
  (`access_denied` read after the handshake, §3.4), or a PC that fails the phone's check. It
  waits 1 s, then twice as long after each failed try, up to 30 s; after `bye` `closing`, it
  starts at 5 s. An `access_denied` during the handshake is a failed try like any other.
- The transcripts `relink` and `replaced` play both ends of this.
- Between links, the PC keeps of a phone only what it keeps of a paired phone and the
  activations its connections are bound to (§8.2).

## 12. Security considerations

The study's [Security](studies/smartphone.md#security) section explains the choices; this one
says what the protocol relies on.

**The trust model.** A paired phone is a reader the person chose: it sees every command and
answer of the cards laid on it, and it can answer like any card, falsely too. A paired PC can
send any command to a card laid on the phone while they are linked; the phone approves nothing.
On the PC, ApduStudio's guard and the window's approval stand between an agent and the card, as
with any reader; a program the person runs (a script, `apdustudio-cli send`) sends what it is
told, as through any reader. The person decides all this when pairing, once for each phone and
PC, and the phone says so then (§4.2).

**What TLS and the pins give.** Each end knows the other by its key; nothing of a link can be
read, changed, replayed or played again on another connection; no older TLS can be forced. No
session is resumed, so every connection shows both keys, and the PC judges the phone's again at
its first message (§3.3).

**Threats, and the answers:**

| A device that... | Can | Because |
|---|---|---|
| Passes itself off as the PC (ARP spoofing, say), to send the card writes or wrong PINs past the window's approval | Nothing | It can't hold the PC's key, whose fingerprint the phone took from the QR code |
| Saw the QR code (over a shoulder, through a camera, in a screen share) and asks to pair first | Have the window ask about it, under any name | The window shows a value drawn from that device's key, not the one on the person's phone (§4.2); when the person's phone presents the token too, the pairing stops |
| Also knows the phone's fingerprint (a PC it paired with before, say) | Ask with a key whose comparison value matches the phone's | It must find one among about 2^64 keys after seeing the QR code, within the pairing's 120 s; and the pairing still stops when the phone presents the token |
| Saw a phone's comparison value at an earlier pairing | Nothing | Each pairing's token gives another value (§3.4) |
| Holds the PC's certificate, which isn't secret, and sends the phone `access_denied` during the handshake, to make it forget its PC | Nothing | The phone takes as the PC's refusal only an alert read after its handshake completed, the PC's key proven (§3.4) |
| Has its handshake resumed from an earlier session | Nothing | The PC resumes no session, and judges the phone again at its first message (§3.3) |
| Passes itself off as a paired phone | Nothing | It can't hold the phone's key, which the Keystore keeps |
| Is a paired phone, or speaks for one | Answer like a malicious card | Its bytes go through the decoders that read any card's bytes, tested with pseudo-random inputs, and so must the link's parser; its texts are cleaned before they reach a person, a log or an agent, and shown as plain text (§5.2); its error texts go to the log only; it can't send a command, approve one, or reach the PC's files |
| Guesses tokens | Nothing | One chance in 2^128 a try; three wrong tokens stop the pairing |
| Opens connections without end, or drips its first message | Slow pairings and links | Deadlines that what arrives doesn't move, and limits on connections not yet authenticated (§3.1) |
| Isn't on the local network | Nothing | Both ends take local addresses only, the PC before TLS (§3.2) |

**Relay attacks.** An APDU relay is the shape of attacks that take payments from a card through
two phones, as NFCGate allows and NGate did. This one doesn't serve them: the app emulates no
card, and declares no `HostApduService`; commands come only from ApduStudio, each shown on the
phone with its words (§9.5); reader mode works only while the app is in the foreground; pairing
is by a QR code on the PC's screen, confirmed in the window; both ends take only local addresses
(§3.2). Latency tells nothing: a first command after a pause sometimes took 60 to 90 ms over
Wi-Fi in the study, even with the low-latency lock held. No card is refused for what it is, a
payment card included, as through a PC/SC reader: the person answers for the cards they use.

**The approval stays in the window.** No message carries an approval, and no message from the
phone starts a command. `show.approved` tells the phone's screen what the window decided; the
phone decides nothing. Commands to a phone reader go through ApduStudio's guard and window as to
any reader.

**Keys.** The PC keeps its private key in a file of its own, apart from the settings, in the
person's local profile: on Windows under `%LOCALAPPDATA%`, encrypted with DPAPI for the person's
account; elsewhere readable by the person's account only (mode 0600). Never in a folder that
scripts or libraries read; never given to a script, an MCP client, the log or `--json`'s output.
New identity (§4.3) replaces it. The phone's key stays in the Android Keystore, which doesn't
let it out, in StrongBox where the phone has it. The app keeps its paired PCs out of Android's
backups (`allowBackup` false, and data extraction rules to match), so that a phone restored from
a backup pairs again.

**What isn't kept.** The PC writes no token anywhere (§4.1). The phone keeps the exchanges in
memory only, never in its storage (study), and its release builds write nothing of them to
Android's log. Android's NFC snoop log records exchanges with the card, out of the app's reach:
some phones keep it by default in its filtered form (the Pixel 6 does), and a developer can set
it to full in the developer options. The key of a LOAD KEYS (§8.5) is on the phone's screen, and
among its exchanges, as the command's bytes; it also goes to the phone's NFC controller at each
authentication, so a snoop log set to full may hold it. With a real card's keys, check that log's
setting first, or use a PC/SC reader.

**ApduStudio's first network access.** The listener is off until the person turns it on, in the
window or with `apdustudio-cli`, never in the MCP server alone, and stops when the program that
listens ends; outside a pairing, only paired phones get past the handshake; JavaScript still has
no network, and a script sees a reader, never the link. On Windows, the first listening may
bring up the firewall's prompt: the README will say to allow private networks only.

**What the protocol doesn't protect against:** a PC or a phone in someone else's hands; a VPN, a
tunnel or a virtual network that hands out private addresses, which listening on the QR code's
addresses only narrows (§3.1); what the network sees of the traffic (the size and the timing of
each command and answer); a person who approves a device whose comparison value they didn't
compare.

## 13. Not in version 2

- The link over a USB cable (`adb reverse` to the loopback), the study's step 3; IPv6 addresses.
- Finding the PC by mDNS, step 4: the phone knows the PC by the addresses of its QR code and
  of each `hello`.
- A pairing code to type, for a phone without a camera: decided on 2026-12-19, QR code only.
- Phones for the MCP server alone (`apdustudio-cli mcp`): decided on 2026-12-19, agents reach
  phones through the window.
- Following a session from the phone, read-only, step 2.
- A foreground service keeping the link while the app is out of view: decided on 2026-12-20.
  Reader mode needs the app in front, so a link kept in the background would carry no card; the
  phone links again when the app comes back (§11.2).
- For storage cards: switching a card's protocol or layer (`FF C2 00 02`), turning the field off
  and on, frames of incomplete bytes, a CRC or a parity left to the application, PC/SC's VERIFY
  (`FF 20`), incrementing and decrementing a value (`FF C2 00 03`), reader keys, and keys sent
  encrypted. All get `6A 81` (§8.5), or part 3's status word for the kind of key.
- Unpower guided by the phone ("Take the card away, then lay it back"), and "Waiting for approval
  in ApduStudio's window" on the phone.
- A post-quantum key exchange.
- More than one card on a phone at a time, and a phone serving more than one PC at a time.

## 14. Tests

[`tests/phone-link`](../tests/phone-link/README.md) holds:

- **transcripts** of whole exchanges, one per file, which the tests of both ends replay: each end
  plays its own side and checks it against the file, the other side played from it;
- **vectors**: the hex form, the forms of a command, NFC timeouts, the outcomes' classes, the
  versions, ATRs, GET DATA, commands to storage cards with the calls each makes, local
  addresses, fingerprints, comparison values, QR codes and their readings, lines that are messages or protocol errors, texts cleaned, the outcomes' PC/SC
  codes;
- test **certificates** for the fingerprints (their keys were thrown away).

A change to this document changes the transcripts and vectors with it, and both ends' tests run
them.

## References

- [PCSC3] PC/SC Workgroup, *Interoperability Specification for ICCs and Personal Computer
  Systems, Part 3: Requirements for PC-Connected Interface Devices*, revision 2.01.09, June 2007:
  §3.1.3.2.3.1 (the ATR of a contactless smart card), §3.2.2.1.2 (common error codes),
  §3.2.2.1.3 (GET DATA), §3.1.3.2.3.2 (the ATR of a storage card), §3.2.2.1.4 (LOAD KEYS),
  §3.2.2.1.6 (GENERAL AUTHENTICATE), §3.2.2.1.8 and .9 (READ BINARY, UPDATE BINARY). Read on
  2026-12-19 and 2026-12-23.
- [PCSC3A] *Part 3, Amendment 1*, revision 2.01.09, June 2011: §3.2.2.1.10 (increment and
  decrement). Read on 2026-12-23.
- [PCSC3N] *Part 3, Supplemental Document*, revision 2.01.09, June 2013: the standards and the
  names of storage cards. Read on 2026-12-19.
- [PCSC3C] *Part 3, Supplemental Document for Contactless ICCs*, revision 2.02.00, April 2010: the
  transparent session and exchange. Read on 2026-12-23.
- ISO/IEC 7816-4: the cases of a command and their short and extended forms.
- ISO/IEC 14443-3 and -4: types A and B, the ATS and its historical bytes, the ATQB, ATTRIB.
- JIS X 6319-4 (NFC-F, the FeliCa family) and ISO/IEC 15693 (NFC-V): the technologies of storage
  cards. ISO/IEC 15693-3's commands and errors (§8.6) are taken from two makers' public
  datasheets, which give them the same way ([the study](studies/phone-storage-cards.md), S16 and
  S17); the standard's own text wasn't read.
- RFC 2119 and RFC 8174 (key words); RFC 8446 (TLS 1.3); RFC 8259 (JSON); RFC 5280 (X.509, the
  date for no expiry, SubjectPublicKeyInfo); RFC 1918, RFC 3927 and RFC 6598 (private,
  link-local and shared addresses).
- ISO/IEC 18004: QR codes, and the characters of their alphanumeric mode.
- Android: `IsoDep`, `NfcA`, `NfcB`, `NfcF`, `NfcV`, `MifareClassic`, `MifareUltralight`, `Tag`,
  `NfcAdapter.enableReaderMode`, the Android Keystore.
- IANA, *Service Name and Transport Protocol Port Number Registry*: ports 7811 to 7844
  unassigned, read on 2026-12-19.
