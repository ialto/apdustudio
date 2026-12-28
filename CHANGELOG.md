# Changelog

What changes from one version of ApduStudio to the next. Each version's section is also its
release's notes on GitHub. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow
[Semantic Versioning](https://semver.org/): a new feature raises the minor number, fixes alone
the patch number, and a change that breaks scripts, the settings file or the command line the
major number.

## [Unreleased]

### Added

- **A phone as a contactless reader.** With ApduStudio for Android, a phone with NFC becomes a
  contactless reader over the local network: hold the card against its back. The phone is listed
  after the PC/SC readers, as `Phone Pixel 6 (NFC)`, in the window, in `apdustudio-cli` and for
  agents alike, and passes your commands to the card as a USB reader does, the card's ATR built
  as PC/SC part 3 builds it. The README's section on phones tells it all, and `docs/phone-link.md`
  the protocol between them.
  - **Pairing, once for each phone.** **Pair a phone...** in the new **Phones...** dialog, or
    `apdustudio-cli phone pair`, shows a QR code for the app to scan, then asks you to pair the
    phone only if its screen shows the value ApduStudio shows: a device that read the code over
    your shoulder shows another. `phone list`, `phone forget` and `phone new-identity` follow. The
    settings keep the paired phones (`[phones]`), with the days each paired and last linked, and
    the port (`phone_port`, 7816); ApduStudio's key is kept apart, for you alone (on Windows in
    `%LOCALAPPDATA%\ApduStudio`, encrypted by DPAPI).
  - **Listening only when you say so.** Tick **Listen for the paired phones** in the Phones
    dialog, or give `--phones` to `apdustudio-cli readers`, `send` or `run`; listening stops when
    ApduStudio closes. It listens only on the local IPv4 addresses of this PC's Wi-Fi and
    Ethernet adapters, named beside **Phones...** (`Wi-Fi 192.168.1.20`), not a VPN's tunnel or
    a virtual machine's (a TAP-based VPN's adapter passes as Ethernet: the window and the
    terminal say so beside it), and lets only a paired phone past its TLS 1.3 handshake.
  - **What happens is told.** The exchanges tell each link and where it came in ("Pixel 6 linked
    over Wi-Fi 192.168.1.20: its reader is ready."), its end and why, and each change of the
    phone's reader; a card on the phone is told removed as the reader goes, and put in as it
    comes back. While the phone is away, its connection waits, as the top line says, and goes on
    if the phone comes back with the same card. A phone's errors have the codes a PC/SC reader
    gives, with words that say what to do.
  - **Where a phone differs from a USB reader.** It refuses Power down and CCID escape commands,
    saying why: the window's Disconnect resets the card instead, and an agent's escape command is
    refused before you are asked. A command gives the card 10 s, or the time set in the Phones
    dialog (`phone_timeout`), and Stop or Esc stops it on the phone. The phone answers GET DATA
    itself, with values of its own beyond part 3's (P1 `F0` to `F8`: the ATQA, the SAK, the
    PMm...), and refuses any other class FF command to an ISO-DEP card with `6A 81`.
  - **Storage cards too.** A card that doesn't follow ISO/IEC 14443-4 (MIFARE Ultralight or
    Classic, of the FeliCa family, an ISO/IEC 15693 tag, an NFC-A or NFC-B memory card) is
    present with the ATR PC/SC part 3 builds for a storage card, and takes PC/SC's class FF
    commands, which the phone carries out as a USB reader's firmware does: READ BINARY and
    UPDATE BINARY of pages or blocks, LOAD KEYS and GENERAL AUTHENTICATE, and the transparent
    exchange of PC/SC's supplement for contactless cards (`FF C2 00 01`), which carries a frame
    of the card's family as it is. ApduStudio makes none of them up: they come from your
    commands, scripts and libraries. A command longer than the phone takes for the card is
    refused before it goes, in its words.
  - **The phone shows each command:** its name, whether it only reads, who sent it (you, a script
    or an agent, and whether you approved it), and its exchange's number, which the window now
    shows under each exchange's time (`#12`).
  - **Agents** reach a phone through the window only, their commands to it waiting for the same
    approval as to any reader; `apdustudio-cli mcp` alone lists no phone and opens no port.
  - `--demo` adds a simulated phone holding a contactless card, `Phone Demo (NFC)`, after the
    card's and the SAM's readers, and a second holding a storage card, `Phone Demo 2 (NFC)`; `--show phones`, `--show pairing` and `--show card-info` open
    the Phones dialog, a sample of the pairing's code, or the demo phone's Card info at start.
- **Card info**, beside Reader info, takes the place of UID. Through a PC/SC reader it shows the
  connected card's ATR and sends GET DATA for its UID, as UID did. Through a phone it shows what
  the phone told of the card as it found it, decoded by ISO/IEC 14443-3: a type A card's UID,
  ATQA and SAK; a type B card's PUPI, application data and protocol information; an NFC-F or
  NFC-V card's own values; for a storage card, the longest command the phone takes for it and
  the longest frame it sends it. It sends nothing, and needs no connection. The log keeps it.
- **What a phone told of the card, for scripts and agents.** `reader().contactless` gives what
  the phone told of the connection's card as it found it: its technology (`NFC-A`, `NFC-B`,
  `NFC-F`, `NFC-V`), whether it is a storage card, its identifier, and its technology's values
  (the ATQA and SAK, a type B card's application data and protocol information, the PMm and
  system code, the DSFID and response flags, the historical bytes or the higher-layer response,
  the classes Android offers for it); `null` through a PC/SC reader. `decode.contactless`
  decodes them as Card info does. An agent's `readers` tells them for each phone's card, with
  no connection, and `connect` for the card it connects to. Nothing is sent to the card for
  them, and nothing is asked. `examples/js/card-family.js` says what kind of card is on a phone
  from them.
- The approval of an agent's command names the reader it goes to, and what you allow for the
  session holds for that card in that reader: it ends once the card is taken out, or activated
  again on a phone.

### Changed

- The exchanges show the local time of day, `11:13:05.123`, where they showed the time since the
  window opened, which read as a clock time after a night (`12:09:21.204` at 11:13) and stopped
  while the PC slept on Linux. A line with the day, `Sunday 20 December 2026`, comes before the
  session's first entry and before the first of each new day, in the list and in what Copy and
  Save... write as text; the detail gives the day on its time's hover. The JSON lines and the
  `exchanges` tool have no time, as before.
- **Run** connects again when the connection's card was taken out, changed or activated again
  on a phone, and a card is in the reader, as **Reconnect** does, the same way, then runs. It
  stopped at its first command with `SCARD_W_REMOVED_CARD`, a card in the reader, and a
  JavaScript run's `reader()` could give the card before's ATR. It asks the reader how the
  connection stands as it starts, so a change the window hadn't looked at yet counts too. The
  exchanges say it before the run, with the card's ATR, and whether it is another card; with no
  card in the reader, the run doesn't start, and says to put one in. Only before the first
  command: a card lost during a run stops it, as before. A command sent alone (**Send**,
  **Step**) and an agent's don't connect again, since they may count on what the card held, and
  what an agent was allowed for the session ends when Run connects again.
- Readers' state, Card state and Reader info are each one line in the exchanges, as Card info
  is ("Reader info, ApduStudio Demo Reader 0: 6 standard attributes, 1 PC/SC part 10
  feature."), where they were blocks of text, their values not lined up. The detail opens on
  what they read, in columns: each reader's state with its flags, the card's state, status,
  protocol and ATR, the reader's attributes, and its PC/SC part 10 features each with its entry
  of the reader's list; the ATRs are decoded below, as before. Copy, Save... and Find hold these
  fields too, under the line.

### Fixed

- An agent's client that gives the agent a tool's structured part alone (`structuredContent`),
  when there is one, hid most of what ApduStudio answered: `run` gave there only its exit code,
  not its exchanges, messages, checks and summary, nor the script's error; `eval` only its
  value; `send` neither the follow-up of 61xx and 6Cxx, nor the decoding, nor why no answer
  came; `connect` neither the protocol nor the ATR decoded. The structured part now holds what
  the text says, the lines as objects (`lines`), and the words the text adds in `notes`: a
  connection made on the way, a time limit passed, a command a reader hasn't answered, the
  window open or closed. The text doesn't change. The README says what each tool gives there.
- A minimized window served no agent: a call waited, without an answer, until the window was
  opened again (26 minutes for an `exchanges`, once). eframe draws nothing for a window that
  doesn't show, and the window did all its work as it drew. That work goes on now whether the
  window shows or not, within about a tenth of a second (eframe's pace for a hidden window): the
  agents' calls, the phones, a run, the looks at the reader and the log. A question for the
  person (an agent's approval, a phone that asks to pair, a script's form) flashes the window's
  taskbar button when the window isn't in front, until they come to it; the window stays where
  it is. Closed from the taskbar while minimized with unsaved changes, the window closed without
  asking: it opens now to ask.
- An agent's command approved after its call ended went to the card. An agent's `run`, with a
  time limit of 240 seconds, asked to approve an UPDATE BINARY while nobody was at the window:
  the call passed its limit and didn't end, the approval stayed, and approved ten minutes later,
  the command went to the reader. Now:
  - the time the person takes to answer an approval doesn't count in the call's time limit,
    which is the card's: the clock stops while an approval shows (`send` asked before its clock
    started already; `run` and `eval` ask on the way);
  - an approval waits for the person 10 minutes at most: then it goes, nothing is sent, the
    agent reads why and to call again once they are there, and the exchanges say it. The
    client's cancel still withdraws it at once, and so does the time limit of a call that came
    as the approval was asked;
  - whatever happens, a command or an escape command of a call already stopped, or past its time
    limit, doesn't go: each reader's connection looks just before the command goes, and says
    "Not sent". This holds for every stop: Esc or Stop in the window, or `run --timeout`, before
    the reader got the command, keeps it from going too.
- A run went on after its connection was lost. With the card taken away at the 83rd of 300
  iterations, each of the 435 commands that followed failed at once with `SCARD_W_REMOVED_CARD`,
  and the exchanges didn't tell the card's leaving among the run's. A run now stops at the first
  command whose error ends the connection: the card taken out, reset or left without power, the
  reader or the smart card service gone, the system shutting down or logging off. The report
  says why and to connect again; in the window, Reconnect, then Run again. A JavaScript script
  already stopped at that command, unless it caught the `ExchangeError`.
- The window didn't look at the reader during a run: a card taken out while a script's form
  waited on you was told only by the next command's error, and not at all when it was back by
  the next look. It looks between a run's commands now, and a card taken out and put back
  between two looks is told, with Reconnect offered, by the count of cards in and out the reader
  keeps (PC/SC's event count).
- The top line said "Connected" with a green dot after the connected card was taken out, until
  the next connection. It now reads "Connection lost · the card is gone" in amber, its ATR
  greyed, beside Reconnect.
- A long answer's line in the exchanges was cut at the pane's edge before its time and its
  check: a 256-byte answer that failed its check looked passed. The time and the check now stay
  in view: the bytes give way first, to whole bytes and their count ("6F 0E 84 06 … (18
  bytes)"), then the status word's meaning, then the check's end, cut with "…". A command that
  got no answer tells its time first, near its "<", as an answer does. A long note, and why a
  command got no answer, wrap within the list, where they were cut at the window's edge.
- An agent's call through the window waited for you without a limit or a word: behind a
  script's form, a dialog, even About, the agent heard nothing for minutes. Now:
  - while the window waits for your answer (a script's form or question, a wait for a card), a
    call that needs the card is answered at once that it didn't start, and why;
  - while your run or command goes on, it waits up to 5 seconds, then is answered the same;
  - `readers`, `exchanges`, `describe` and `reference` go meanwhile, and About holds nothing;
  - the exchanges tell you each call that didn't start, and the status bar names a call that
    waits.

  An approval the agent's call asks shows in front of About. The MCP server's instructions say
  so.
- In the window, an agent's call took the late answer of a command you had stopped waiting for:
  the agent was told of a command it hadn't sent, as if it were its own, and the window said
  only that the reader was free again. The agent is now told only of the commands its calls
  sent (`readers` still marks busy a reader your command keeps), and the window tells you your
  command's answer.
- A stop that came while the JavaScript console's engine was starting was forgotten: Esc at once
  on the session's first entry, or an agent's `eval` cancelled as soon as it came, left a loop
  running for good. The stop now ends the entry it came for, whenever it comes.
- The window's layout at its smallest size: rows ran past their panes, with nothing to show it
  (Disconnect, Card info and **?** out of reach, a long reader's name pushing both bars off), and
  the Decoders window, an agent's approval of a script and the help hid what was below their
  fold or ran it together. Each row now takes its pane's width, a long name cut with "…" and
  whole on hover, the lists take the height the screen has and scroll within it, and an
  approval says how many commands it holds, and of which kinds.
- The detail of a contactless storage card's ATR follows tables 2 and 3 of PC/SC part 3's
  supplemental document:
  - Jewel (`00 2F`), Topaz (`00 30`) and FeliCa (`00 3B`) are named by PC/SC's numbers. The
    detail used to name numbers that aren't PC/SC's, and now says they aren't in its table.
  - `00 00` and SS `00` read "no information given".
  - SS `0D` to `10` (synchronous contact cards, ISO/IEC 7816-10) and `40` (low-frequency cards)
    are named.
  - A name of PC/SC's table that ApduStudio doesn't give says so.
  - The four reserved bytes are checked to be zero.
- Class FF commands are named by the document that defines them. The detail used to say "PC/SC
  part 3 supplement" for GET DATA, LOAD KEYS, GENERAL AUTHENTICATE, READ BINARY and UPDATE
  BINARY, which are part 3's own. These now have names, where the detail said "Not a PC/SC
  part 3 command" and the window's approval "a command FF xx":
  - part 3's VERIFY (`FF 20`) and obsolete AUTHENTICATE (`FF 88`);
  - MANAGE SESSION, TRANSPARENT EXCHANGE and SWITCH PROTOCOL (`FF C2` by P2), from part 3's
    supplemental document for contactless ICCs;
  - INCREMENT / DECREMENT VALUE (`FF C2 00 03`) and a reader maker's command (`FF 70`), from
    part 3's amendment 1.

  The data objects of `FF C2` and of its answer are named too, in the detail: the start and end
  of a session, the version, the timer, the flags, the bit framing, the frame (`95`), the
  generic error status that begins the answer (`C0 03`, its object and its status word), the
  response status and the card's answer (`97`). What an agent may send without your approval
  doesn't change: the README says that `mcp --allow "FF C2"` would let any frame go.
- An agent's approval showed a long command's first 16 bytes, the rest on hover only: the last 5
  bytes of a 16-byte block's UPDATE BINARY, say. It shows each command whole now, 16 bytes to a
  line, and scrolls beyond the window's height. A transparent exchange's shows every frame the
  card would get, whatever its P1, and its data whole, said so, when they don't all read as
  BER-TLV objects; its refusal names the frames to the agent.
- **Allow ... for the session** of an `FF C2` command allowed every `FF C2` command, whatever its
  P1 and P2, while its button named one. Its P1 and P2 count too now: MANAGE SESSION,
  INCREMENT / DECREMENT VALUE and the transparent exchange are each asked on their own. The
  transparent exchange's button and tooltip say that every frame would go, writes included.
- **Allow ... for the session** went to the card there when the person answered, not to the one
  the approval was asked for. A card of the same product laid on the phone while the approval
  showed was allowed in its place; on a PC/SC reader, whose look at the card waits while an
  approval shows, so was another card of the same ATR put in meanwhile. The allowance now holds
  for the card there when the approval was asked, over its connection: a card laid on the phone
  meanwhile isn't allowed for the session, and the exchanges say so; another card in a PC/SC
  reader needs a connection of its own, which asks again. A new connection to the same card
  asks again too.
- Smaller flaws:
  - bytes longer than their column (a 13-byte ATR) pushed their field's name out of it in the
    text Copy detail writes, in the trees a script or a decoder adds to a run's report, and in
    the agents' decodings: they are on a line of their own now;
  - Reader info's title names its calls (SCardGetAttrib, SCardControl), as the other readings
    do, and the bytes after a malformed entry of the PC/SC part 10 features' list are shown as
    they are, where they were dropped;
  - an exchange's detail says why it failed first, under its number, rather than below the
    command's table and the answer; one with no time no longer shows a lone "-";
  - the script's expected answers, the command line's hints, a parameter's hex default and, in
    the help, what you type (an option, a file's name, a function, a terminal command, `pcscd`)
    are in monospace, and the parts of the window no longer are; an expected answer and its
    description share their line, the shorter keeping its whole width, a long answer giving
    way in its middle, its status word kept;
  - a long message on the status line shows its first sentence and "(see the exchanges)", where
    its advice was cut;
  - "3 readers found.", where it said "3 reader(s) found."; "Disconnected (power down)", in the
    menu's words, where it said "(PowerDown)";
  - a card gone says to put it back, then Reconnect, the button's word; with no reader at all
    the top line says "No reader: plug one in, or use a phone (Phones...)"; the smart card
    service's message names the Windows service; the share and protocol choices are dimmed
    while there is no service;
  - the log's question answers "Add to it", "Start again" and "Cancel", where it answered Yes
    and No;
  - a script's second reader is "Reader for "sam"", in the window and the terminal;
  - the end of an agent's run says "1 command", and its warnings only when it has some, as the
    end of yours does;
  - About writes "Windows (x86_64)", sets only paths in monospace, and cuts a long one from its
    start, the whole of it on hover.

## [1.4.0] - 2026-12-19

### Added

- The MCP server's `send` has a `timeout`, 60 seconds by default, as `run` and `eval` have.

### Fixed

- A reader that doesn't answer a command held every call behind it: a contactless reader kept
  one waiting 19 minutes, until its card was taken out, through `eval`'s time limit and the
  client's cancel, and the next `readers` waited too. PC/SC documents no way to end that wait,
  so ApduStudio stops waiting now when the call passes its time limit, when the client cancels
  it, or with Esc or Stop on an agent's call in the window, and `apdustudio-cli run --timeout`
  does the same. The agent is told which reader hasn't answered which command and what ends it
  (taking the card out, or unplugging the reader). Until the reader answers, the calls that
  need it say it is busy, `readers` marks it busy, `exchanges`, `describe` and `reference`
  answer, and `connect` can choose another reader; the reader's late answer is told with the
  next call.
- The detail read the last historical byte of a type B contactless card's ATR as "MBLI and
  CID", but PC/SC part 3 has the reader put only the MBLI there, its low nibble reserved (0):
  the detail says "MBLI" now. Eight historical bytes with another value in that nibble don't
  follow the type B layout, and they are read as a type A card's, from its ATS.
- In the window, Stop or Esc waited for a command the reader doesn't answer, as long as the
  reader took: the run, the console's entry, or a command sent from the command line held the
  window until the card was taken out. They give it up now half a second after Stop or Esc, as
  an agent's call does, and the window says which reader hasn't answered which command and what
  ends it (taking the card out, or unplugging the reader). Until the reader answers, what needs
  it says it is busy, Readers' state marks it busy, a run doesn't start on it, and the
  connection stays; the reader's late answer is told. A command that waits a second says in
  the status bar that Esc stops waiting.
- `THIRD-PARTY-NOTICES.txt` left out 125 crates built for Linux or macOS (the window's Wayland,
  X11, D-Bus and AppKit layers, among others), listed 21 that no system builds, and gave no
  licence text to the crates whose package holds none but which are offered under MIT or
  Apache-2.0. It now lists the 336 crates the three systems build, as `cargo tree` gives them,
  with their licences' texts. The archives of 1.3.0, and those 1.4.0 was first published with
  on 2026-12-19, lacked them; 1.4.0's were built again.

## [1.3.0] - 2026-12-13

### Added

- `TextEncoder` and `TextDecoder` in scripts and the console, for UTF-8, as on the web: code
  written for the web, and agents, reach for them before `fromText` and `toText`.

### Fixed

- At the window's narrowest, a contactless card's long ATR ran under the buttons on its right
  (Readers' state, Card state): it is cut short with "...", and shows whole on hover.
- An agent's approval named PC/SC's commands to the reader (class FF) "a command FF D6": it
  says "PC/SC UPDATE BINARY (FF D6)" now, as for GET DATA, READ BINARY, LOAD KEYS and GENERAL
  AUTHENTICATE, and so does the button that allows one for the session.
- In the console and the MCP server's `eval`, a `let` or `const` declared again in a later
  entry failed with a bare "redeclaration of": the error says why now (the console keeps each
  entry's names) and what to do, and `eval`'s description tells agents.

## [1.2.2] - 2026-12-13

### Changed

- The Linux and macOS archives hold one folder, named as the archive (`ApduStudio-linux-x64`,
  `ApduStudio-macos-arm64`), so that unpacking them doesn't scatter their files in the current
  folder: a script that unpacks one and starts `./ApduStudio` starts
  `./ApduStudio-linux-x64/ApduStudio` instead. The Windows zip is as before, as Windows makes
  the folder when it unzips. On macOS, the quarantine is removed from the whole folder:
  `xattr -dr com.apple.quarantine ApduStudio-macos-arm64`.

## [1.2.1] - 2026-12-13

### Fixed

- The archives hold the whole `examples` folder: 1.2.0's had neither `examples/first-steps.apdu`,
  which the README and the site start with, nor the example library `examples/js/lib/demo`,
  without which `examples/js/use-library.js` can't run.

### Changed

- The first steps start with your own reader: the README's Try it lists the readers with
  `apdustudio-cli readers`, connects and reads the ATR decoded, then sends a command that only
  reads; the demo comes after, with `examples/first-steps.apdu`, which passes. The help's
  overview (F1) says the same.
- The README's Download section links the latest release's files.

## [1.2.0] - 2026-12-12

### Added

- JavaScript scripts (`.js`), for sequences that must be computed: cryptograms, secure
  messaging, loops, decisions on the card's answers. They run in QuickJS, on a thread of their
  own, with synchronous calls, in the window and in `apdustudio-cli` alike. The reference is
  `docs/js-api.md`; `examples/js/` holds examples that run with `--demo`.
  - `apdustudio`: bytes (hex, numbers, base64, BigInt, UTF-8 text), BER-TLV, commands (`apdu()`,
    short or extended), the connected card (`reader().send()`, `control()` for CCID escape
    commands), steps, and checks in Jest's style (`expect`, `expect.soft`, `expect(fn).toThrow()`,
    `.expect()` and `.check()` on an answer). The report and the log count the checks ("Checks:
    19, 19 passed, 0 failed"); a failed check fails the run.
  - `apdustudio/crypto`: random bytes, DES, TDES and AES (ECB, CBC), padding, CMAC, ISO/IEC
    9797-1 MACs (algorithms 1 and 3), SHA-1 to SHA-512, HMAC. RSA: key generation, the raw
    operation (for EMV's certificates), PKCS#1 v1.5 and PSS signatures, OAEP. Elliptic curves
    (NIST P-256, P-384, P-521, brainpoolP256r1 and brainpoolP384r1): key generation, ECDH, ECDSA,
    the points' arithmetic (for PACE). Keys in SPKI and PKCS#8.
  - `apdustudio/ui`: parameters (`export const params`) asked in a form before the run;
    `prompt`, `confirm`, `choose`, `form` and `progress` during it; `show()` shows bytes, a tree
    or a table in the detail.
  - `apdustudio/fs`: files, with permissions on Deno's model: a script reads in its folder, the
    library folders and its output folder (`out/` beside it), and writes in its output folder;
    elsewhere, the window asks, and `apdustudio-cli` needs `--allow-read` or `--allow-write`.
  - `console`: messages in the exchanges and the report, bytes in hex.
  - Errors name their file, line and column; **Open in** goes there, in the editor chosen in
    the Script panel, else Visual Studio Code, else Notepad (TextEdit on macOS); never in
    Windows' own action for `.js` files, which runs them.
- Libraries: modules imported from the folders set in the Script panel (kept in the settings,
  which `apdustudio-cli` reads too) or given with `--lib`.
  An example library, `examples/js/lib/demo/`, for the demo card: a module of its commands, a tag
  dictionary, a registered decoder and a reading command declared in `apdustudio.json`;
  `examples/js/use-library.js` imports it.
- Several readers in a script: `meta.readers` names them by alias (`["card", "sam"]`), the first
  being the connected card, and `reader("sam")` gives one. **Run** asks the reader of each alias
  with the parameters (the choice is kept), `apdustudio-cli run` takes `--reader ALIAS=R`. A
  reader's `reconnect()` and `disconnect()`; `control(command, code)` chooses the control code
  of a CCID escape command. `--demo` has a second reader holding a SAM.
- Decoded structures, down to the bit: `Bits` and `BitWriter` read and write bit strings field by
  field; `send(command, { decode })` attaches the tree a function decodes from the answer to the
  exchange (the detail shows it, **Copy detail**, the report, the log and `--json` write it);
  `send(command, { plain })` names the clear command that secure messaging wraps;
  `apdustudio/decode` gives ApduStudio's own decoders as the same trees, and `tlv()` takes a
  library's tag dictionary.
- Registered decoders: JavaScript modules that decode every exchange, also those typed by hand
  or sent by a `.apdu` script, knowing the application and the file last selected. **Decoders**,
  above the exchanges, adds, removes and reloads them, and sets the library folders.
- A JavaScript console in the window: the command line's **JS** mode evaluates JavaScript with
  the connected card, the API's functions as globals. Its entries, their values and their
  `console` lines show in the exchanges between the commands they sent; its variables last
  until **Reset**; `await` and `import(...)` work at the top level; Esc stops an entry.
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
    and those the libraries declare in `apdustudio.json` once the person trusts them. The
    window asks the person for the others: this command, its CLA and INS for the session, or
    none. Without the window, `--allow "80 60"` lets the commands of a pattern go too (a
    session no one watches, a test bench), `--dangerously-allow-all-commands` every command.
    The server's instructions tell the agent what goes without the person's approval, as the
    server was started: with `--dangerously-allow-all-commands`, that nothing stops a command
    that writes, verifies a PIN or authenticates.
  - `--no-window` serves the agent without the window, as `--demo` does. A window started with
    `--demo` serves no agent: the person's agents stay on the card.
  - Four task prompts, served over MCP and shown in the help with a Copy button: explore a
    card, write a library, write a test script, explain an exchange.
  - `ApduStudio --demo --show approval` shows the approval an agent's VERIFY asks, to look at it
    or capture it (nothing is sent).
  - The README shows the setup of Claude Code, Gemini CLI, Antigravity CLI, Codex CLI, VS Code
    and Claude Desktop.
- `apdustudio-cli`:
  - `run`: `--param`, `--out`, `--allow-read`, `--allow-write` and `--no-input` for JavaScript
    scripts; `--json` (the run as JSON lines), `--timeout`, `--watch` (run again at each save),
    `--lib`, `--decoder MODULE` and `--no-decoders` for both kinds of scripts.
  - `send "00 A4 00 00 02 3F 00"`: commands typed in hex, one per argument, sent and judged as a
    `.apdu` script's, with the options of `run`.
  - `init [DIR] [--lib DIR]` writes `apdustudio.d.ts` and `jsconfig.json`, so an editor
    completes and checks scripts and the libraries' modules they import.
  - `readers --json` lists the readers as JSON lines.
  - Exit code 3: a JavaScript script stopped on an error of its own (an exception, a question
    with no answer, the time limit).
- The window keeps, from one session to the next, the command line's history, the CCID escape
  field's, the chosen reader and the recent scripts (a list beside **Open...**). **Save...**
  beside **Copy** writes the exchanges shown in a file, as text or as JSON lines; **Add to
  script**, in the detail, makes an exchange a row of the script; **...** beside the log file
  chooses where Start log writes (kept).
- The detail: a decoded field's bit fields say where they lie ("bits 12 to 25"); hovering a
  field's row lights its bytes up in the dump.
- The help's examples have a Copy button.
- The README starts with "Try it": the demo in the window, then a JavaScript script in a
  terminal, without a reader. What it leaves to contributors (the code, the tests, the checks,
  publishing a release) is in `CONTRIBUTING.md`. The release archives hold the examples.
- `examples/first-steps.apdu`, a run of the demo card where every command passes: the README's
  picture. The README's CI job runs on the test bench's machine, whose runner reaches the
  readers: a hosted runner has none.

### Changed

- `ApduStudio --help` and `--version` open the help and About, and an option the window doesn't
  know is said in the exchanges, where the window opened without a word (and took `/?` for a
  file to open).
- When an answer isn't the expected one, the report and the log say what the card's status word
  means if it isn't a success: "byte 1 is 6A, expected 90 (SW 6A83: Record not found)". **Step**
  and **Transmit** in the window judge and word it as a run does (they wrote "expected 9000:
  byte 1 is 6A, expected 90").
- A `.apdu` run stops on any unexpected answer that counts tries (`63Cx`, `69 83`), whatever the
  command, and on a failed VERIFY with INS `21`: it stopped on a failed VERIFY of class `0x` and
  INS `20` only, so a proprietary VERIFY or an authentication could block a card over several
  iterations. As before, the stop isn't a failure: the run can end with code 0, having sent
  fewer commands.
- A reader that no name or number matches lists the readers with their numbers; several that
  match are listed too.
- The demo card answers SELECT with Le, GET RESPONSE after its `61 05`, and VERIFY with any PIN
  (`63 C2`, two tries left, never fewer), where they got `6D 00` (one PIN only was answered).
  The README says what it knows, and `demo.apdu` which steps fail on purpose.
- The exchanges and their copy name a CCID escape command's channel `reader`, as `.apdu`
  scripts, the report and the log do (it was `escape`). The window's log gives the protocol the
  connection got ("Connected to R (Shared, protocol T1)"), not the one asked for ("Shared,
  Any"). The help says why the window powers the card down on disconnect.
- A `.apdu` run in the window sends as many commands a frame as fit in 8 ms, where it sent one
  (about 60 a second, whatever the card); the window no longer keeps a run's whole report,
  which it writes as it goes.
- The detail reads the answer to GET DATA as BER-TLV when it is the object P1-P2 asked for,
  even when ISO/IEC 7816-4 doesn't name its tag.
- Windows' release is an archive, `ApduStudio-windows-x64.zip`, with `ApduStudio.exe` and
  `apdustudio-cli.exe` under the names the README uses (they were `ApduStudio-windows-x64.exe`
  and `apdustudio-cli-windows-x64.exe`). Every archive holds the licences: `LICENSE`, `NOTICE`,
  the font's, and those of the crates built in (`THIRD-PARTY-NOTICES.txt`, which
  `scripts/check.sh` and CI keep up to date with `Cargo.lock`).
- A release publishes its files' SHA-256 in `SHA256SUMS.txt`. Rust's version is pinned
  (`rust-toolchain.toml`, which CI reads), so a new Rust's lints can't fail a release on the
  day of its tag. `url` 2.5.9 (RUSTSEC-2026-0592, not reachable from ApduStudio, which opens
  only its own address), and `serde` 1.0.228 in place of the yanked 1.0.229.
- The demo card, the examples, the tests and the documentation use made-up values, of no
  real card: the demo application's AID is a proprietary one (`F0 41 50 44 55 01`), its
  counter and its records' template are objects of the private class (`DF 20`, `E1`), and the
  demo SAM answers INTERNAL AUTHENTICATE. The demo card also answers VERIFY without a PIN with
  the tries left. An AID of category F (ISO/IEC 7816-5) reads as proprietary, not registered.

### Fixed

- Unplugging the connected reader, then **Refresh**: the connection stayed, shown under the
  reader that took its place in the list, and a script got that reader. The connection now
  goes with its reader, and so does a wait for a card, at once, without Refresh. **Reconnect**
  with the card still out showed a connection and a wait at once. Moving, adding or deleting a
  row while the answer of **Step** or **Transmit** was on its way put the answer on another
  row: rows stay in place until it is in.
- A command sent after the card was taken out or reset by another program gave only PC/SC's
  error; it now says to connect again, as **Card state** did.
- Closing the window during a run asked nothing, and the card was reset as the program ended,
  which lost what was selected and the security state: the window asks, stops the run, and
  disconnects the card as its connection bar says. Closing it while About was open lost the
  script's changes without asking. An internal error of the window leaves a report
  (`ApduStudio-crash.txt`, beside the settings) and a message box, where it vanished without a
  trace.
- A `.apdu` value followed by a blank line or a comment wasn't checked when read: its mistake
  showed when it ran (a command skipped, an `expect:` failed, a wrong `atr:` blaming the card).
  The script is refused when read, with the line to fix (exit code 2).
- **Save** wrote a `.apdu` without its comments, over the file (a failed write left it empty), and
  could write a script it can't read back. It keeps the comments with the command they precede,
  writes through a temporary file, and says what to fix first; a file that isn't UTF-8 is read as
  Latin-1, not with replacement characters.
- A settings file that couldn't be read at the start was written over with the defaults at the
  next change of theme or of 61xx: it is left alone.
- A command for the card on a Direct connection stopped the reader thread ("The reader thread
  failed": pcsc panics) and lost the connection. It is now refused, the connection kept, with
  what to do: connect Shared or Exclusive, or send the reader a CCID escape command.
- While a Direct connection held the reader, the window noted "Card removed" (Windows can't
  read the reader's state then), and `apdustudio-cli readers` said "no card": the state is now
  unavailable, and nothing is noted.
- After Windows stopped its smart card service (it does when the last reader goes), Refresh
  said "No smart card reader found" until ApduStudio was started again: Refresh and Connect now
  open the service again, once.
- A reader whose name has an accent couldn't be connected on Windows, and showed with `�`.
- `SCARD_F_UNKNOWN_ERROR` says it may be a code ApduStudio doesn't know (a Windows error).
- The ATR a reader builds for a type B or storage contactless card (PC/SC part 3; the demo
  card's is one) showed "Malformed": its historical bytes were read by ISO/IEC 7816-4 too. They
  are now read only as PC/SC part 3 lays them out, unless 7816-4 reads them without a problem (a
  type A card's ATS can have 8 historical bytes too).
- `apdustudio-cli`: `run --help` was an unknown option; a log that failed to write went on
  silently (it stops, and says so); an argument that isn't text (a Linux file name) ended the
  program on an internal error.
- Small faults: the window numbered a run's GET RESPONSE note from 0 ("Command 0: ..."); a card
  asking again for the Le it was sent (6Cxx) was asked 32 times; Esc closing an open list also
  stopped the run; a run that the reader thread's failure stopped left no note; the detail said
  "1 bytes".
- `examples/js/verify-pin.js` said it stopped before the card blocked the PIN, and presented it
  even with one try left: it now asks for the tries left first, and presents nothing with fewer
  than two. A JavaScript script isn't stopped by a failed VERIFY, as a `.apdu` one is: the
  documentation says so. A `.apdu` run stopped by a failed VERIFY no longer says the PIN can't
  be blocked: it uses no more of its tries.
- `THIRD-PARTY-NOTICES.txt` lacked the licences of QuickJS and of the fonts egui embeds, which
  their packages keep in a folder of their own, and MIT's text for the crates whose packages
  hold no licence file. `NOTICE` names the interface font's copyright.

## [1.1.0]

### Added

- Detail: hovering a field's bytes, or an ATR, opens a tooltip that shows them whole with a
  **Copy** button. It copies them as hex with spaces, then says "Copied" for a moment. Before,
  only bytes too long for their column had a tooltip, without a button.

## [1.0.0]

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

[1.4.0]: https://github.com/ialto/apdustudio/releases/tag/v1.4.0
[1.3.0]: https://github.com/ialto/apdustudio/releases/tag/v1.3.0
