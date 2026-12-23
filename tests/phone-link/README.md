# Phone link tests

The exchanges of [the phone link](../../docs/phone-link.md), version 2, written once for both
ends: ApduStudio's tests (Rust) and ApduStudio for Android's (Kotlin) replay the same files. A
change to the protocol changes these files with it, and both ends run all of them.

| Files | What they hold |
|---|---|
| `*.jsonl`, but `vectors.jsonl` | 73 transcripts: whole exchanges, one per file |
| `vectors.jsonl` | 358 vectors: inputs and the results both ends must compute |
| `pc-cert.pem`, `other-pc-cert.pem`, `phone-cert.pem`, `other-phone-cert.pem` | Test certificates, P-256, self-signed; their keys were thrown away |

All values are made up for ApduStudio. The certificates serve the fingerprints, the comparison
values and the QR codes; no connection is made with them.

## The format: JSON Lines

Each file holds one JSON object per line, in UTF-8, as the link itself does. The folder's
`.gitattributes` keeps the lines' LF endings on every checkout, Windows included.

- **No second parser.** Both ends already parse JSON for the link; a transcript's message lines
  are the link's messages, as they go on the wire. The tests can't drift from the protocol, and
  no format of the tests' own needs a parser in each language.
- **One line, one step.** A failing test names a line; a change to an exchange reads as a diff
  of lines.
- **Kotlin.** Android's `org.json` is a stub in the JVM's unit tests: use `org.json:json` or
  `kotlinx-serialization-json` there, in `testImplementation`.

A text of our own would need a parser on each side, YAML has none in either standard library,
and a binary format can't be read in a review.

## A transcript

The first line is the header:

```json
{"transcript": "pair", "about": "...", "protocol": 2, "replay": ["pc", "phone"],
 "setup": {"pc": {...}, "phone": {...}}}
```

(on one line in the files). `replay` names the ends that replay the file: some exchanges can be
played from one side only, such as a phone that stops answering. Each next line is one of:

| Line | Meaning |
|---|---|
| `{"pc": message}` | A message the PC sends |
| `{"phone": message}` | A message the phone sends |
| `{"event": name, ...}` | Something that happens outside the link: a person, a card, a call, time |
| `{"note": text}` | For the reader; ignored |

**Connections.** A message or event line MAY have `"conn": n`. Lines without it are those of
connection 1, the phone of `setup`; another number is another connection to the PC at the same
time: another device, or the same phone linking again (`pair-two-devices`, `pair-unknown-hello`,
`replaced`). The PC's harness plays every connection; the phone's plays connection 1 only, and
skips the lines of the others. A `tls` event after a `closed` opens a new connection with the
same number.

### Replaying

An end replays a transcript through its link logic, with fakes in place of what lies outside
it: the lines in and out, the peer's certificate, the clock, the random source, the NFC service
(phone) or the calls of ApduStudio's library (PC). TLS itself, the sockets and the Keystore are
tested apart, with keys made at test time. Line by line, for the end under test:

- **Its own message**: read the next message it sends, and compare.
- **The other end's message**: give it to the end under test.
- **An event** of its own (`pc.` for the PC, `phone.` for the phone): act it, or check it. An
  event of the other end: ignore it. An event without a prefix: both ends act it.

When the file ends, the end under test MUST have sent nothing more.

**Comparing.** A message matches when it has the same fields as the line, no more and no fewer,
with equal values; the order of fields doesn't matter, and bytes compare as strings, in the
link's form. These fields are loose, as each end words or measures them its own way: they must
be there, of the right type, and may hold another value:

- `text` (in `error` and `meaning`), `app`, and `show.name`;
- `us`, except that a 0 in the line must be 0.

Where the text leaves an end a choice, the transcripts play ApduStudio's: the PC sends `reading`
on each command whose `show.reads` is true and on no other (§6.2), and the phone bounds a
reading command's NFC timeout within 2 s of a `failed` (§9.3), giving `nfc_timeout` in its
response when it times out.

**Time.** Each end keeps a fake clock, at 0 when the transcript starts, which only `wait`
events and the phone's fake card move. Messages and events take no time. When `wait` moves the
clock, the timers that fall due fire in their order, and the lines after it hold what they
send. A real clock would make the tests slow, and flaky.

When the phone's next line is a message it hasn't sent yet, its harness moves the phone's clock
to the next time due: the fake card's, or the end of a card's settling (§8.2). So a card that
arrives is told with no `wait` in the transcript, as the card on the phone at the start is.

### Events

Without a prefix, for both ends:

| Event | Fields | Meaning |
|---|---|---|
| `tls` | `address`, `port`, `pc_cert`, `phone_cert`, `result` | The phone connects to the PC at `address` and `port`; the PC presents `pc_cert`, the phone `phone_cert`. `result`: `ok`; `phone_refuses` when the phone's check of the PC fails: the phone sends nothing and closes; `pc_refuses` when the PC refuses the phone's certificate with the alert `access_denied`, which the phone reads after its handshake completed: the PC's refusal (§3.4); `access_denied_in_handshake` when that alert comes during the handshake, before the PC's key is proven: not the PC's refusal, and the phone keeps the PC (§3.4). A phone's harness gives the phone's link logic the outcome its TLS layer would report |
| `tcp` | `phone_address`, `pc_address`, `result` | A connection between these addresses. `result` `pc_refuses`: the PC closes it before TLS (§3.1) |
| `oversized` | `by`, `bytes` | `pc` or `phone` sends a line of `bytes` bytes, its line feed included, which no message holds: the harness writes it, the receiver finds it too long (§5.1) |
| `closed` | `by` | The connection ends: `pc` or `phone` closed it (after its last message, if any), or the `network` dropped it, with no `bye`; what an end writes on it after a drop is lost, and not checked (the PC's `paired` in `pair-retry-after-accept`) |
| `wait` | `ms` | The clocks move by `ms` |

For the PC:

| Event | Fields | Meaning |
|---|---|---|
| `pc.person.pair` | `token`, `shown` | The person opens a pairing. The PC's random source gives `token`; the PC MUST show `shown` as the QR code's text |
| `pc.person.close_pairing` | | The person closes the pairing's dialog |
| `pc.person.approve`, `pc.person.refuse` | | The person's answer to the pairing |
| `pc.person.stop` | | Stop or Esc in the window, during the call in flight |
| `pc.person.forget` | | The person forgets the phone |
| `pc.person.listener_off` | | The person turns the listener off |
| `pc.call.connect` | `share`, `protocol` | A connection to the phone's reader: `share` `shared` or `exclusive`, `protocol` `any`, `t0` or `t1` |
| `pc.call.transmit` | `apdu`, `timeout`, `from`, `approved`, and `exchange` or not | A command on that connection, with its time limit in ms, who sent it (`person`, `script`, `agent`) and whether the person approved it in the window. `exchange`: the number ApduStudio gives the call (§9.5), which the harness has the PC take; without it, the number after the last call's, 1 for the first |
| `pc.call.reconnect`, `pc.call.disconnect` | `disposition` | `leave`, `reset`, `unpower` or `eject` |
| `pc.call.control` | `code`, `data` | An escape command; any code gives the same result |
| `pc.call.returns` | `result` | The oldest call in flight returns: `{"ok": true}`, `{"ok": "<answer>"}` for a transmit, or `{"error": "SCARD_..."}`. The harness waits for it, within a few seconds of real time |
| `pc.expect` | Any of `paired`, `update`, `asks` | Checks the PC: whether it keeps the phone; that it told the person to update ApduStudio (`"apdustudio"`); that the window asks about this `device` with this `comparison` value (§4.2) |

A call starts at its event and runs on: the lines after it may hold the messages it sends. One
`pc.call.transmit` may send more than one `command`, as when ApduStudio, its follow-up on,
follows `61 xx` with GET RESPONSE (`get-response`): each carries the call's `exchange`.

For the phone:

| Event | Fields | Meaning |
|---|---|---|
| `phone.scan` | `code` | The person scans a QR code whose text is `code` |
| `phone.card.arrives` | A card's fields, as in `setup` | A card comes into the field, and stays: the phone tells it once it has settled (§8.2) |
| `phone.card.leaves` | | The card leaves the field |
| `phone.card.will` | `do`, and `apdu`, `answer`, `us`, `nfc_timeout` as `do` needs; for a storage card, `call` and its arguments (below) | What the fake card does at the next call. The harness checks that the phone set `nfc_timeout` first, when given, and that it sends `apdu`, when given. Several before one command are its calls, in order. A call that no `phone.card.will` announced fails the test, and so does one announced that doesn't come: so the class FF commands of `get-data` prove that none reaches the card |
| `phone.person.stop` | | The person presses Stop |
| `phone.person.forget` | | The person forgets the PC |
| `phone.person.local_network` | `allow` | The person's answer when the phone asks for Android's local network permission (§3.1) |
| `phone.app.away`, `phone.app.back` | | The app leaves the screen, comes back |
| `phone.nfc.off`, `phone.nfc.on` | | NFC turned off, on in the settings |
| `phone.expect` | Any of `paired`, `update`, `shows`, `told` | Checks the phone: whether it keeps the PC; that it told the person to update the app (`"app"`); that it shows this comparison value, the one of the code it scanned last (§3.4); that it told the person of this case of §10.3: `no_pairing` (also for the PC's `access_denied` while pairing, §4.2), `wrong_code`, `refused`, `no_answer`, `pairing_stopped`, `forgotten`, `closed` (`bye` `closing`), `local_network` |

What the fake card does (`do`), the call taking `us` µs of the phone's clock where `us` is given:

| `do` | The fake `transceive` |
|---|---|
| `answer` | Returns `answer` |
| `lose` | Throws `TagLostException`; the card is gone |
| `fail` | Throws `IOException`; the card stays |
| `stale` | Throws `SecurityException`: the card left and came back, and the NFC service reports it as a new tag |
| `hang` | Blocks. `close()` from another thread makes it throw `IOException` at once, the card staying; otherwise, when the clock reaches `nfc_timeout` + 2 ms, it throws `TagLostException` and the card is gone until a `phone.card.arrives` |
| `answer_on_close` | Blocks until `close()` from another thread, then returns `answer`, the card staying: the card answered as the phone closed the connection (§9.4) |
| `slow` | Returns `answer` once the clock has moved `us` µs from the call's start (a `wait` moves it), even after the link ended |
| `freeze` | Blocks, and never returns, even on `close()` |
| `vanish_on_reset` | The next time reader mode goes off and on, the card isn't found again |

For a storage card (§8.5), `call` names the call to the class that serves it. The harness checks its
arguments, and `time_limit` when given: the class's limit in force at the call, in ms, as
`getTimeout` would give it. `do` is one of the above, and `refuse` for `authenticate`: Android says no.

| `call` | Android's | Arguments | `answer` |
|---|---|---|---|
| `transceive` | `NfcA`, `NfcB`, `NfcF`, `NfcV` or `MifareUltralight.transceive` | `frame` | The card's, as Android gives it |
| `read_pages` | `MifareUltralight.readPages` | `page` | 16 bytes |
| `write_page` | `MifareUltralight.writePage` | `page`, `data` | None |
| `authenticate` | `MifareClassic.authenticateSectorWithKeyA` or `B` | `sector`, `key_type` `A` or `B`, `key` | None |
| `read_block` | `MifareClassic.readBlock` | `block` | 16 bytes |
| `write_block` | `MifareClassic.writeBlock` | `block`, `data` | None |

### Setup

`setup.pc`:

| Field | Meaning |
|---|---|
| `name`, `app`, `port`, `addresses` | The PC's host name, ApduStudio's version, its port and local addresses |
| `cert` | Its certificate |
| `paired_phones` | The phones it keeps: `device` and `fingerprint` |
| `pairing_token` | If given, the token its random source gives for the next pairing |
| `pairing_used` | If true, another phone already paired with that token: the pairing is over |
| `follow_up` | If true, ApduStudio's follow-up setting is on: it follows `61 xx` and `6C xx` itself (§9.1); absent, off, its default |

`setup.phone`:

| Field | Meaning |
|---|---|
| `device`, `app`, `versions` | `Build.MODEL`, the app's version, the protocol's versions it speaks |
| `cert` | Its certificate |
| `paired_pcs` | The PCs it keeps: `pc`, `fingerprint`, `addresses`, `port` |
| `next_card` | The number of its next activation, in place of the random start (§8.2) |
| `card` | The card on the phone when the transcript starts, or null: `tech`, `uid`, `atqa` and `sak` (type A), `application_data` and `protocol_info` (type B), `pmm` and `system_code` (type F), `dsfid` and `response_flags` (type V), `historical`, `iso_dep`, true for an ISO-DEP card, with `max_command` and `extended`, and when they are given, `hi_layer_response` (type B) and `storage_classes`. With `iso_dep` false, a storage card: `max_frame`; `mifare_classic` (`type` `classic`, `plus` or `pro`, `size` in bytes, `blocks`) or `mifare_ultralight` (`type` `ultralight`, `ultralight_c` or `unknown`), for the class that Android offers and what it says; `time_limit`, the class's own limit in ms, when a test needs it |
| `local_network` | If `not_asked`, the app hasn't asked for Android's local network permission yet; absent, it has it |
| `limits` | The phone's limits it already knows, `max_command` and `extended`, which its `pair` and `hello` carry; null before its first card (§6.1) |

A paired phone with no `pair` in its transcript links at once: its first line is a `tls` event.

## The transcripts

| Transcript | Replayed by | What it covers |
|---|---|---|
| `pair` | both | Scan, comparison values, approval, and the link going on |
| `pair-refused`, `pair-no-answer` | both | The person refuses; nobody answers in 120 s |
| `pair-expired`, `pair-closed`, `pair-used` | both | No pairing open: the PC refuses an unknown phone's certificate (`access_denied`) |
| `pair-expired-paired` | both | No pairing open, a phone the PC knows: `no_pairing` |
| `pair-wrong-code`, `pair-three-wrong` | both | An older QR code's token; three of them stop the pairing |
| `pair-two-devices` | both | A second device with the same token stops the pairing |
| `pair-closed-while-asking`, `pair-replaced-while-asking` | both | The pairing closed, or replaced by a new one, while its question waits: `refused` |
| `pair-wrong-while-asking` | both | Another device's third wrong token while the question waits: `pairing_stopped` |
| `pair-phone-stops` | both | `bye` from the phone while the question waits: the question is withdrawn, the pairing stays open |
| `pair-retry` | both | The pairing connection drops; the same phone, the same key, tries again |
| `pair-retry-after-accept` | both | The connection drops after the person accepts, before `paired` arrives: `paired` again, no second question |
| `pair-unknown-hello` | PC | During a pairing, an unknown device may send `pair` only |
| `pair-pc-mismatch` | both | A PC whose key isn't the QR code's |
| `pair-no-local-network` | phone | Android's local network permission refused: no connection |
| `link` | both | Commands, a class FF answer, an agent's approved VERIFY, the card leaving |
| `link-not-paired`, `link-pc-changed` | both | A PC that forgot the phone (`access_denied` after the handshake); a PC whose key changed |
| `link-alert-in-handshake` | phone | An `access_denied` during the handshake: not the PC's; the phone keeps it and links again |
| `silent-start` | PC | No first message within 5 s of the handshake |
| `version-phone-newer`, `version-pc-newer` | PC, phone | No version in common, and who must update |
| `version-hello-unreadable` | PC | A hello of version 3 that version 2 can't read: `version`, not `protocol` |
| `stop-before-reader` | both | `bye` before the phone's `reader`: the link ends, without a protocol error |
| `pong-unasked` | PC | A `pong` the PC didn't ask for: ignored |
| `replaced` | PC | A new link from the same phone replaces the old |
| `card-type-b`, `get-data` | both | The ATR of type B; class FF on an ISO-DEP card, none reaching it |
| `card-facts` | both | The optional fields: `hi_layer_response` of a type B card, `storage_classes` of an ISO-DEP card and of a storage card |
| `storage-ultralight`, `storage-classic`, `storage-nfc-v`, `storage-nfc-f`, `storage-nfc-a-b` | both | A storage card served by each of Android's classes: its ATR and facts, its memory by READ BINARY and UPDATE BINARY, keys that end with the link, the transparent exchange, a call that fails with the card there, and the card lost |
| `storage-cancel` | both | Stop during a storage card's frame, then a Reconnect with Reset |
| `storage-cancel-part` | both | Stop during the first of a READ BINARY's two frames, which the card answers as the phone closes: `interrupted`, not a part of the memory |
| `get-response` | both | Follow-up on: GET RESPONSE after `61 xx`, GET DATA again after `6C xx`; one call, two commands each, with the call's number; the window's numbers skip between calls |
| `card-lost`, `timeout`, `failed`, `stale-tag` | both | A command that fails, each way; after `failed`, the next read has its NFC timeout bounded (its `phone.card.will`), and answers in time, with no `nfc_timeout` |
| `bounded-read` | both | Within 2 s of a `failed`: a write keeps its whole NFC timeout, a read bounded to 1.5 s and the transfer times out (`nfc_timeout`); the card found again, a read goes unbounded |
| `crossed-command` | phone | Commands for a card that left, or left and came back |
| `too-long-phone`, `pc-refuses` | phone, PC | A command too long; what the PC refuses alone |
| `two-commands` | phone | A second command while one is in flight ends the link |
| `cancel`, `phone-stop` | both | Stop in the window, Stop on the phone, during a command; on the phone's Stop, `interrupted` comes with no new activation, the link ending right after |
| `cancel-after-answer` | both | Stop as the card answers: a new activation all the same |
| `reset`, `reset-no-card` | both | A Reconnect with Reset |
| `nfc-stuck`, `no-response` | both, PC | The phone's deadline; ApduStudio's |
| `reader-states` | both | The app away and back, NFC off and on |
| `keepalive`, `silent-phone`, `silent-pc` | both, PC, phone | Pings, and 12 s of silence |
| `relink` | both | The network drops the link; the same card goes on |
| `drop-during-command` | both | The link drops while a write awaits its response: nothing is sent again |
| `forget-on-pc`, `forget-on-phone`, `listener-off` | both | The ends of a link; the phone tells the person why (`told` `forgotten`, `closed`) |
| `bad-message-from-pc`, `bad-message-from-phone` | phone, PC | Protocol errors |
| `long-line-from-pc`, `long-line-from-phone` | phone, PC | A line over 262,144 bytes |
| `unknown-fields-from-pc`, `unknown-fields-from-phone` | phone, PC | Fields a receiver doesn't know, ignored |
| `not-local` | PC | Connections from addresses that aren't local, the loopback included |

Not covered: the limit of 4 connections not yet authenticated, a first message that drips past
its deadline, the delays of reconnecting after the first, and TLS itself (no resumption
included). The vectors `message` cover each malformed field.

## The vectors

One object per line; `vector` gives the kind.

| `vector` | Fields | Checks |
|---|---|---|
| `hex` | `text`, `valid`, `bytes` | The link's form of bytes (§5.2) |
| `message` | `from`, `line` (or `line_hex`, for bytes that aren't UTF-8), `valid`, `why`, and `may` | Whether a line is a message from that end, or a protocol error (§5.1, §5.2, §6). With `may` true, the text lets a receiver take the line either way (a value deeper than 16 levels): one that refuses such lines checks `valid`, another skips the vector |
| `apdu` | `apdu`, `case`, `nc`, `ne`, `extended` | A command's case (§9.2); `case` `none` for none |
| `nfc_timeout` | `timeout`, `apdu`, `nfc_timeout`, and `bounded` or not | The NFC timeout (§9.3). `bounded`: W, a reading command's NFC timeout after a failure, which the phone gives as `nfc_timeout` in a `timeout` response when it is less than the NFC timeout |
| `classify` | `nfc_timeout`, `exception`, `after_ms`, `card_present_after`, `outcome` | A failed `transceive`'s outcome, outside a cancel (§9.3) |
| `version` | `phone`, `pc`, `chosen`, `update`, and `line` with `why` | The version chosen, or the side to update (§7). With `line`: the phone's first message, of which the PC reads `type` and `versions` first: the rest, readable or not, doesn't change the answer |
| `atr` | A card's fields, `atr` | The ATR (§8.3). With `iso_dep` false, a storage card's, its fields as in `setup`; absent, true |
| `get_data` | A card's fields, `apdu`, `answer` | Class FF on an ISO-DEP card, and GET DATA on any (§8.4), `iso_dep` false for a storage card; absent, true |
| `storage` | A storage card's fields as in `setup`, `steps`, `why` | Commands to a storage card (§8.5 to §8.7), for the phone: one activation and one link, on which each step sends `apdu` with its `timeout` (5,000 when absent). `calls` are the calls the phone makes for it, in order and no others, each as a `phone.card.will` gives it; `answer` is the phone's |
| `local_address` | `address`, `local` | Local addresses (§3.2) |
| `fingerprint` | `certificate`, `spki`, `sha256` | A certificate's key and its fingerprint (§3.4) |
| `comparison` | `token`, `pc_certificate`, `phone_certificate`, `hashed`, `value` | A pairing's comparison value: the 80 bytes hashed, and the value (§3.4) |
| `clean` | `json`, `cleaned`, `reader`, `why` | A text as a JSON string with its escapes, once cleaned, and the reader's name it gives as a `device` (§5.2) |
| `pairing_qr` | `port`, `token`, `fingerprint`, `addresses`, `qr` | A QR code's text (§4.1) |
| `pairing_read` | `text`, `why`, `result`, and for `ok` the code's fields | Reading a QR code (§4.1) |
| `outcome` | `request`, `outcome`, `scard` | The PC/SC error of each outcome (§10.1) |

## Adding a transcript

Write the exchange as the protocol says it, values made up as in the others, with its `about`
and the ends that can replay it. Both ends' tests read the whole folder: a new file is a new
test on each side.
