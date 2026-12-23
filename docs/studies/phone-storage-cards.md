# Storage cards and FeliCa cards through the phone

**Status:** decided on 2026-12-19, READ BINARY and UPDATE BINARY for NFC-V cards on 2026-12-23.
Specified in version 2 of [the phone link](../phone-link.md) (§8.3 to §8.7), which settles the
details and rules where the two differ (see [What the specification
changed](#what-the-specification-changed)).

Version 1 of the [phone link](../phone-link.md) serves cards that take APDUs (ISO-DEP, over
NFC-A and NFC-B). The phone finds the others too, and reports them as `card` `other`: type A
memory cards with their ATQA and SAK, NFC-F cards (the FeliCa family) with their IDm, PMm and
system code, NFC-V cards (ISO/IEC 15693) with their UID, DSFID and response flags. This study
says how a later version can serve them, as a PC/SC reader does, and what version 1 and the
work now starting (phase 2 of [the smartphone study](smartphone.md)'s first increment) must keep
so as not to stand in the way.

Statements about a platform or a specification cite their source (see [Sources](#sources));
figures come from [Measurements](#measurements). What wasn't verified is said so. What PC/SC and
the ISO and JIS standards define is said here in our own words. A card family's own commands,
keys and memory layouts are not described: the family is named to say what a card is, no more.

## Decisions

| Subject | Decision |
|---|---|
| Principle | APDUs end to end, for cards that don't take them too: the phone interprets PC/SC part 3's class FF commands for them, as a PC/SC reader's firmware does (§3.2.2.1) [S12]. PC/SC is the source of every command; where it leaves a choice, the phone's is said. Scripts and libraries see a reader and a card, whatever the card |
| Cards | Type A memory cards, NFC-B cards without ISO-DEP, NFC-F cards and NFC-V cards come `in`, as storage cards, in version 2 |
| What ApduStudio sees | A reader with a card in it, whose ATR is the one PC/SC part 3 lays out for a contactless storage card: PC/SC's RID, a byte for the standard, two bytes for the card's name [S12] [S14] |
| What crosses the link | APDUs still, as in version 1: no new kind of message for commands. The phone answers PC/SC part 3's class FF commands itself, as a reader's firmware does |
| Reading and writing memory | READ BINARY and UPDATE BINARY (`FF B0`, `FF D6`) mapped onto Android's own `MifareUltralight` and `MifareClassic`, where Android offers them: Android builds the family's commands, the app writes none. For NFC-V cards, mapped by the app onto the block commands of ISO/IEC 15693-3, a standard's and no family's (see [NFC-V's memory](#nfc-vs-memory)) |
| Keys | LOAD KEYS and GENERAL AUTHENTICATE (`FF 82`, `FF 86`) mapped onto `MifareClassic`'s authentication, on the phones whose Android offers it; keys kept in the phone's memory for the link only |
| Everything else | PC/SC's transparent exchange (`FF C2 00 01`, part 3's supplement for contactless cards [S15]) carries a frame to `NfcA`, `NfcB`, `NfcF` or `NfcV` and its answer back, rather than a command of ApduStudio's own. The phone interprets nothing; a family's commands (FeliCa's, a memory card's, an NFC-V card's beyond reading and writing its blocks) are built by JavaScript libraries |
| Card facts | What PC/SC hides and Android gives (the ATQA, SAK, ATQB's fields, PMm, system code, DSFID, response flags, a type B card's higher-layer response): shown and decoded in ApduStudio from phase 2, with version 1's `card` message; read by GET DATA (`FF CA`) with P1 `F0` to `F8`, ApduStudio's own values, in version 2 |
| A frame's time | Android's own limit for the class, or the transparent exchange's timer object, never more than the command's `timeout`: a card that doesn't answer a frame costs a fraction of a second, not the 10 s an APDU may take |
| The card's name | In the ATR, from Android's own classification (`MifareClassic`, `MifareUltralight`, NFC-F); `00 00` otherwise |
| Errors | Status words, never version 1's `failed`, for a command to a storage card that Android reports failed with the card still there: `6F 00`, or `64 01` in a transparent exchange's error status |
| The guard | Unchanged. `FF CA` and `FF B0` read; every other class FF command, the transparent exchange included, waits for the person's approval when an agent sends it |
| Polling | NFC-A, NFC-B, NFC-F and NFC-V, as version 1 already does: about 35 ms more before an A or B card is found, on a Pixel 6 |
| Left out of version 2 | Switching a card's protocol layer, turning the field off, frames of incomplete bytes, CRC and parity left to the application, PC/SC's VERIFY for storage cards (`FF 20`), increment and decrement of value blocks, reader keys and keys sent encrypted |

## What Android allows

### Reader mode and polling

- `NfcAdapter.enableReaderMode` limits the controller to reading while the activity is in the
  foreground. Its flags choose the technologies polled: `FLAG_READER_NFC_A`, `_NFC_B`, `_NFC_F`,
  `_NFC_V` and `_NFC_BARCODE`, all from API level 19; `FLAG_READER_SKIP_NDEF_CHECK` keeps the
  platform from reading the card's NDEF content, and `FLAG_READER_NO_PLATFORM_SOUNDS` its sound
  [S1].
- `NfcAdapter.setDiscoveryTechnology` (its flags from API level 35) sets the polled and listened
  technologies directly; its page warns that it is incompatible with `enableReaderMode` [S1].
  Reader mode's flags are enough here.
- The documentation says nothing of how long a polling cycle takes, nor of what each technology
  adds to it. Its only figure is in `NfcAdapter.ignore`: the controller "typically polls" every
  100 to 500 ms [S1]. So the cost of polling NFC-F and NFC-V was measured: on a Pixel 6, about
  35 ms more before a type A or B card is found (see [Measurements](#measurements)).
- **Version 1 polls all four already**, with no NDEF check, so that Android sends a memory card
  nothing of its own and the phone can name each card it finds ([phone link](../phone-link.md),
  §8.2).

### The technologies

Android's tag classes, by what they offer an app in reader mode [S2] [S3] [S5] to [S11]:

| Class | Required on every phone | What it offers | Frames | Time limit (`setTimeout`) |
|---|---|---|---|---|
| `NfcA` | Yes | `transceive` of raw NFC-A frames; ATQA and SAK from the activation | The app gives whole bytes; Android adds the CRC; no frame that manages polling | Yes |
| `NfcB` | Yes | `transceive` of raw NFC-B frames; the ATQB's application data and protocol information | Android adds the CRC; no frame that manages polling | No |
| `NfcF` | Yes | `transceive` of raw NFC-F frames; the PMm (`getManufacturer`) and system code from polling | The app gives the frame from its length byte on: the length, the command code, the card's IDm, the parameters. Android adds the preamble, the sync code and the CRC | Yes |
| `NfcV` | Yes | `transceive` of raw NFC-V frames; the DSFID and response flags from the inventory | The app gives the flags, the command code and the parameters; Android adds the CRC | No |
| `MifareUltralight` | No | Reading 4 pages (16 bytes) at once, writing 1 page (4 bytes); a type, which "it can be impossible to accurately classify", so "a hint"; `transceive` of raw NFC-A frames too | Android builds the family's commands | Yes |
| `MifareClassic` | No | Per-sector authentication with a key A or B, reading and writing 16-byte blocks, value block operations; its type and size | Android builds the family's commands, authentication included | Yes |
| `IsoDep` | Yes | APDUs (version 1) | Android builds the ISO/IEC 14443-4 blocks | Yes |

- Every class has `getMaxTransceiveLength` (API level 14), without a figure in the documentation
  [S5] to [S8].
- **Only one class is connected to a tag at a time**; a second `connect()` fails, and `close()`
  cancels the calls in progress on other threads [S3].
- A class that Android doesn't offer for a card isn't in `Tag.getTechList()`, and its `get(tag)`
  gives null [S4] [S9] [S10].
- `NfcB` and `NfcV` have no `setTimeout`: Android's own time limit applies to their frames, and
  the documentation doesn't give it [S6] [S8].

### MIFARE Classic, and how an app knows

`MifareClassic` and `MifareUltralight` are optional: a phone that doesn't implement one never
lists it in a tag's technologies, and lists `NfcA` for the card instead [S2] [S3] [S9] [S10].
MIFARE Classic's authentication is done by the NFC controller, so it depends on the controller's
maker; the pages say so without naming any [S10].

- **How an app knows, for a card**: `MifareClassic.get(tag)` isn't null, or `MifareClassic` is in
  `tag.getTechList()` [S10]. That is the documented test, and the one the app should use.
- **Before any card**: the pages name no system feature [S10]. Phones with NXP's controllers
  declare a feature `com.nxp.mifare`, which apps commonly test; it isn't documented by Android.
  The Pixel 6 declares it (see [Measurements](#measurements)).
- A phone without it sees a MIFARE Classic card as a type A card with nothing but `NfcA`. Raw
  `NfcA` frames can't authenticate to it: there is no way to reach its sectors through such a
  phone.
- Android's `MifareClassic` notes that a failed authentication reconnects to the card, losing the
  sectors authenticated before [S10].

## What PC/SC part 3 defines

PC/SC part 3, revision 2.01.09 (June 2007) [S12], its amendment 1 (June 2011) [S13], its
supplemental document of card names (revision 2.01.09, June 2013) [S14], and its supplemental
document for contactless cards (revision 2.02.00, April 2010) [S15] are public, from the PC/SC
Workgroup's site.

### The ATR of a storage card

For a card that doesn't take APDUs, the reader builds an ATR of 20 bytes (part 3, §3.1.3.2.3.2,
table 3-6) [S12]:

| Bytes | Value | Meaning |
|---|---|---|
| TS, T0, TD1, TD2 | `3B 8F 80 01` | As for a contactless smart card: 15 historical bytes, T=0 then T=1 announced |
| Historical bytes | `80` | Category indicator: a status indicator may follow, in COMPACT-TLV |
| | `4F 0C` | An application identifier of 12 bytes follows |
| | `A0 00 00 03 06` | PC/SC's registered application provider identifier (RID) |
| | SS | The standard the card works under [S14] |
| | NN NN | The card's name, a number the PC/SC Workgroup assigns [S14] |
| | `00 00 00 00` | Reserved, zero |
| TCK | | The exclusive-or of the bytes from T0 to the last historical byte |

The standard byte SS, from the supplement's table 2 [S14]: `00` no information; `01` to `03`
ISO/IEC 14443 type A, parts 1 to 3; `05` to `07` type B, parts 1 to 3; `09` to `0C` ISO/IEC
15693, parts 1 to 4; `0D` to `10` contact cards of ISO/IEC 7816-10's kinds; `11` FeliCa; `40`
low-frequency cards. The card names (table 3) run from `00 01` to `00 3D` in revision 2.01.09 of
the supplement, among them MIFARE Classic's 1K and 4K and Mini (`00 01`, `00 02`, `00 26`),
MIFARE Ultralight and Ultralight C (`00 03`, `00 3A`), and FeliCa (`00 3B`); `00 00` says no
name is given.

Examples, with the values those tables give:

| Card on the phone | ATR |
|---|---|
| A type A memory card, no name given | `3B 8F 80 01 80 4F 0C A0 00 00 03 06 03 00 00 00 00 00 00 6B` |
| A card Android types as MIFARE Ultralight | `3B 8F 80 01 80 4F 0C A0 00 00 03 06 03 00 03 00 00 00 00 68` |
| An NFC-F card (FeliCa) | `3B 8F 80 01 80 4F 0C A0 00 00 03 06 11 00 3B 00 00 00 00 42` |
| An NFC-V card, no name given | `3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63` |

Part 3 also says what a reader does with such a card: it records the card's properties as it
finds it and halts it at once, and wakes it again to communicate (§3.1.3.2.1, §3.1.3.3). It must
not filter or map APDUs for a card that understands them, such as an ISO/IEC 14443-4 card
(§3.2.2.1) [S12].

### The commands for storage cards

Part 3, §3.2.2.1, defines class FF commands that the reader turns into the card's own (it "has
to filter or map requests and responses"); "the commands are defined by the industry", and each
reader maker learns them from the cards' makers [S12]. A memory is addressed either as one
transparent file of up to 64 KB, P1-P2 being a byte's address, or as blocks, P1-P2 being a
block's number.

| Command | APDU | What it does [S12] [S13] |
|---|---|---|
| GET DATA | `FF CA P1 00 Le` | P1 `00`: the card's UID (a type B card's PUPI, an ISO/IEC 15693 card's 8-byte UID), in the order the card sent it; P1 `01`: a type A card's historical bytes (§3.2.2.1.3) |
| LOAD KEYS | `FF 82 P1 P2 Lc key` | Loads a key into the reader: P1 says a card key or a reader key, sent in plain or encrypted with a reader key, kept in volatile or non-volatile memory; P2 is the key's number (§3.2.2.1.4) |
| AUTHENTICATE | `FF 88 ...` | Obsolete: "should not be used any more" (§3.2.2.1.5) |
| GENERAL AUTHENTICATE | `FF 86 00 00 05` data | Authenticates the reader to a block of the card with a key loaded before: a version byte (`01`), the block's address, a key type, the key's number (§3.2.2.1.6). The key types are each family's; amendment 1 gives those of two families [S13] |
| VERIFY | `FF 20 P1 P2 Lc PIN` | Presents a storage card's PIN or password, plain or encrypted with a reader key (§3.2.2.1.7) |
| READ BINARY | `FF B0 P1 P2 Le` | Reads from the address or block P1-P2; Le `00` reads to the end, up to 256 bytes (§3.2.2.1.8) |
| UPDATE BINARY | `FF D6 P1 P2 Lc data` | Writes the data at the address or block P1-P2 (§3.2.2.1.9) |
| INCREMENT / DECREMENT VALUE | `FF C2 00 03 Lc` BER-TLV | Adds to or takes from a value kept by the card, its byte order the card's (amendment 1, §3.2.2.1.10) |
| A vendor's command | `FF 70 VID VID ...` | A reader maker's own command, named by its USB vendor ID (amendment 1, §3.2.2.1.11) |

Their status words follow ISO/IEC 7816-4: `67 00`, `68 00`, `6A 81` and `6B 00` for every
command (table 3-7), and each command's own: `63 00` or `69 82` for a refused authentication,
`69 82` when a block needs an authentication first, `6A 82` for an address the card doesn't
have, `65 81` for a write that failed (tables 3-9 to 3-21) [S12].

### The transparent exchange

The supplement for contactless cards [S15] adds one command, `FF C2 00 P2`, whose data are BER-TLV
data objects:

- **MANAGE SESSION** (P2 `00`): start and end a transparent session, during which the reader
  stops its own polling and presence checks (tags `81`, `82`); the reader's version of the
  supplement (`80`); the field off and on (`83`, `84`); a time (`5F46`); the reader's parameters,
  read or set (`FF6D`, `FF6E`).
- **TRANSPARENT EXCHANGE** (P2 `01`): "IFD is just a transparent channel". The frame to send goes
  in a transceive data object (`95`); the answer comes back in a response data object (`97`).
  Other data objects send without receiving (`93`), receive without sending (`94`), say how many
  bits of the last byte count (`91`, `92`), and whether the reader adds and checks the CRC and the
  parity and adds the protocol's own header (`90`). A response status (`96`) reports a CRC,
  parity or framing error, or a collision.
- **SWITCH PROTOCOL** (P2 `02`, tag `8F`): reactivate the card in another standard or layer
  (ISO/IEC 14443 types A and B, ISO/IEC 15693, FeliCa and others; layer 2, 3 or 4), within a
  transparent session.
- Every response begins with a generic error status (`C0 03`): the number of the data object
  that failed (`00` for the command as a whole), then a status word, among them `90 00` none,
  `6A 81` not supported, `64 01` no answer from the card, `6F 00` no precise diagnosis. The
  command's own status word ends the response: in the supplement's example of a card that
  doesn't answer, `C0 03 02 64 01` then `90 00`.

A frame of the card's family, built by an application, goes to the card as it is, and the card's
answer comes back as it is: what a FeliCa or NFC-V card needs, with nothing of the family in the
reader.

### What ApduStudio already does

- **Decoding the ATR.** `src/decode/atr.rs` reads the storage card layout: the RID, SS and NN
  with their names, after the ISO/IEC 7816-3 bytes. Three findings, against the supplement's
  tables [S14]:
  - its card names `F0 04` (Topaz / Jewel), `F0 11` and `F0 12` (FeliCa at 212 and 424 kbit/s)
    aren't in PC/SC's list, which gives `00 2F` (Jewel), `00 30` (Topaz) and `00 3B` (FeliCa);
    yet they are shown with the reference "PC/SC part 3 supplement". Through ApduStudio 1.3.0's
    decoder, the ATR of a FeliCa card built with PC/SC's `00 3B` gives its standard, FeliCa,
    and calls its name "not in this list";
  - `00 00` reads "not in this list" where PC/SC says "no information given", and SS `00`, `0D`
    to `10` and `40` aren't named;
  - the four reserved bytes aren't checked to be zero.
- **Decoding commands.** `src/decode/apdu.rs` names GET DATA, LOAD KEYS, GENERAL AUTHENTICATE,
  READ BINARY and UPDATE BINARY of class FF, with the reference "PC/SC part 3 supplement"; they
  are part 3's own (§3.2.2.1). VERIFY (`FF 20`), the obsolete AUTHENTICATE (`FF 88`), the
  supplement's `FF C2` and amendment 1's `FF 70` read "Not a PC/SC part 3 command". The
  transparent exchange's data and answer are BER-TLV, which `decode.tlv` reads already.
- **The guard** (`src/mcp/guard.rs`): GET DATA (`FF CA`) and READ BINARY (`FF B0`) are reading
  commands; every other class FF command waits for the person's approval, and no library may
  declare a class FF command as reading. Names for the approval: GET DATA, READ BINARY, UPDATE
  BINARY, LOAD KEYS, GENERAL AUTHENTICATE; any other reads "a command FF xx".

### What a PC/SC reader answers

The PC/SC reader on our test PC, with a type A memory card that it names MIFARE Ultralight
(`00 03`) in the ATR of table 3-6, answered these reading commands (P1-P2 is the number of one
of the card's 4-byte pages):

| Command | Answer |
|---|---|
| `FF CA 00 00 00`, or `FF CA 00 00` with no Le | The 7-byte UID, `90 00` |
| `FF CA 00 00 04` | The UID's first 4 bytes, `6C 07` |
| `FF CA 00 00 0A` | The UID, `62 82` |
| `FF CA 00 01 00` | The UID, `90 00`: P2 isn't checked |
| `FF CA 01 00 00` | `6F 00`, where the phone answers `6A 81` (no ATS) |
| `FF CA 02 00 00` | `6B 00` |
| `FF B0 00 00 04`, `10`, `20` | 4, 16, 32 bytes, `90 00`: more than one of the card's reads when needed |
| `FF B0 00 00 00`, or `FF B0 00 00` with no Le | 4 bytes, one page, `90 00`: not part 3's "until the end of the file" |
| `FF B0 00 00 01`, `05` | `6C 04` |
| 16 bytes from one of the last pages | 16 bytes, `90 00`: the card's own read wraps around to the first pages, as Android's `readPages` says it may [S9] |
| A page beyond the card's memory | `6F 01`, a status word that part 3 doesn't list |
| `FF B0 01 00 10` | `6A 82` |

A reader's firmware chooses where part 3 is silent (Le `00` on such a card, an Le that isn't a
whole number of pages, the status word for a page that doesn't exist), and sometimes otherwise
than its tables suggest (`6F 00` for an ATS that isn't there, where part 3 gives `6A 81` for a
UID that isn't). A phone's answers will differ from a
reader's as two readers' do; scripts that give Le explicitly read alike through both.

## Beyond PC/SC: the card's facts

A PC/SC reader keeps most of what a card says as it is activated. Part 3 passes on the UID and a
type A card's historical bytes, by GET DATA, and builds an ATR from the rest [S12]; the ATQA, the
SAK and the ATQB's fields stay in the reader, or come out by a command of its maker's. Android
gives them to the app, and the phone passes them on: through a phone, ApduStudio can show what
a PC/SC reader hides.

| Fact | Technology | From Android | In the `card` message | GET DATA, P1 |
|---|---|---|---|---|
| UID, PUPI, IDm | All | `Tag.getId()` | `uid` | `00`, part 3's |
| Historical bytes of the ATS | Type A, ISO-DEP | `IsoDep.getHistoricalBytes()` | `historical` | `01`, part 3's |
| ATQA | Type A | `NfcA.getAtqa()` | `atqa` | `F0` |
| SAK | Type A | `NfcA.getSak()` | `sak` | `F1` |
| Application data of the ATQB | Type B | `NfcB.getApplicationData()` | `application_data` | `F2` |
| Protocol information of the ATQB | Type B | `NfcB.getProtocolInfo()` | `protocol_info` | `F3` |
| PMm | NFC-F | `NfcF.getManufacturer()` | `pmm` | `F4` |
| System code | NFC-F | `NfcF.getSystemCode()` | `system_code` | `F5` |
| DSFID | NFC-V | `NfcV.getDsfId()` | `dsfid` | `F6` |
| Response flags | NFC-V | `NfcV.getResponseFlags()` | `response_flags` | `F7` |
| Higher-layer response to ATTRIB | Type B, ISO-DEP | `IsoDep.getHiLayerResponse()` [S11] | `hi_layer_response`, a new optional field | `F8` |

In three steps:

1. **In phase 2, with version 1 as it is.** The `card` message carries all but the last.
   ApduStudio shows them in a "Card info" reading, beside "Reader info", and in the log, decoded
   by ISO/IEC 14443-3 in our own words: the SAK says whether the card follows ISO/IEC 14443-4 and
   whether its UID is complete; the ATQA, the UID's size and the anticollision's bit frame; the
   ATQB's protocol information, the largest frame the card takes, its frame waiting time, the bit
   rates it accepts and whether it takes NAD and CID. The PMm and the system code show as bytes,
   their meaning being the FeliCa family's; the DSFID and the response flags as bytes too, under
   ISO/IEC 15693-3's names. ISO/IEC 14443-3 then joins ISO/IEC 7816 in the core: it is the
   contactless interface's standard, not a card family's, and `AGENTS.md`'s "generic core"
   names it with the others. Through a PC/SC reader, "Card info" shows what part 3 gives: the
   UID and the ATR.
2. **One optional field, in version 1.** `hi_layer_response` (Bytes, `in`, type B): what an
   ISO-DEP type B card adds to its answer to ATTRIB, which part 3 doesn't pass on. Version 1 takes
   an optional field without a new version (§7 of the protocol); the protocol's document gains it
   through its own review.
3. **In version 2, by APDU**: GET DATA with P1 `F0` to `F8`, so that scripts and libraries read
   them (see [GET DATA](#get-data)).

What the phone can't show:

- **Not the bytes on the air.** The values are Android's: the SAK of the last cascade level, the low
  byte of `getSak()`; the ATQA in the order received (§8.1 of the protocol); a UID that some
  cards draw at random [S4].
- **What Android doesn't give**: of the ATS, only the historical bytes, not its format and
  interface bytes; the MBLI of the answer to ATTRIB (§8.3 of the protocol); the bit rate chosen.

## Version 2

### Which cards come `in`

The phone looks at the classes Android lists for the tag, in this order:

1. `IsoDep`: an ISO-DEP card, as in version 1, whatever else is listed (a card with a memory
   card's emulation beside its ISO-DEP side is served by APDUs). Part 3 forbids a reader to map
   APDUs for a card that understands them [S12].
2. `MifareClassic` or `MifareUltralight`: a type A storage card whose memory Android reaches.
3. `NfcV`: a storage card whose memory the app reaches with ISO/IEC 15693-3's block commands.
4. `NfcA`, `NfcB` or `NfcF` alone: a storage card reached by the transparent exchange only.

Each comes as `card` `in`, with the fields version 1 gives `other` (§6.1 of the protocol), its
ATR, and its limits. `tech` takes `F` and `V` for `in` too. Since `in` then no longer means
"takes APDUs", a change of meaning, this needs protocol version 2 (§7 of the protocol).

### The ATR

The phone builds the storage card ATR of table 3-6 [S12]:

| Card | SS | NN |
|---|---|---|
| `MifareClassic`, type classic | `03` | By `getSize()`: `00 26` Mini, `00 01` 1K, `00 02` 4K; any other size `00 00` |
| `MifareClassic`, another type | `03` | `00 00` |
| `MifareUltralight` | `03` | By `getType()`: `00 03` Ultralight, `00 3A` Ultralight C, `00 00` unknown |
| `NfcA` alone | `03` | `00 00` |
| `NfcB` alone | `07` | `00 00` |
| `NfcF` | `11` | `00 3B`, FeliCa |
| `NfcV` | `0B` | `00 00` |

- The name comes from Android's classification, which reads nothing more of the card: the phone
  sends the card no command of its own to tell its type. Android calls the Ultralight type "a
  hint" [S9]; a PC/SC reader may name the same card otherwise, having read more of it. The
  difference goes with the others in the protocol's list (§10.4 of version 1).
- The ATR is 20 bytes, the longest version 1's `atr` field allows.
- ApduStudio decodes it as it decodes any reader's, once its names follow PC/SC's tables (see
  [What ApduStudio already does](#what-apdustudio-already-does)).

### GET DATA

As in version 1, from `Tag.getId()`: `FF CA 00 00` gives a type A card's UID, a type B card's
PUPI, an NFC-F card's IDm, an NFC-V card's UID in the order the card sent it, least significant
byte first, as part 3 asks ("the first byte received will be at index zero") [S12].
`FF CA 01 00` gives `6A 81` for every storage card: none has an ATS.

The UID comes in the order a frame to the card carries it: an NFC-F frame carries the IDm after
its command code [S7], and an NFC-V frame that addresses one card carries its UID least
significant byte first. A library copies it as it is.

Part 3 gives GET DATA two values of P1. The facts Android gives at activation have none, yet a
library may need them: a FeliCa library computes its time limits from the PMm, an NFC-V library
reads the DSFID, and none can ask a card again for its ATQA, SAK or ATQB, Android refusing the
frames that would [S5] [S6]. So the phone answers values of P1 that are ApduStudio's own, `F0`
to `F8`, one per fact (see [Beyond PC/SC: the card's facts](#beyond-pcsc-the-cards-facts)).

- They serve every card on a phone, ISO-DEP cards too, with P2 `00` and the rules of version 1's
  §8.4 for Le (`6C xx`, `62 82`); a fact the card's technology doesn't have gives `6A 81`.
- They are proprietary: a PC/SC reader may answer these values otherwise, or `6B 00`. A library
  that uses them says so, and asks the card itself through any other reader.
- ApduStudio's decoder names them as the phone's, and the guard counts them as reading, as every
  GET DATA of class FF.

### Class FF on a storage card

| Command | `MifareUltralight` | `MifareClassic` | `NfcV` | `NfcA`, `NfcB`, `NfcF` alone |
|---|---|---|---|---|
| GET DATA | As above | As above | As above | As above |
| READ BINARY | P1-P2 a page. Le from 1 to 255: Le bytes from that page on, by as many `readPages` as needed, each giving 4 pages. Le `00`: 16 bytes, one `readPages`: part 3's "until the end" needs the memory's size, which this class doesn't give | P1-P2 a block: `readBlock`. Le `00` or 16: the block; Le from 1 to 15: its first Le bytes; more: `6C 10`. `69 82` if the phone hasn't authenticated the block's sector during this activation | P1-P2 a block. Le from 1 to 255: Le bytes from that block on, by as many blocks as needed. Le `00`: to the end of the memory, 256 bytes at most, as part 3 says | `6A 81` |
| UPDATE BINARY | P1-P2 a page, 4 bytes: `writePage`; other lengths `67 00` | P1-P2 a block, 16 bytes: `writeBlock`; `69 82` without the sector authenticated | P1-P2 a block, as many bytes as the card's blocks have; other lengths `67 00` | `6A 81` |
| LOAD KEYS | Card key, plain, volatile only; keys of 6 bytes, the length `MifareClassic` takes, numbers `00` to `0F`. A reader key `69 83`, encrypted `69 85`, non-volatile `69 87`, another length `69 89`, another number `69 88` | The same | The same | The same |
| GENERAL AUTHENTICATE | `6A 81` | `authenticateSectorWithKeyA` or `B`, by the key type, for the sector of the block given, with the key loaded under that number. Refused: `69 82`, security status not satisfied (part 3's table 3-14), as READ BINARY answers for a sector not authenticated; a block the card doesn't have: `65 81`; no key loaded under that number: `69 84`; a key type it doesn't know: `69 86` | `6A 81` | `6A 81` |
| TRANSPARENT EXCHANGE | Through `MifareUltralight.transceive`, raw NFC-A frames [S9] | `6A 81` (see below) | Through `NfcV.transceive` | Through the card's class |
| MANAGE SESSION | See [the pass-through](#the-pass-through) | The same | The same | The same |
| VERIFY, AUTHENTICATE (`FF 88`), INCREMENT / DECREMENT, SWITCH PROTOCOL, a vendor's command | `6A 81` | `6A 81` | `6A 81` | `6A 81` |
| A command of another class than FF | `68 00`, class not supported (part 3's table 3-7): the card takes no APDU | The same | The same | The same |

- **Errors.** What the phone knows it answers with part 3's status words, as above. When Android
  throws `IOException` with the card still there, the card may have refused the command with an
  answer that Android doesn't return as bytes, or the frame may have been lost; Android doesn't
  say which (not verified here). The phone answers `6F 00`, no precise diagnosis, instead of
  version 1's `failed`, so that a script reads a status word and the card stays connected. A card
  that left is `lost`, as in version 1.
- **MIFARE Classic after a refusal.** Android reconnects to the card after a failed
  authentication [S10], so the phone forgets the sectors it had authenticated: the next READ
  BINARY in another sector answers `69 82`. It is the same activation: no `card` message.
- **Increment and decrement** are left out: the value's byte order is "predefined by the card"
  [S13], so the phone would have to know the family's encoding to call Android's
  `increment(block, value)`.
- **Durations.** A class FF command that reaches the card reports Android's call in `us`; one the
  phone answers alone reports 0, as in version 1.
- **Time.** A command mapped onto `MifareUltralight`, `MifareClassic` or `NfcV` keeps Android's
  own limit for the class, as a frame does (see [the pass-through](#the-pass-through)), never
  more than the command's `timeout`.

### NFC-V's memory

Part 3 counts ISO/IEC 15693 cards among its storage cards, asks every reader that serves them
for READ BINARY and UPDATE BINARY, and has it map them onto the card's own commands
(§3.2.2.1.1) [S12]. ISO/IEC 15693-3 defines those commands for every maker's cards, so the app
follows two standards here and knows no family. What a card answers comes from two makers'
public documents [S16] [S17]: the text of ISO/IEC 15693-3 itself wasn't read, and is to be
before this is written, to check among others that the extended commands (`30`, `31`) and the
error `15` below are the standard's.

- **One block, one frame.** Read Single Block (`20`) and Write Single Block (`21`) carry the
  block's number in one byte; from block 256 on, their extended forms (`30`, `31`) carry it in
  two, least significant byte first [S16]. Reading several blocks takes as many frames: reading
  them in one is another optional command, for a later version if the time measured asks for it.
- **The request's flags are `22`**: the high data rate, and the card's UID in the frame, so that
  no other card in the field answers. No option flag, so a block's answer is its flags, then its
  data alone [S16].
- **The size of a block** is what the card answers, its flags removed. Before the first write of
  an activation, the phone reads the block to learn it: data of another length gets `67 00`, and
  nothing is written. When that read fails (a block protected in read, for one), its status word
  is the command's answer, and nothing is written either.
- **The end of the memory** is the first block the card says it doesn't have (error `10` [S16]).
  Le `00`: the bytes read, `90 00`. Le longer than what is left: the bytes read, `62 82`, end
  reached before Le bytes. The first block itself: `6A 82`.
- **Past block 255**, a card may not take the extended commands (error `01`), which alone doesn't
  say where its memory ends: it may hold more, that these commands don't reach. The phone then
  asks the card its number of blocks (Get System Information, `2B`, optional too), a byte that
  counts up to 256 [S16]. Given, it is the end of the memory, as above; not given, `6A 81`, with
  no data. A card's silence is never taken for the end.
- **256 bytes at most** per command: an extended Le that asks for more gets `67 00`. The limit is
  ApduStudio's, part 3 allowing up to 65,536 (§3.2.2.1.8): at one frame per block, more would
  keep the card and the person waiting, with nothing to show meanwhile. A script reads on from
  the next block.
- **The card's other errors** become part 3's status words (tables 3-7, 3-19 and 3-21), or
  ISO/IEC 7816-4's `6F 00`, no precise diagnosis, with no data, so that a memory read in part
  never passes for a whole one:

  | The card's error [S16] | The phone's answer |
  |---|---|
  | `01`, the command isn't supported: reading and writing blocks are optional for a card [S17] | `6A 81` |
  | `12`, the block is locked | `69 86` |
  | `13`, the block wasn't programmed | `65 81` |
  | `15`, the block is protected in read, if ISO/IEC 15693-3 defines it | `69 82` |
  | Any other, or no answer with the card still there | `6F 00` |

- **A write without an answer may have been done**: the script reads the block back. One maker's
  cards answer a write only with the option flag set, and after an end of frame that the reader
  sends apart [S17]; Android's page names no way to send one [S8]. Such a card is a case for
  the measurements below, then for the documentation if nothing can be done.
- **What stays with the pass-through**: locking a block, the AFI and the DSFID, a maker's own
  commands, passwords included.

Reading 8 bytes from block 0 of a card with blocks of 4 bytes, with made-up data:

```text
command   FF B0 00 00 08
frames    22 20 (UID) 00  ->  00 41 50 44 55
          22 20 (UID) 01  ->  00 01 02 03 04
answer    41 50 44 55 01 02 03 04 90 00
```

### The pass-through

The supplement's TRANSPARENT EXCHANGE [S15], restricted to what Android can do:

- **Accepted data objects**: a transceive data object (`95`), one per command, with the frame;
  before it, a timer object (`5F46`), which the supplement's own example uses as the time
  allowed for the answer (see Time, below); a Tx/Rx flag object (`90`) whose bits 0 to 3 are 0
  (CRC added and checked, parity as the protocol has it: Android does both), bit 4 either value
  (the frames below have no prologue to add or remove), and bits 5 to 15 are 0 (no vendor's
  flags; an NFC-V frame carries its own flags byte); a bit framing object (`91`, `92`) only with
  0, all bits valid. Any other, or another value: the generic error status with `6A 81` for that
  object, and nothing sent to the card.
- **What the frame holds**, as Android's classes take it [S5] to [S8]:

  | Technology | The frame in `95` | The answer in `97` |
  |---|---|---|
  | NFC-A, NFC-B | The command, whole bytes, without CRC | Without CRC |
  | NFC-F | From the length byte on: the length, the command code, the IDm, the parameters; no preamble, sync code or CRC | As Android gives it, without CRC |
  | NFC-V | From the flags byte on: the flags, the command code, the parameters; without CRC | Without CRC |
- **The call**: `transceive` of the class the phone holds for the card (`NfcA` or
  `MifareUltralight`, `NfcB`, `NfcF`, `NfcV`), with the frame as it came. The phone reads nothing
  in it.
- **The answer**: `C0 03 00 90 00`, then `97` with the card's answer as Android gives it (the CRC
  removed), then `90 00`. With `IOException` and the card still there: `C0 03`, the transceive
  object's number, `64 01`, "no answer from the card", then `90 00`, as in the supplement's
  example, the card staying connected; a card gone is `lost`.
- **Time**: a frame gets the time its family needs, not the command's `timeout`, which is made
  for APDUs (10 s by default) and would make every frame the card ignores cost as much. Without a
  timer object, the phone leaves Android's own limit for the class (618 ms for `NfcA` and 255 ms
  for `NfcF` on the Pixel 6, see [Measurements](#measurements)). With one longer than that limit,
  it sets `setTimeout` to the timer's value, rounded up to the millisecond, for `NfcA` and `NfcF`;
  `NfcB` and `NfcV` have no `setTimeout` [S6] [S8], so a timer object changes nothing there (see
  [What the specification changed](#what-the-specification-changed)). Either way, never more than
  the command's `timeout`. A library that knows its family (a FeliCa library from
  the PMm, say) gives the time; the phone knows none. The phone's own deadline (the protocol's
  §9.3) allows for Android's limit, which it can't read for `NfcB` and `NfcV`, so as not to take
  a slow card for a hung NFC service.
- **MANAGE SESSION**: start and end (`81`, `82`) are accepted; during the session the app leaves
  out its own presence check, as part 3's reader would [S15], while Android's go on. The version
  (`80`) gives the supplement's version the phone follows, `01 00 00`. The field off and on, a
  timer between them, and the parameters: `6A 81`.
- **SWITCH PROTOCOL** is refused (`6A 81`): Android activates a card once, in the technology the
  app connects, and connecting another class means another activation.
- **Not for MIFARE Classic**: on a phone that offers `MifareClassic`, its frames after an
  authentication are the controller's business; raw frames through `NfcA` would cross that
  state. The transparent exchange answers `6A 81` for such a card; one that a phone sees as
  `NfcA` alone goes through, and can't authenticate.
- **Not for ISO-DEP cards**: `6A 81`, as in version 1.

With made-up values: a frame `F0 41 50 44` to an NFC-V card, which answers `00 2A`:

```text
command   FF C2 00 01 06 95 04 F0 41 50 44 00
answer    C0 03 00 90 00 97 02 00 2A 90 00
```

The frame is a family's command, built by a JavaScript library that knows the family. ApduStudio
can help it without knowing any family: a function of its JavaScript API that wraps a frame in a
transparent exchange and unwraps the answer is PC/SC alone, and works the same through a PC/SC
reader that follows the supplement.

### Keys on the phone

- LOAD KEYS puts a key in the phone's memory under its number, as part 3 has a reader keep it
  (§3.2.2.1.4): it serves any number of authentications, and another key loaded under the same
  number replaces it. It stays for the link only: dropped when the link ends, when the app
  stops, and never written to the phone's storage or its log, as version 1 already requires of
  the exchanges.
- The phone shows each command's bytes (the protocol's §9.5), so a key loaded shows on its
  screen, as test PINs and keys show in the window: ApduStudio is for test cards.
- No reader keys, and no keys sent encrypted: the link is TLS already, and the phone has no
  secure storage for keys of a PC.

### Lengths

- A storage card's `max_command` is the longest class FF command the phone takes for it: the
  longest transparent exchange whose frame fits the class's `getMaxTransceiveLength`, the data
  object's header included. The phone parses those commands itself, so it takes their extended
  form, and says `extended` true.
- A new field, `max_frame`, gives the class's `getMaxTransceiveLength` itself, for showing and
  for libraries: 253 bytes for `NfcA` and `NfcB`, 255 for `NfcF` on the Pixel 6.

### On the PC

- **The reader model doesn't change.** A storage card is a card with an ATR; class FF commands go
  through `CardLink::transmit` as any APDU. Scripts and libraries see a reader, as through a PC/SC
  reader.
- **Its state**: `SCARD_STATE_PRESENT` with the ATR, where version 1's `other` gives
  `SCARD_STATE_MUTE`; a connection, T=1 as for an ISO-DEP card.
- **Lengths**: judged by the card's limits, from its `card` `in`, as version 1 already says, the
  words saying "the phone takes" rather than "sends" for a storage card.
- **The decoders**: PC/SC's names in the ATR's SS and NN; part 3's names for `FF 20`, `FF 88`,
  `FF C2` (by P2) and `FF 70`; the phone's GET DATA values (`F0` to `F8`), named as ApduStudio's
  own.
- **Through a PC/SC reader**: the same script reaches the same card through a PC/SC reader whose
  firmware maps the same commands. Readers differ there as they do for ISO-DEP cards: which
  commands they map, which supplement they follow, which names they give.

### What the specification changed

Writing version 2 of the protocol, on 2026-12-23, with the supplement's text at hand [S15]:

- **Version 1 isn't kept.** It was never released, so no phone or PC needs it: version 2 replaces
  it, and `card` `other` goes, every card found being served.
- **A timer is accepted for every class**, where this study refused it for `NfcB` and `NfcV`. A
  PC/SC reader waits next to nothing without one (302 µs), so a script written for a reader
  always gives one: refusing it would refuse the script. For the same reason a timer shorter than
  Android's own limit changes nothing: a script computes it for the card alone, and Android's
  limit counts the phone's own work too.
- **The end of an NFC-V card's memory**: the phone asks for the number of blocks after any error
  but `10`, and after a silence, not only past block 255. Cards differ in how they answer for a
  missing block. The number is a byte's, 256 at most: past block 255, the phone counts on a larger
  card leaving it out, as the ones read about do [S16]. That is to check in ISO/IEC 15693-3, and
  with a large card.
- **The flags object** (`90`) is taken with `00 00` only: the frames a phone sends have no
  prologue to leave out.
- **A MIFARE Classic card says itself which blocks it has**: `getBlockCount` is Android's guess
  from the card's type, and some cards have more. The app bounds a block's number at 255 only.
- **The app's own presence check** waits while a sector is authenticated or a transparent session
  is open: on Android, `isConnected()` asks the NFC service, which may speak to the card.
- **A command of several frames** that a Stop cuts gives no data, even if the card answered the
  frame under way: a part of the memory never passes for the whole.

## The guard

What each command does, and whether an agent sends it without the person's approval. Nothing here
changes `src/mcp/guard.rs`'s rules: what reads today reads, and nothing more.

| Command | Does | An agent's |
|---|---|---|
| GET DATA (`FF CA`) | Reads the card's identifier, or a fact of its activation (P1 `F0` to `F8`), which the phone already holds | Goes at once, as today |
| READ BINARY (`FF B0`) | Reads memory | Goes at once, as today. On a card that needs an authentication first, the authentication waited for approval |
| UPDATE BINARY (`FF D6`) | Writes memory, which a memory card may not let back (pages written once, lock bits) | Waits for approval |
| LOAD KEYS (`FF 82`) | Puts a key in the reader | Waits for approval |
| GENERAL AUTHENTICATE (`FF 86`), AUTHENTICATE (`FF 88`) | Authenticates; a family may count failures | Waits for approval |
| VERIFY (`FF 20`) | Presents a PIN, whose counter can block the card | Waits for approval |
| INCREMENT / DECREMENT (`FF C2 00 03`) | Writes a value | Waits for approval |
| TRANSPARENT EXCHANGE (`FF C2 00 01`) | Sends any frame: a read, a write, a lock, a password | Waits for approval, whatever the frame |
| MANAGE SESSION, SWITCH PROTOCOL (`FF C2 00 00`, `02`) | Change the reader's state | Wait for approval |
| A vendor's command (`FF 70`) | Anything | Waits for approval |

- **The cost.** An agent reading a FeliCa card through a phone waits for the person at every
  command, as the frame can't be judged without knowing the family. The person running a script,
  or `apdustudio-cli`, isn't asked: approval is for agents. An NFC-V card's blocks are read by
  READ BINARY, which goes at once, as through a PC/SC reader that maps it: the phone sends the
  card nothing but reads for it.
- **Not to do**: let a library declare a frame inside a transparent exchange as reading (the
  guard refuses any class FF declaration, rightly), or read the frame's command code in the core.
  `mcp --allow "FF C2"` would let an agent send any frame, writes included; the README should say
  so where it documents `--allow`.
- **Names for the approval**: "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01)", and the frame's bytes,
  so that the person sees what goes to the card; a library's decoder may name the frame, as it
  names a command of its class today.

## What version 1 and phase 2 must keep

Version 1, as approved, already leaves room: the phone polls all four technologies, `other`
carries each technology's identifiers from Android's public API, class FF is answered by the
phone in one place, and the ATR is the phone's to build. What the work now starting should keep:

### In the app

- **A card layer per technology.** Today's `CardChannel` is ISO-DEP's (`Technology` is NFC-A or
  NFC-B, with historical bytes, application data, protocol information), and `Discovered.Other`
  carries a display string. Phase 2's `other` carries the technology's fields as values, and the
  tag itself, so that version 2 adds channels beside `IsoDep` (`NfcA`, `NfcB`, `NfcF`, `NfcV`,
  `MifareUltralight`, `MifareClassic`) without reworking the card thread.
- **One card thread for every class.** The deadlines on each NFC call, `close()` from another
  thread to interrupt, and the reading of `TagLostException`, `IOException`,
  `SecurityException` and `IllegalStateException` hold for every `TagTechnology` [S3]: written
  once over it, not over `IsoDep`. The time limit is optional per class (`NfcB` and `NfcV` have
  none).
- **Class FF in one place.** `Pcsc.kt` answers every class FF command; version 2 adds a handler
  per kind of card there. The test that no class FF command reaches `IsoDep.transceive` stays.
- **The presence of an `other` card.** The phone must notice an `other` card leaving (the
  protocol's §8.2). `NfcAdapter.ignore` tells when a tag leaves, but every later exchange with it
  fails [S1]: phase 2 should check presence through the technology's own `connect()` and
  `isConnected()`, which version 2 then uses for commands.
- **The phone's limits** in `pair` and `hello` stay ISO-DEP's: a storage card's figures go only
  in its `card` message.
- **The screen** shows a card by its technology and identifiers, not only by an ATR and
  historical bytes: in version 2 an NFC-V card shows its UID and DSFID.
- **The higher-layer response** of a type B ISO-DEP card (`IsoDep.getHiLayerResponse()`) kept
  with the card's facts, to send in `hi_layer_response`.
- **No exchange kept, none in Android's log**, already required (the protocol's §12), covers
  LOAD KEYS.

### On the PC

- `reader::phone` takes the ATR as the phone gives it and derives no behaviour from `tech`: a
  card `in` with a storage card's ATR then works unchanged.
- The reader's state follows the message's `state`, not the technology.
- Lengths are judged by the activation's limits from `card` `in`, not the link's: today's
  `PhoneCard::transmit` uses the link's.
- Nothing assumes that a class FF command never reaches the card (its duration, its words).
- **"Card info"**: the facts of the `card` message, kept with the activation, shown and decoded
  by ISO/IEC 14443-3 (see [Beyond PC/SC](#beyond-pcsc-the-cards-facts)), rather than left to the
  log.
- Apart from the phone, on `main`: PC/SC's card names and standards in `src/decode/atr.rs`, the
  reference of class FF commands, and the names of `FF 20`, `FF 88`, `FF C2` and `FF 70` in the
  decoder and the guard (names only).

### In the protocol

Two optional fields, which version 1 takes without a new version (§7):

- `hi_layer_response` in `card` `in`, type B (see [Beyond PC/SC](#beyond-pcsc-the-cards-facts));
- the classes Android offers for the tag (`MifareClassic`, `MifareUltralight`), which tell the
  person whether this phone can reach a MIFARE Classic card's sectors.

## Measurements

On a Pixel 6, Android 17 (API level 37), on 2026-12-19, with a throwaway app built for the
purpose and uninstalled after. Reading only: the app turned reader mode on and waited for the
card; it sent the card nothing.

**Polling.** The card rests on the phone. The app turns reader mode off, then on with the flags
of one set of technologies (and `FLAG_READER_SKIP_NDEF_CHECK`, `FLAG_READER_NO_PLATFORM_SOUNDS`),
and measures from the call to `enableReaderMode` to `onTagDiscovered`; then a pause of 400 ms,
and the next set, in turn, 15 rounds (10 for the memory card). Medians, in ms, with the range
for A and B polled alone and for all four:

| Card | A, B | A, B, F | A, B, V | A, B, F, V |
|---|---|---|---|---|
| ISO-DEP, type A | 73.5 (69.3 to 79.9) | 97.9 | 82.5 | 106.3 (101.5 to 111.3) |
| ISO-DEP, type B | 54.6 (41.7 to 59.3) | 77.4 | 61.5 | 87.5 (73.8 to 95.0) |
| Memory card, type A | 77.2 (69.8 to 85.4) | 106.9 | 89.9 | 112.9 (106.4 to 119.3) |
| NFC-F card | Not found | 160.2 (147.4 to 172.5) | Not found | 171.2 (160.2 to 178.6) |

- **Polling NFC-F costs** 23 to 30 ms before a type A or B card is found, NFC-V 7 to 13 ms, both
  33 to 36 ms: about a third more. Every card was found in every round.
- The cost falls on A and B cards too: the controller seems to finish its round of every
  technology polled before it reports a card (our reading, which no page of Android's
  documents). A card laid while reader mode is on waits for the round in progress as well, so
  the figures give the order of the cost, not its exact value for a card laid by hand.
- **For version 1**, which polls all four: about 35 ms more before a card is reported, against a
  presence check once a second (§8.2 of the protocol) and the time a person takes to lay a card.
  Nothing to change.

**What Android says of each card**, before any command:

| Card | Classes listed | Facts |
|---|---|---|
| ISO-DEP, type A | `IsoDep`, `NfcA` | `NfcA`: a time limit of 618 ms until the app sets one, 253 bytes at most per frame |
| ISO-DEP, type B | `IsoDep`, `NfcB` | `NfcB`: 253 bytes at most per frame |
| Memory card, type A | `NfcA`, `MifareUltralight` | `MifareUltralight.getType()`: Ultralight, as the PC/SC reader named the same card (`00 03`); 618 ms and 253 bytes, for both classes |
| NFC-F card | `NfcF` | IDm of 8 bytes, PMm of 8, system code of 2; a time limit of 255 ms until the app sets one, 255 bytes at most per frame |

- The Pixel 6 declares the system feature `com.nxp.mifare`. No MIFARE Classic card was laid on
  it: whether its Android lists `MifareClassic` for one wasn't seen.
- No NFC-V card was at hand: NFC-V's figures are still to measure.

**A MIFARE Classic card, through version 2**, on 2026-12-23: a 1K card on a Pixel 11 Pro linked
over Wi-Fi, by scripts sending part 3's commands from the PC.

- Android lists `MifareClassic` for it, and the ATR names it as part 3 says.
- Its 16 sectors opened and its 64 blocks were read: about 25 ms a block and 20 to 50 ms an
  authentication, the link included. What was read is what another app had read of the same card,
  for the six sectors compared.
- **An authenticated sector stays so over a pause.** A block read 0, 1, 3 and 10 s after its
  authentication was answered each time, one try each, the app leaving out its own check as §8.5
  of the protocol says and Android's going on. Nothing to change.
- After an authentication the card refuses, the next one is answered: Android finds the card
  again by itself.
- A block written with its own bytes by UPDATE BINARY: `90 00` in 49 ms, and the same bytes read
  after, the sector authenticated once.

**A MIFARE Ultralight card**, the same day, on the same phone: its 16 pages read by four commands
of 16 bytes, 26 to 92 ms each, the check bytes of its UID right. A page written with its own
bytes: `90 00` in 54 ms, and the same bytes read after.

**An NFC-V card**, the same day, on the same phone: 52 blocks of 4 bytes.

- **The answer of `NfcV.transceive` begins with the card's flags**, as §8.6 of the protocol
  supposes: Get System Information, sent as a frame, came back with `00` before its data.
- The 208 bytes of its memory, asked by one READ BINARY with Le `00`, came in 757 ms, block by
  block: about 15 ms a block.
- At its end, it does what the protocol says: the last block is read; 16 bytes asked from the last
  block but one give 8 and `62 82`; the first block past the end gives `6A 82`.
- A block written with its own bytes by UPDATE BINARY: `90 00` in 89 ms, and the same bytes read
  after.

**An NFC-F card of the FeliCa family**, the same day, on the same phone, only read: a script's 79
frames, each in a transparent exchange with a timer of 300 ms, were all answered, 16 to 51 ms each
with the link, 2.5 s in all. They asked the card's systems, went through its services, and read a
block of each one open to all. The answer of `NfcF.transceive` begins with its length byte, as
§8.7 of the protocol supposes, and the ATR names the family.

## Options weighed

| Subject | Chosen | Set aside | Why |
|---|---|---|---|
| The pass-through's form | The supplement's transparent exchange | A command of ApduStudio's own | The supplement is public, in BER-TLV, and some PC/SC readers follow it, so a library works through both; a command of our own would be shorter, and known to no reader |
| NFC-V's memory | READ BINARY and UPDATE BINARY mapped onto ISO/IEC 15693-3's block commands | The pass-through only, this study's first choice | The phone stands for a PC/SC reader, and part 3 asks such a reader for both commands; the blocks are a standard's, not a family's; a script reads the same card alike through a phone and through a reader that maps them |
| Type A memory cards | Android's `MifareUltralight` and `MifareClassic` | The pass-through only | A MIFARE Classic card's sectors are out of reach without Android's authentication; Android builds the family's commands, not the app |
| Card facts | All of them: shown, decoded, and by GET DATA `F0` to `F8` | Only those no frame can ask for again (ATQA, SAK, ATQB); or none outside the window | The phone shows what a PC/SC reader hides, and ApduStudio is for looking at cards; a library that can ask the card still may. Values of our own, said proprietary, may mean something else through a PC/SC reader |
| A frame's time | Android's limit for the class, or the timer object | The command's `timeout`, as for an APDU | A card ignores many frames (an IDm or a UID that isn't its own); at 10 s each, a library that searches would wait minutes |
| The name in the ATR | Android's classification | Always `00 00`, leaving the naming to libraries | It costs the card no command, and ApduStudio's decoder names the card as through a PC/SC reader |
| Errors | Status words | Version 1's `failed` | A script reads a status word and goes on, the card still connected, as through a PC/SC reader |
| Increment and decrement | Left out | Mapped onto Android's `increment` and `decrement` | The value's encoding is the family's, which the phone would have to know |
| The guard | Unchanged | Counting some frames of a transparent exchange as reading | Judging a frame means knowing its family, which the core doesn't |

## Still to measure

NFC-V cards of other makers: what they answer for a block they don't have, and to a write;
Android's own time limit for `NfcB` and `NfcV`; what Android's presence checks send a memory card;
whether an authenticated MIFARE Classic sector outlives a pause on a phone of another maker too.

What a MIFARE Ultralight card does after a frame it refuses: it may go idle while Android's tag
object still looks connected, and the next commands then give `6F 00` until it is found again.

Past block 255 of an NFC-V card: what a card without the extended commands answers to `30` (error
`01`, another error, or nothing), and whether a card of more than 256 blocks leaves its number of
blocks out of Get System Information, as the ones read about do [S16]. Version 2 counts on it: a
card that said 256 instead would have its memory end there.

## Sources

Read on 2026-12-19; [S16] and [S17], and [S8] and [S12] again, on 2026-12-23.

- [S1] Android, [NfcAdapter](https://developer.android.com/reference/android/nfc/NfcAdapter): `enableReaderMode` and the `FLAG_READER_*` flags (API level 19), `setDiscoveryTechnology` and its `FLAG_READER_*` and `FLAG_LISTEN_*` constants (API level 35), `ignore` and `OnTagRemovedListener` (API level 24), the polling interval given there.
- [S2] Android, [Advanced NFC overview](https://developer.android.com/develop/connectivity/nfc/advanced-nfc): the supported and optional tag technologies.
- [S3] Android, [TagTechnology](https://developer.android.com/reference/android/nfc/tech/TagTechnology): the classes every phone provides and the optional ones, one connected at a time, `close()` cancelling calls in progress.
- [S4] Android, [Tag](https://developer.android.com/reference/android/nfc/Tag): `getTechList`, `getId`.
- [S5] Android, [NfcA](https://developer.android.com/reference/android/nfc/tech/NfcA).
- [S6] Android, [NfcB](https://developer.android.com/reference/android/nfc/tech/NfcB).
- [S7] Android, [NfcF](https://developer.android.com/reference/android/nfc/tech/NfcF).
- [S8] Android, [NfcV](https://developer.android.com/reference/android/nfc/tech/NfcV).
- [S9] Android, [MifareUltralight](https://developer.android.com/reference/android/nfc/tech/MifareUltralight).
- [S10] Android, [MifareClassic](https://developer.android.com/reference/android/nfc/tech/MifareClassic).
- [S11] Android, [IsoDep](https://developer.android.com/reference/android/nfc/tech/IsoDep).
- [S12] PC/SC Workgroup, [Part 3, Requirements for PC-Connected Interface Devices](https://pcscworkgroup.com/Download/Specifications/pcsc3_v2.01.09.pdf), revision 2.01.09 (June 2007): §3.1.3.2.1 (activation), §3.1.3.2.3.1 and §3.1.3.2.3.2 (tables 3-5 and 3-6, the ATRs), §3.1.3.3 (card events), §3.2.2.1 (storage cards, tables 3-7 to 3-21).
- [S13] PC/SC Workgroup, [Part 3, Amendment 1](https://pcscworkgroup.com/Download/Specifications/pcsc3_v2.01.09_amd1.pdf) (2011-06-03): key types, INCREMENT / DECREMENT VALUE, the vendor's command.
- [S14] PC/SC Workgroup, [Part 3, Supplemental Document](https://pcscworkgroup.com/Download/Specifications/pcsc3_v2.01.09_sup.pdf), revision 2.01.09 (June 2013): PC/SC's RID, the standard byte (table 2), the card names (table 3).
- [S15] PC/SC Workgroup, [Part 3, Supplemental Document for Contactless ICCs](https://pcscworkgroup.com/Download/Specifications/pcsc3_v2.02.00_sup2.pdf), revision 2.02.00 (April 2010): MANAGE SESSION, TRANSPARENT EXCHANGE, SWITCH PROTOCOL, the generic error status.
- [S16] STMicroelectronics, [ST25DV04K, ST25DV16K, ST25DV64K](https://www.st.com/resource/en/datasheet/st25dv04k.pdf), DS10925 revision 12: the request flags (tables 94 and 95), the error codes (§7.4.8), the block commands (§7.6.6 to §7.6.9), Get System Info (§7.6.22).
- [S17] Texas Instruments, [Tag-it HF-I Transponder IC TMS37112](https://www.ti.com/lit/ug/scbu011/scbu011.pdf), SCBU011 (July 2005), §1.6: the commands ISO/IEC 15693 makes mandatory and optional, the option flag of a write.
- The [phone link](../phone-link.md), version 1, and [the smartphone study](smartphone.md).
- ISO/IEC 14443-3 (types A and B, activation), ISO/IEC 15693-3 (NFC-V), JIS X 6319-4 (NFC-F, the FeliCa family): named for what the cards are; what this study says of their frames comes from Android's pages above and, for NFC-V, from [S16] and [S17].
