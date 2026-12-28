// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The help's text: its topics, in the order of its list.

use super::*;

pub(in crate::app) const TOPICS: &[Topic] = &[
    Topic {
        title: "Overview",
        blocks: &[
            P("ApduStudio tests smart cards through PC/SC: connect to a card, send APDUs, run \
               scripts that check each answer, and keep a log of everything sent and \
               received."),
            H("The window"),
            Names(&[
                ("Connection bar", "The reader, the share mode and protocol, Connect or Disconnect; below, the connection, the card's ATR and the readings."),
                ("Script", "The commands of an .apdu script with their expected answers and last results. Run, Step, Stop; the selected row is edited below the list."),
                ("Exchanges", "Every command and answer of the session, with notes in between. Click an exchange, or a note with an ATR, to see its bytes decoded."),
                ("Command line", "An APDU to send now, the CCID escape, the log file and the status line."),
            ]),
            H("Colours"),
            P("Colour only marks state: green passed, red failed, amber a warning, blue what was \
               sent."),
            P("Try it with your reader: choose it, press Connect, then click the Connected note \
               in the exchanges to read the card's ATR decoded. Without a card: start \
               ApduStudio with --demo, open examples/first-steps.apdu and press F5."),
            H("Version"),
            P("The window's title shows the version. About..., at the top of this help, shows \
               it with the build (the commit for a build made by CI, else \"local build\"), the \
               system, the smart card service and where the settings and the log are kept; \
               Copy puts them on the clipboard, for a bug report."),
            P("The smart card service is named with its version when the system gives it: \
               WinSCard.dll's file version on Windows, pcscd --version with pcsc-lite, the \
               macOS version for PCSC.framework (which follows it). PC/SC itself has no call \
               for it, so without one only the name is shown."),
        ],
    },
    Topic {
        title: "Connecting",
        blocks: &[
            List(&[
                "Reader: the readers PC/SC lists; Refresh lists them again.",
                "Share mode: Shared lets other programs use the card too; Exclusive keeps it to ApduStudio; Direct talks to the reader even without a card (no protocol then).",
                "Protocol: T0, T1, or T0 | T1 to let the card choose.",
                "Connect: if the reader is empty, ApduStudio waits for a card; Cancel or Esc stops waiting.",
                "Once connected, the second row shows the share mode, the protocol and the card's ATR.",
                "The selected reader is looked at twice a second: a card put in (with its ATR, decoded in the detail) or taken out is noted in the exchanges.",
                "Taking out the connected card loses the connection, as the second row says: Reconnect appears beside Disconnect and connects again, the same way, once a card is back. Run does it too, before its first command (see Scripts).",
            ]),
            H("Disconnect"),
            P("The list beside Disconnect says what the reader does with the card. Power down \
               by default, so the next connection starts from a fresh card; a terminal's \
               --disconnect and scripts leave it by default (Leave), to let another program go on:"),
            Names(&[
                ("Power down", "Switches the card off."),
                ("Reset", "Resets the card."),
                ("Leave", "Leaves the card as it is."),
                ("Eject", "Ejects the card, on readers that can."),
            ]),
        ],
    },
    Topic {
        title: "Phones",
        blocks: &[
            P("A phone with NFC and ApduStudio for Android acts as a contactless reader over the \
               local network: hold a card against its back. It is listed after the PC/SC \
               readers, as Phone Pixel 6 (NFC), once it links. Phones... at the top opens the \
               Phones dialog."),
            List(&[
                "Listen for the paired phones: off until you tick it, and off again when ApduStudio closes; each linked phone is told first. A green dot and the adapter beside Phones... say ApduStudio listens, on port 7816 (phone_port in the settings; a port in use is said, and no other tried), on the local IPv4 addresses of this PC's Wi-Fi and Ethernet adapters only (Wi-Fi 192.168.1.20): not a VPN's tunnel, nor a virtual machine's or a virtual switch's adapter. A TAP-based VPN's adapter passes as Ethernet: if one is named there, turn listening off while the VPN is connected.",
                "Pair a phone...: a QR code for the app to scan, valid once, for two minutes. Once the phone has scanned it, this window asks you: Pair, if the phone's screen shows the same value. The settings keep it, with the day it last linked, which the list shows; Forget ends the pairing, and the link of a phone linked then, which is told so. A phone that forgets this PC while linked tells it, and is forgotten here too.",
                "Time a card has for each command: 10 s unless you change it (phone_timeout in the settings, in ms). A run's --timeout or an agent's time limit gives the card less when it is shorter. Within 2 s of a command that failed with the card still there, the phone may give a reading command about 1.5 s only, and the error says so.",
                "New identity...: a new key and certificate for this PC, if its key may have leaked. Every paired phone is forgotten, and pairs again.",
                "On Windows, the first listening may bring the firewall's question: allow ApduStudio on private networks only.",
                "A phone that keeps trying to link, with no link told here: nothing reaches ApduStudio. Check that the phone is on the network of an address named beside Phones... (a guest Wi-Fi often keeps its devices apart), and that the firewall lets ApduStudio take connections: on Windows, a firewall question closed or answered Block leaves inbound rules that block the program, which Windows Defender Firewall with Advanced Security lists under Inbound Rules. The README says more.",
            ]),
            P("Only a paired phone gets past the TLS 1.3 handshake, each end checking the \
               other's certificate. ApduStudio builds the card's ATR as PC/SC part 3 does; the \
               phone answers GET DATA FF CA (the UID) itself and sends the card the rest."),
            H("What a phone does differently"),
            Names(&[
                ("Power down", "No call turns the phone's field off: Disconnect resets the card instead, which drops its selected application and what was verified, and says so; if the reset fails, the card stays as it was, with a warning. Scripts and agents are refused."),
                ("Reset", "Turns the phone's reader mode off and on: the card is found again."),
                ("CCID escape", "A USB reader's own: a phone refuses it, an agent's before you are asked."),
                ("Long commands", "One longer than the phone sends, or an extended APDU when it takes none, is refused before it goes."),
                ("Card moved away", "The connection is lost: Reconnect once the card is back."),
                ("Phone away", "Its link ended, its app left the screen, or its NFC is off: the connection waits. It goes on only if the phone comes back with the card still activated, not once the card is activated again (as when the app comes back to the screen): Reconnect then."),
                ("Link back", "Each link's start and end, and each change of its reader (the app off the screen, NFC off, ready again), are noted in the exchanges, a connection open or not. A card on the phone when its reader goes is noted removed, unless a connection to it waits; a card on the phone as it links again is noted put in, as in a reader plugged in again: the link's end took the reader, and its card, from the PC."),
            ]),
            P("Agents reach phones through this window only, with the same approval as for any \
               reader, which names the phone. What you allow for the session ends once a card \
               is laid on the phone again. With --demo, a simulated phone is listed, and \
               nothing listens."),
            P("ApduStudio's key for the phones is kept apart from the settings, for you alone: \
               in %LOCALAPPDATA%\\ApduStudio on Windows, encrypted for you by the system."),
        ],
    },
    Topic {
        title: "Sending a command",
        blocks: &[
            P("Type an APDU in hex in the command line at the bottom; spaces are allowed."),
            Code("00 A4 04 00 06 F04150445501"),
            Names(&[
                ("Enter, Transmit", "Sends it to the card (SCardTransmit)."),
                ("Up, Down", "Goes through the commands sent before."),
            ]),
            P("ApduStudio speaks PC/SC only: commands go to the card with SCardTransmit, and the \
               reader is reached through standard means alone (Reader info, the CCID escape)."),
            H("The JavaScript console"),
            P("JS, before the command line, turns it into a console, as in a browser's developer \
               tools: it evaluates JavaScript with the connected card. APDU brings back the APDU \
               line."),
            Code("let r = reader().send(\"00 84 00 00 08\")\nr.data\nconst records = await import(\"mycards/records.js\")"),
            List(&[
                "Enter evaluates; Shift+Enter starts a new line; Up and Down go through the entries.",
                "The functions of apdustudio, apdustudio/crypto and apdustudio/ui are at hand (reader, bytes, hex, tlv, apdu, expect, aes, rsa, ec, prompt...), and the modules by name: crypto, decode, ui, fs.",
                "import() and relative paths start from the open script's folder; with none open, from the folder ApduStudio was started from, read-only or not (your home folder when that is /, as from Finder).",
                "The entry, its value and its console lines show in the exchanges, between the commands it sent, and in the log.",
                "Variables last from one entry to the next; Reset starts a new console. await works at the top level.",
                "Esc stops an entry. Its questions and file permissions are asked as a script's.",
            ]),
            P("The answer is read into a buffer of 65536 bytes (--response-buffer N changes it); \
               a command may be as long as the command buffer (--command-buffer N)."),
            H("Follow 61xx / 6Cxx"),
            P("With this box ticked (it is kept in the settings; off at first), ApduStudio sends \
               GET RESPONSE after 61xx, in the same logical channel and without secure \
               messaging (class 00 after a proprietary class), and sends the command again with \
               the right Le after 6Cxx (ISO/IEC 7816-3 and 7816-4), up to 32 commands. Every \
               command sent is shown in the exchanges and written to the log; a note then gives \
               the whole answer (each part's data, then the last status word), which the \
               detail decodes and a script compares."),
        ],
    },
    Topic {
        title: "Scripts",
        blocks: &[
            List(&[
                "Open... (Ctrl+O) reads an .apdu or .js script, and the list beside it the last ones opened or saved; Save (Ctrl+S) writes an .apdu script. A script given on the command line opens at start.",
                "Each row shows the command (\"reader\" before it when it goes to the reader), its step, the expected answer and the last result.",
                "Run (F5) sends every command, the number of times in Iterations. Stop or Esc ends the run after the command on its way; one the reader doesn't answer is given up half a second later.",
                "Step (F6) sends the selected command, to the card or the reader, and selects the next.",
                "Before its first command, Run asks the reader how the connection stands. Lost (the card taken out, changed, or activated again on a phone) with a card in the reader, it connects again, the same way, as Reconnect does, and says so in the exchanges, with the card's ATR and whether it is another card. With no card in the reader, the run doesn't start. Only then: a card lost during a run stops it. Step, Send and agents don't connect again: a command sent alone may count on what the card held, an application selected or a sector authenticated.",
                "Before a run, the card's ATR is compared with the script's atr: line, if it has one. --expert skips this check.",
                "A command holding a placeholder (<...>) is skipped and counts as failed.",
                "A VERIFY (ISO 7816-4: interindustry class, INS 20 or 21) that fails stops the run, so a wrong PIN isn't presented again: failing means not the expected answer when the script gives one (a wrong-PIN test expects 63Cx), else not 9000. Whatever the command (a proprietary VERIFY, an authentication), an answer that counts tries, 63Cx or 69 83, stops it too unless the script expects it.",
                "A command whose error ends the connection (the card taken out or reset, the reader gone, a phone's link ended) stops the run, as each command after it would fail at once: Reconnect, then Run again. A card taken out during a run is noted among its exchanges, where it happened.",
                "At the end: the commands passed, with a warning and failed, and the time.",
            ]),
            H("Passed, warning, failed"),
            P("A command with an expected answer passes when its answer matches, whatever the \
               status word: a test that expects 6D00 and gets it passes. A card command without \
               one should succeed, so its status word decides, by its ISO/IEC 7816-4 category:"),
            Rows(&[
                ("9000, 61xx", "Normal processing: ok (green)."),
                ("62xx, 63xx", "Warning processing: warn (amber). Counted apart; the run doesn't fail."),
                ("64xx to 6Fxx", "Execution or checking error, such as 6D00: fail (red)."),
                ("Others", "Outside ISO/IEC 7816-4, defined by the card: warn (amber)."),
            ]),
            P("A reader's answer to an escape command has no status word: with nothing expected, \
               any answer passes. The same rules apply to Step. A command typed in the command \
               line isn't judged: its status word's meaning takes the colour of its category in \
               the exchanges."),
            H("Editing"),
            P("The selected row is edited below the list: where it goes (Card or Reader), its \
               bytes, the expected answer and its step. Add puts a new row after it; Delete, Up \
               and Down act on it. A changed script shows * after its name, and ApduStudio asks \
               before losing the changes."),
            P("A script holds at most 10,000 commands."),
        ],
    },
    Topic {
        title: "Script files (.apdu)",
        blocks: &[
            P("A script is plain text. Its first line names the format and its version; every \
               other line is blank, a comment, a keyword line, or the continuation of the line \
               above:"),
            Rows(&[
                ("apdustudio-script 1", "The first line. A script written for a newer format is refused, with a word on why."),
                ("# ...", "A comment."),
                ("atr:", "The ATR the card must have before a run, as SCardStatus reads it."),
                ("step:", "What the next command does: shown in the list, the exchanges and the report."),
                ("card:", "An APDU, sent to the card with SCardTransmit."),
                ("reader:", "A command to the reader, sent as a CCID escape command (SCardControl)."),
                ("expect:", "The expected answer of the command above (see Expected answers)."),
                ("(indented)", "A line starting with a space or a tab continues the line above."),
            ]),
            H("Bytes"),
            List(&[
                "Hex digits, with spaces anywhere between bytes.",
                "A placeholder, <like this>, marks something to fill in, such as a PIN: the command is skipped until it is replaced by bytes.",
            ]),
            P("A mistake (an unknown keyword, a digit missing, an expect: with no command) stops \
               the opening and names its line."),
            H("Example"),
            Code("apdustudio-script 1\n# Read the card's master file.\natr: 3B 88 80 01 00 00 00 00 77 81 80 00 7F\n\nstep: Select the master file\ncard: 00 A4 00 00 02 3F 00\nexpect: 90 00\n\nstep: Select the application\ncard: 00 A4 04 00 06\n      F0 41 50 44 55 01\nexpect: 6F *\n\nstep: Verify PIN (template)\ncard: 00 20 00 80 04 <PIN, 4 bytes>\nexpect: 90 00"),
        ],
    },
    Topic {
        title: "JavaScript scripts (.js)",
        blocks: &[
            P("A JavaScript script computes its commands: cryptograms, secure messaging, loops, \
               decisions on the card's answers. Open (Ctrl+O) takes .js files: the Script panel \
               shows the script's description and parameters. Edit it in your editor (Open \
               in); ApduStudio reads it again when it is saved. The editor is the program \
               chosen under Editor in the Script panel, else Visual Studio Code when it is \
               installed, else Notepad."),
            Code("// @ts-check\nimport { reader, apdu, step, expect } from \"apdustudio\";\n\nexport const meta = { description: \"Reads a challenge\", api: 1 };\nexport const params = { length: { type: \"number\", min: 1, max: 8, default: 8 } };\n\nexport default function ({ length }) {\n  const card = reader();\n  step(\"Get a challenge\");\n  const r = card.send(apdu(0x00, 0x84, 0x00, 0x00, null, length)).expect(\"90 00\");\n  expect(r.data).toHaveLength(length);\n  console.log(\"challenge\", r.data);\n}"),
            List(&[
                "Run (F5) asks the parameters, then calls the default function once per iteration. Stop (Esc) ends it at once; a command on its way ends first, or is given up half a second later if the reader doesn't answer.",
                "A script that uses several readers names them in meta.readers (readers: [\"card\", \"sam\"]) and reaches each with reader(\"sam\"). The first is the connected card; Run asks the others' readers, the one chosen last first. The exchanges and the report name each command's alias.",
                "reader().reconnect() connects again, the card reset first (or unpowered, or left); disconnect() disconnects. control(command, code) sends a CCID escape command with another control code (controlCode(3400)).",
                "reader().contactless gives what a phone told of the card as it found it (its technology, UID, ATQA and SAK...), nothing sent; null through a PC/SC reader. decode.contactless decodes it as Card info does.",
                "Each command is judged, counted and reported as a .apdu script's. expect() and .expect() stop the run on a failure; expect.soft() and .check() count it and go on.",
                ".expect(\"90 00\") with 2 bytes checks the status word; a longer pattern, the whole answer.",
                "console.log and its kin, the steps, the checks and the files read or written appear in the exchanges and the report.",
                "prompt, confirm and choose open a dialog during the run.",
                "A script reads in its folder, the library folders and its output folder (out/ beside it), and writes in its output folder; elsewhere, it asks.",
                "Libraries (import \"mycards/records.js\") come from the library folders, set in the Script panel.",
                "send(command, { decode }) attaches the tree a function decodes from the answer's data: the detail shows it, and r.values gives its values by name. Bits and BitWriter read and write bit fields.",
                "show(value, title) shows bytes, a tree or a table in the detail; form(title, fields) asks several values in one dialog.",
                "An error names its file, line and column; Open in goes there with Visual Studio Code, Cursor, Sublime Text, Zed, Notepad++ and the JetBrains IDEs.",
            ]),
            P("Modules: apdustudio (bytes, TLV, bits, the card, checks), apdustudio/crypto \
               (random, DES, TDES, AES, CMAC, retail MAC, SHA, HMAC, RSA, elliptic curves: ECDH, \
               ECDSA, points), apdustudio/decode \
               (decoded trees, ApduStudio's own decoders, tag dictionaries), apdustudio/ui (questions, forms, \
               progress, views), apdustudio/fs (files). The reference is docs/js-api.md in ApduStudio's \
               repository; apdustudio-cli init writes apdustudio.d.ts for your editor."),
        ],
    },
    Topic {
        title: "Expected answers",
        blocks: &[
            P("The answer, data and status word together, is compared byte by byte with the hex \
               after expect:. Case and spaces don't matter."),
            Rows(&[
                ("90 00", "Exactly 90 00, with no data."),
                ("?", "Any hex digit at that place: ?? ?? 90 00 is two bytes of data, then 90 00."),
                ("*", "At the end, stops comparing: 61 * takes any answer starting with 61."),
            ]),
            P("Without *, the lengths must be equal. A difference names the byte, counted from \
               1: \"byte 1 is 6A, expected 90\", or the lengths: \"the answer has 2 bytes, \
               expected 3\"; then what the card's status word means, when it isn't a success \
               (SW 6A83: Record not found). Without expect:, a card command is judged by its status word (see \
               Scripts)."),
        ],
    },
    Topic {
        title: "Exchanges",
        blocks: &[
            List(&[
                "Each exchange shows its time of day, after a line with the day at the session's start and at each new day, what was sent, the answer, how long it took, where it went (card, or reader for a CCID escape) and the verdict. Under the time, its number (#12): a phone shows it with the command, and the agents' exchanges tool lists the exchange by it. A GET RESPONSE that ApduStudio sent after 61xx is listed with a number of its own; the phone showed its command's. Find takes #12 too.",
                "Click one to see it decoded, field by field (bytes, name, meaning; hover a name for the clause of the standard that defines it, and a field's bytes to see them whole with a Copy button):",
                "The command by ISO/IEC 7816-4: CLA (chaining, secure messaging, logical channel, or proprietary), INS and its name, P1 and P2 for SELECT, READ/UPDATE BINARY, READ RECORD, VERIFY, GET DATA, AUTHENTICATE and MANAGE CHANNEL, the case (1 to 4, short or extended) with Lc, the data and Le. Class FF is read as a PC/SC part 3 command to the reader (GET DATA UID, LOAD KEYS, GENERAL AUTHENTICATE...).",
                "The answer: its data length and the status word, with its ISO/IEC 7816-4 category (normal, warning, execution error, checking error) and meaning; 61xx and 6Cxx say which command to send next. Hex and ASCII dumps of both follow. A CCID escape is the reader maker's format, so it is only dumped.",
                "A note that shows an ATR (Connected, Card state, Readers' state) opens the ATR decoded by ISO/IEC 7816-3: TS, T0, every interface byte for its protocol (Fi/Di, guard time, T=0 waiting time, T=1 IFSC, BWI/CWI and error code, T=15 clock stop and voltage classes), the historical bytes by ISO/IEC 7816-4 (COMPACT-TLV objects, card capabilities, status indicator) and the TCK, checked. A contactless card's ATR is also read as PC/SC part 3 builds it: a storage card's standard and name, or a type A card's ATS bytes or a type B card's ATQB.",
                "Bytes that break the standard (a wrong TCK, a missing byte) are shown in red. Other notes have nothing more to show and can't be selected.",
                "In the detail, Copy detail copies everything decoded there as text (an ATR's fields, or the command's and the answer's, one per line with their standard's clause), Copy answer copies the answer's hex, and To command line puts the command in the command line.",
                "Add to script makes the exchange a row of the .apdu script, after the selected one: its command, and as expected answer its answer's length and status word (?? ?? 90 00), to edit to check the data too. An exploration by hand becomes a test.",
                "The answer's data, when it reads wholly as BER-TLV (the FCI after SELECT, the FCP, the object GET DATA asked for, whatever its tag...), is shown object by object: its bytes (tag, length and value), its ISO/IEC 7816-4 name and what the value means, by the coding of the file descriptor, file identifier, short EF identifier, life cycle status, sizes and AIDs.",
                "Hovering a field lights its bytes up in the dump. A bit field says where it lies (bits 12 to 25), and its bits on hover.",
            ]),
            H("Decoders"),
            List(&[
                "A registered decoder is a JavaScript module that decodes every exchange: those typed by hand, and those sent by a .apdu or a JavaScript script. It exports decode(exchange, context) and returns a tree of fields, or null when the exchange isn't its own.",
                "Decoders, above the exchanges, lists them: Add decoder..., Remove one, Reload after editing them. One that fails says why under its name. Each change decodes the exchanges in the list again. They are kept in the settings. The library folders are set there too, as in a JavaScript script's panel.",
                "The context says what ISO/IEC 7816-4 tells of the card: the reader and its ATR, the application and the file last selected, the SFI, record or offset a command reads or writes. A decoder keeps its own state from one exchange to the next.",
                "Their trees show in the detail: an answer's in place of the data's BER-TLV reading, a command's in a section of its own. An answer in parts (61xx, then GET RESPONSE) is decoded whole, under its last part.",
                "They run apart from the window, 100 ms per exchange at most; one that fails says why in red, in the detail. They read files, never send commands.",
            ]),
            H("Find and filter"),
            List(&[
                "Find shows the exchanges and notes holding a text: hex or words, with spaces and case not counting (6a82 finds 6A 82, 00b2 finds every READ RECORD).",
                "Problems only keeps failed exchanges, unexpected answers, status words other than 9000 and 61xx, warnings and errors.",
                "The count beside Exchanges then says how many of all are shown. Copy copies the exchanges shown, as text; Save... writes them in a file, as text or as JSON lines (.jsonl, the fields of the agents' exchanges tool); Clear empties the list.",
            ]),
        ],
    },
    Topic {
        title: "Readings",
        blocks: &[
            P("Each reading is one line in the exchanges, and what it read shows in the detail, \
               which opens on it, in columns as an ATR's fields."),
            Names(&[
                ("Readers' state", "SCardGetStatusChange for every reader: its state flags, each with its PC/SC name (SCARD_STATE_EMPTY, SCARD_STATE_PRESENT, SCARD_STATE_INUSE...), and the ATR."),
                ("Card state", "The connected card's state, protocol and ATR (SCardStatus)."),
                ("Reader info", "The reader's vendor, model, version, serial number, connection, protocols and clock (SCardGetAttrib: those the driver gives), and the features it lists with PC/SC part 10's GET_FEATURE_REQUEST. Works without a card: when no connection is open, a direct one is opened for the reading and closed after it."),
                ("Card info", "What the reader knows of the card, in the exchanges and the log. Through a phone: what the phone told of the card as it found it, decoded by ISO/IEC 14443-3 (a type A card's UID, ATQA and SAK; a type B card's PUPI, application data and protocol information: its largest frame, its frame waiting time, its bit rates, NAD and CID), an NFC-F or NFC-V card's own values as bytes, the ATR and the longest command the phone sends, in the detail's columns, under one line in the exchanges; nothing is sent, and no connection is needed. Through a PC/SC reader: the connected card's ATR, then GET DATA FF CA 00 00 00 (PC/SC part 3) sent for its UID: a contactless reader answers it; on a contact reader the card refuses class FF, which the answer says."),
            ]),
            P("An error of the smart card service names its PC/SC constant and code, such as \
               \"The reader has no card (SCARD_E_NO_SMARTCARD, 0x8010000C)\"."),
        ],
    },
    Topic {
        title: "CCID escape",
        blocks: &[
            P("Sends a command to the reader itself, in hex, through its CCID driver \
               (SCardControl); the field keeps the commands sent before. It works while a card \
               is connected. A script's reader: lines are sent the same way, and a JavaScript \
               script's control()."),
            P("The control code is the one the reader gives for FEATURE_CCID_ESC_COMMAND \
               (PC/SC part 10), asked once per connection. Readers that give none get the \
               system's code:"),
            Names(&[
                ("Windows", "IOCTL_CCID_ESCAPE, SCARD_CTL_CODE(3500) = 0x003136B0"),
                ("Linux, macOS", "IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE, SCARD_CTL_CODE(1) = 0x42000001"),
            ]),
            P("Drivers refuse escape commands until they are allowed: with Windows' own CCID \
               driver, the reader's EscapeCommandEnable value (a DWORD), in its \
               WUDFUsbccidDriver registry key under Device Parameters, must be non-zero; with \
               pcsc-lite, ifdDriverOptions in the CCID driver's Info.plist must include 0x0001; \
               Apple's own driver on macOS can't be set, and lets only a few through. A reader \
               maker's driver may have its own setting. docs/system-setup.md, in ApduStudio's \
               repository, says how to set, check and undo each."),
        ],
    },
    Topic {
        title: "Log file",
        blocks: &[
            List(&[
                "Start log writes ApduStudio.log: next to the program on Windows, in the folder ApduStudio was started from elsewhere (your home folder when that is / or read-only, as from Finder), unless ... beside it chose another file (kept in the settings). Stop log closes it.",
                "If the file exists, ApduStudio asks: Yes adds to it, No starts it again.",
                "Each command, its answer and its check are written as below; a run writes its report, laid out the same way. --no-times leaves out the durations.",
                "Every line is written at once. If a write fails, the log is closed and ApduStudio says so.",
            ]),
            Code("card    00 B2 01 0C 00\nanswer  6A 83  (3 ms)\nexpect  90 00\nfailed  byte 1 is 6A, expected 90 (SW 6A83: Record not found)"),
        ],
    },
    Topic {
        title: "Settings",
        blocks: &[
            P("The theme chosen in the top right (System, Light or Dark), the Follow 61xx / \
               6Cxx box, the JavaScript library folders, the editor scripts open in, the \
               registered decoders, the paired phones and the time a phone's card has for each \
               command are kept for the next runs, in \
               ApduStudio.toml; so are, \
               when the window closes, the last 50 commands of the command line and of the \
               CCID escape field, the chosen reader, chosen again at start, and the recent \
               scripts:"),
            Names(&[
                ("Windows", "%APPDATA%\\ApduStudio\\ApduStudio.toml"),
                ("Linux", "$XDG_CONFIG_HOME/apdu-studio/ApduStudio.toml, else ~/.config/apdu-studio/"),
                ("macOS", "~/Library/Application Support/ApduStudio/ApduStudio.toml"),
            ]),
            P("--theme light or --theme dark sets the theme for one run and leaves the file \
               alone. ApduStudio's key for the phones isn't in it (see Phones)."),
        ],
    },
    Topic {
        title: "Command line options",
        blocks: &[
            Code("ApduStudio [options] [script.apdu | script.js]"),
            Rows(&[
                ("--expert", "A run doesn't check the card's ATR against the script's atr: line."),
                ("--no-times", "No durations in the log."),
                ("--command-buffer N", "The longest command, 1000 to 65536 bytes (65536)."),
                ("--response-buffer N", "The longest answer, 1000 to 65536 bytes (65536)."),
                ("--demo", "Simulated readers instead of PC/SC: a card's, a SAM's and a phone's."),
                ("--theme light|dark", "The theme for this run only."),
                (
                    "--show help|about|approval",
                    "Opens the help, or About, at start; with --demo, approval shows the \
                     approval an agent's VERIFY asks (nothing is sent).",
                ),
                (
                    "--show phones|pairing",
                    "Opens the Phones dialog at start; with --demo, pairing shows a sample of \
                     the pairing's code.",
                ),
                (
                    "--show card-info",
                    "With --demo: connects to the demo's phone and shows its Card info in the \
                     detail.",
                ),
                ("--help, --version", "Open the help, or About (the version), at start."),
                ("script.apdu, script.js", "Opens this script at start."),
            ]),
        ],
    },
    Topic {
        title: "Running from a terminal",
        blocks: &[
            P("apdustudio-cli, beside ApduStudio, runs scripts without a window, from a terminal \
               or another program, on a test bench. It uses the same runner: a script passes or \
               fails in both alike, and the log has the same layout."),
            Code("apdustudio-cli run tests.apdu --reader \"Contactless\" --iterations 3 --log run.log\napdustudio-cli run read.js --param aid=F04150445501 --lib ~/cards --json\napdustudio-cli send \"00 A4 00 00 02 3F 00\" \"00 84 00 00 08\"\napdustudio-cli readers\napdustudio-cli init"),
            P("send sends commands typed in hex, one per argument, as a script of their own \
               would: the same report and options, but those for JavaScript and --watch."),
            Rows(&[
                ("--reader R", "The reader: its name, part of it, or its number in the readers list (default: the first)."),
                ("--reader ALIAS=R", "The reader of one of a JavaScript script's aliases (meta.readers)."),
                ("--iterations N", "Run the script N times."),
                ("--share, --protocol", "shared or exclusive; any, t0 or t1."),
                ("--follow-up", "Follow 61xx and 6Cxx, as the box in the window does."),
                ("--no-atr-check", "Run even if the card's ATR isn't the script's."),
                ("--log FILE", "Write the log to FILE."),
                ("--disconnect D", "leave (default), reset or unpower the card at the end."),
                ("--json", "JSON lines instead of the report: exchanges, messages, checks, files, summary."),
                ("--timeout SECONDS", "Stop the run after that time, a command the reader hasn't answered too."),
                ("--param NAME=VALUE", "A JavaScript script's parameter, or the answer to its question."),
                ("--lib DIR", "A folder of JavaScript libraries."),
                ("--decoder MODULE", "A JavaScript module that decodes every exchange; those set in the window follow."),
                ("--no-decoders", "Not the decoders set in the window."),
                ("--out DIR", "A JavaScript script's output folder (default: out/ beside it)."),
                ("--allow-read, --allow-write", "Let a JavaScript script read or write a path beyond its folders."),
                ("--no-input", "Never ask: what isn't given takes its default, else stops the run."),
                ("--watch", "Run again each time the script, or a module it imports, is saved; Ctrl+C ends."),
                ("--demo", "The simulated readers: a card's, a SAM's and a phone's."),
                ("--phones", "Listen for the paired phones while readers, send or run works (not mcp: agents reach phones through this window)."),
            ]),
            P("apdustudio-cli phone pair shows a QR code for a phone to scan and asks in the \
               terminal before pairing it; phone list lists the paired phones, phone forget \
               forgets one, phone new-identity gives this PC a new key."),
            P("It prints the report as it goes and ends with an exit code: 0 no command or check \
               failed (warnings don't fail a run), 1 a command or a check failed, 2 the run \
               couldn't start (no service, reader or card, a .apdu script unreadable or with a \
               mistake, another ATR, a parameter with no value), 3 a JavaScript script stopped \
               on an error of its own, while it loads as while it runs (a syntax error, an \
               import not found, an exception, a question with no answer, the time limit), 64 \
               a mistake in the command line. apdustudio-cli init writes apdustudio.d.ts and jsconfig.json, so an \
               editor completes and checks scripts (with --lib DIR, the libraries' modules too)."),
        ],
    },
    Topic {
        title: "Agents (MCP)",
        blocks: &[
            P("An agent (Claude Code, Claude Desktop, any MCP client) works with the card \
               through apdustudio-cli mcp, which it starts: its tools list the readers, connect, \
               send a command, run a script, evaluate JavaScript, read the exchanges and the \
               JavaScript API's declarations, in a session that stays open between its \
               calls."),
            Code("claude mcp add -s user apdustudio -- C:\\Tools\\ApduStudio\\apdustudio-cli.exe mcp"),
            P("The README shows the setup of other clients: Gemini CLI, Antigravity CLI, Codex \
               CLI, VS Code, Claude Desktop."),
            P("While this window is open, the agent works here, with its connection, library \
               folders and decoders: its calls and their exchanges show in the exchanges, the \
               status bar names it, and Esc or Stop stops its call. Minimized, the window \
               serves it all the same: a command that waits for your answer flashes its \
               taskbar button, and the window stays where it is. You come first: while the \
               window waits for your answer (a script's form or question, a wait for a card), \
               an agent's call that needs the card is told at once that it didn't start; while \
               your run or command goes on, it waits up to 5 s, then is told the same. Its \
               readers, exchanges and describe go meanwhile. A window started with --demo doesn't \
               serve agents, so that they stay on the card: apdustudio-cli mcp --demo serves an \
               agent on the simulated readers."),
            P("Commands that read go at once: SELECT, READ BINARY, READ RECORD, GET DATA, GET \
               CHALLENGE and GET RESPONSE in the interindustry class, PC/SC's GET DATA and READ \
               BINARY, and those the libraries declare in apdustudio.json once you trust \
               them (a box in the approval of one of them). Any other command \
               (one that writes, verifies a PIN or authenticates, of a proprietary class, a \
               CCID escape) waits for your answer, which names the reader: Send, Allow for the \
               session (its CLA and INS, P1 and P2 too for PC/SC's FF C2, to that card in that \
               reader, until ApduStudio closes, the connection ends or the card is taken out; \
               for a CCID escape, every escape command to that reader until ApduStudio closes, \
               whatever card it holds, but not one with a control code of the agent's choice, \
               which asks each time), or Refuse. CCID escape commands are the reader maker's \
               own: they can change the reader's settings and, on some readers, reach the card \
               too, and ApduStudio can't tell what they do. The \
               approval shows each command whole, and each frame of a transparent exchange: \
               allowed for the session, a transparent exchange lets any frame go. A .apdu \
               script is asked once, before it runs. The time you take to answer doesn't count \
               in the agent's time limit, which is the card's; an approval waits 10 minutes at \
               most, then goes, and nothing is sent. Given late, an approval may find that the \
               phone has forgotten the MIFARE Classic sector it authenticated: the command then \
               answers 69 82, and the sector needs authenticating again."),
            P("Without the window, apdustudio-cli serves the agent itself and sends reading \
               commands only, unless --allow \"80 60\" (the commands of a pattern) or \
               --dangerously-allow-all-commands (every one: the agent is told that nothing \
               stops a wrong PIN or key). Any card may be on the reader: you answer for the \
               cards you use and for what you have the agent do with them. The commands, the \
               answers and what a script prints reach the agent's model. A phone is a reader \
               like the others, which agents reach through this window only."),
            H("Task prompts"),
            P("A prompt starts a task with its method. Copy one into the agent, changed as you \
               need. A client that lists a server's prompts also offers them as commands, and \
               asks for the words in their place (in Claude Code, /mcp__apdustudio__explore_card)."),
            Prompts,
        ],
    },
    Topic {
        title: "Keys",
        blocks: &[
            Names(&[
                ("Enter", "Transmit the command line, or evaluate it in JS mode."),
                ("Shift+Enter", "A new line in JS mode."),
                ("Up, Down", "The command line's history."),
                ("F5", "Run the script."),
                ("F6", "Step: send the selected command."),
                ("Esc", "Stop the run, the console's entry or the agent's call, stop waiting for a card or for a reader's answer, or close this help."),
                ("Ctrl+O, Ctrl+S", "Open, save the script."),
                ("F1", "This help."),
            ]),
            P("On macOS, Cmd takes the place of Ctrl."),
        ],
    },
];
