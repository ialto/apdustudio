# ApduStudio for Android

The Android app that makes a phone a contactless reader for ApduStudio: the card lies on the
table, the phone on it, and the app passes ApduStudio's commands to the card over NFC. Its face
is an instrument's (`docs/studies/phone-app-look.md`): lamps, an amber display, the command
times, the card bay, four soft keys and a main key.

This version reads the card and the phone and shows them, and pairs with ApduStudio by the
protocol of `docs/phone-link.md`: it scans the QR code ApduStudio shows, shows the value to
compare with its window, asks for the local network, and keeps the PC, or forgets it. PCS lists
each PC with its key as ApduStudio shows keys ("KEY 9F86 D081 884C 7D65"), so two of one name
differ, and the day it last linked, on the phone's calendar; LIVE, or Back, leaves it. Linked, it
speaks the link's protocol in full (the reader and the card, commands, cancel, Reset, keepalive,
linking again) for the card laid on the phone.

The phone serves every card it finds, through the first of Android's classes its tag offers:
`IsoDep`, `MifareClassic`, `MifareUltralight`, then `NfcV`, `NfcA`, `NfcB`, `NfcF`
(`docs/phone-link.md` §8.2). An ISO-DEP card's APDUs go to it as they come. A storage card takes
none of its own: the app carries out the class `FF` commands of PC/SC part 3 that scripts send,
as a contactless PC/SC reader's firmware does (§8.5 to §8.7), calling only what Android's class
for the card has: READ BINARY and UPDATE BINARY on a MIFARE Classic card's blocks, a MIFARE
Ultralight card's pages and an NFC-V card's blocks, LOAD KEYS and GENERAL AUTHENTICATE for MIFARE
Classic, the transparent exchange of the frames a script builds for any but MIFARE Classic, and
GET DATA for every card. The app makes up no command of its own. The keys LOAD KEYS loads stay
in the phone's memory for the link only, and go with it, as do the sector authenticated and a
transparent session: never in a log, a saved state or a crash report. A LOAD KEYS shows on the
screen like any command, key included, as in ApduStudio's window: with a real card's keys, mind
who sees the phone; Android's recent apps screen keeps a picture of it (§12). The app's own
check that the card is there, every second, could disturb what a script has
under way: it leaves it out while a sector is authenticated or a transparent session is open,
until 30 s after the last command, and for 3 s after a transparent exchange outside a session.
Once it runs again it may have started the card anew, so the sector is forgotten: reading it
gives `69 82`, authenticate again.
A storage card's command shares one NFC timeout among its calls and never ends as a time out:
once that time has passed between two calls, the phone answers `6F 00` and makes no other; a
card gone after it kept silent that long is lost, and reader mode goes off and on once to find
it again (§9.3). After a call fails, the check of the card has 1 s, so that the command ends
inside ApduStudio's deadline; with no answer in that time, the card is out and looked for again. Stopped before its last call, a command answers `interrupted`, without what it
had read: a part of a memory never passes for the whole (§9.4).

A card laid is told to the PC once it has stayed half a second: laying or lifting it, a phone may
find and lose it within a second (as measured on a Pixel 6), and those flaps reach no PC, count no
loss and make no sound. A card in place that the phone finds again is out, then told again once it
settled, the faceplate looking for it meanwhile; lifted before that, it is lost as a card lifted
is, counted and heard. Found again during a command, it is told at once, before the command's
response. A command that fails with the card still there often means the card is being lifted:
for 2 s after, the phone checks the card before each command, so that a command to a card gone
is answered at once (the PC then asks for a Reconnect) rather than after its whole time. A card
half lifted may pass that check and then not answer, so in those 2 s a command the PC marks as
reading gets 1.5 s (and its transfer's time) rather than its whole time, and LIVE says the time
out was shortened. Any other command keeps its whole time: a write is never cut short.

Past exchanges are read in LOG, which holds what the link kept when it opened (100 at most):
new ones don't move it, a filled PAST badge says it isn't live, and "+N NEW" counts what came
since. Touching a row, there or under LIVE, opens the exchange in full: every byte, with offsets
past one line, the status word and its meaning. OLDER and NEWER, or a swipe away from the
screen's edges, step through them; LIVE goes back to live. They stay in memory only, for as
long as the phone links again by itself to the same PC; Stop, Forget, a pairing, a link you ask
for, or a link that ends for good (the PC forgot the phone or refused the next link, no version
in common, the local network refused) clears them.

Leaving the app stops reader mode, as Android allows it only in the foreground. The app counts as
on the screen while the person sees it: in front, the screen on, and no lock screen over it.
Android may bring an app forward behind the lock screen, the screen asleep, where the phone sees
no card; the PC hears that the reader is ready only once the phone is unlocked. Whether the link
lasts depends on the Android version: on the Pixel 6 we tested, Android 17 cut the app's network
as soon as it left the screen, or the screen went off, and the link ended within seconds. Coming
back, the phone links again, keeps the exchanges, and says once, for 8 s or until the first
command, that the link ended while it was off the screen: "LINKED AGAIN".

While the phone links again, the display says "TRYING AGAIN" and why the last link ended, the
status line what it does ("LINKING · DESKTOP-1"), and the LINK lamp is amber. Once the PC closed
the link or wasn't reached, the foot sends to "Listen for the paired phones" in ApduStudio's
Phones dialog; a link that ended during a command keeps its title, "LINK ENDED DURING A COMMAND",
as the card may or may not have received it. "CONNECTING" when there is nothing to tell. PCS,
meanwhile, lists the PCs and the phone goes on linking, as its status line, LINK lamp and note
say; a code scanned stops the linking, to pair.

Linked, with a card on it, the phone doesn't lock: the screen stays on so that reader mode keeps
the card for the PC, up to an hour with no command, no new link and no card laid or lost. With no
card, it stays on 10 minutes after the last command, link or loss; a command running keeps it on.
Then the phone locks as Android sets it, which on Android 17 ends the link. The PHONE view says
which ("SCREEN").

Linked and on the screen, the app asks Android for Wi-Fi's low latency (a
`WIFI_MODE_FULL_LOW_LATENCY` lock, which needs `WAKE_LOCK`, a permission granted at install), and
gives it back as soon as the link ends, Stop is pressed, or the app leaves the screen. Android
applies it on a Wi-Fi network with the screen on, as far as the phone's Wi-Fi can, and doesn't
say whether it can: the PHONE view says "ASKED OF ANDROID", "REFUSED BY ANDROID", or "NOT GIVEN
BY ANDROID" on a phone without Wi-Fi.

Settings turns the tones and the vibrations off, and chooses the theme: SYSTEM follows the
phone's, LIGHT (aluminium) and DARK (slate) keep theirs whatever the phone's. The display keeps
its amber hues: amber light on dark glass in DARK; in LIGHT, umber ink and amber labels on cream
paper, as an instrument's display reads by daylight. The choice is kept between runs, and
changing it leaves reader mode and the link as they are; so does the phone's own theme changing,
at sunset say. Only Android's starting window, before the app draws, is the phone's theme. The
system bars stay transparent over the plate, with icons as dark or as light as it needs.

Android 10 (API 29) or later, with NFC; a camera to pair.

## Known limits

- A change of the window's size (split screen, a free-form window, a foldable opened or folded)
  still makes the activity again, which ends reader mode and tells the PC the card is out: the
  card's mark over the antenna reads the screen's size once, when the activity starts. Until it
  follows the configuration, use the app full screen.

## Build

What it needs:

- JDK 17 (`JAVA_HOME`);
- the Android SDK with the platform `android-37.1` and its build tools: `sdk.dir` in
  `android/local.properties` (not committed), or `ANDROID_HOME`.

Everything else (Gradle 9.9.4, the Android Gradle plugin, Kotlin, the libraries) is pinned in
`gradle/wrapper/gradle-wrapper.properties` and `gradle/libs.versions.toml`, and the wrapper
fetches it on the first build. From `android/`:

```sh
./gradlew :app:assembleDebug      # app/build/outputs/apk/debug/app-debug.apk
./gradlew :app:assembleRelease    # shrunk; unsigned until a key is set up
```

The debug build installs beside a release one: its id ends in `.dev`, its version in `-dev`.

A release is signed with the upload key, versioned by its tag and uploaded to Google Play as
[RELEASING.md](RELEASING.md) says.

Gradle checks each file it fetches (the plugins, the libraries, the tools the build runs, lint's
included) against its SHA-256 in `gradle/verification-metadata.xml`. A file whose sum differs,
or that the list lacks, fails the build and names it. Gradle itself is checked by the wrapper's
`distributionSha256Sum`. Robolectric fetches its Android jar on its own, at the first test run,
outside this check.

After a version changes in `gradle/libs.versions.toml` or in the wrapper (with the
`distributionSha256Sum` that services.gradle.org publishes beside the zip), write the list
again from `android/`, online, with every task the checks run. Gradle keeps the sums of
versions no longer used: delete the list first, so that they go. Give it an empty folder for its
cache, deleted afterwards: it lists only the files it reads, and a cache in use has some, such as
the POM of a library's parent, that it doesn't read again. The list then lacks them, the build
passes on this machine, and it fails on a new one, as the release workflow's always is.

```sh
rm gradle/verification-metadata.xml
export GRADLE_USER_HOME="$(mktemp -d)"   # about 1 GB; unset it and delete the folder at the end
./gradlew --no-daemon --write-verification-metadata sha256 :app:testDebugUnitTest :app:assembleDebug \
  :app:assembleRelease :app:lintDebug :app:checkReleaseLogs :app:bundleRelease :app:lintRelease
```

Then read its diff before committing: only the components of the versions changed, and what
they bring, should move. A sum that changes for a version that didn't is a file that changed
under the same name. Commit the list with the version change.

One file differs from one system to another: `aapt2`, which the Android plugin fetches for the
system it runs on (`aapt2-<version>-windows.jar`, `-linux.jar` or `-osx.jar`). Gradle writes the
sum of that one only, and a build on another system then refuses its own, which has none: the
release workflow builds on Linux. Add the other two sums by hand next to the one written, in the
same `aapt2` component, from the files of Google's Maven repository:

```sh
v=9.5.3-16666295   # the version of the aapt2 component in the list
for os in windows linux osx; do
  curl -fsSLO "https://dl.google.com/dl/android/maven2/com/android/tools/build/aapt2/$v/aapt2-$v-$os.jar"
done
sha256sum aapt2-$v-*.jar
```

The system's own sum must be the one Gradle wrote. Each other one goes in as
`<artifact name="aapt2-<version>-linux.jar"><sha256 value="..." origin="Google's Maven repository"/></artifact>`.

A release build checks itself (`checkReleaseLogs`, also run by `check`): its DEX must call
nothing that writes to Android's log, which a bug report collects. R8 takes those calls out,
`android.util.Log`, `System.out` and `System.err`, `printStackTrace`, `java.util.logging`, the
libraries' included (`app/proguard-rules.pro`); the check names any call left.

## Test

```sh
./gradlew :app:testDebugUnitTest
```

Everything runs on the JVM, without a phone:

- **The NFC layer** (`nfc/PcscTest`, `nfc/NfcCallsTest`): the ATR as a contactless PC/SC
  reader builds it, class `FF` answered by the app; the thread of the calls to the NFC service,
  where a call that hangs costs its thread, never the next call. Android's own NFC (`AndroidNfc`)
  is measured on a phone.
- **The faceplate in words** (`model/PanelTest`): what each state shows, from a model of made-up
  data (`model/Demo`, the mockup's: the AID `F0 41 50 44 55 01`, the `DF 20` counter); LOG held
  while new exchanges come, a past exchange in full, the keys at the list's ends, the trace marked
  or dimmed; "LINKED AGAIN" as news; LINKING's title saying why; the screen kept on an hour with a
  card in place, 10 minutes without one, after the last command, card change or link; LIVE among
  the keys while pairing. `model/HexLinesTest`: bytes in lines, their offsets, the status word.
- **The screens drawn** (`ui/ScreensTest`): Robolectric draws each state with Android's own
  graphics (native graphics mode), at the Pixel 6's size, in both themes, with the large-font
  layout; the PNGs go to `app/build/screenshots`. The test also checks what TalkBack reads, that
  every key is 48 dp at least, that the soft keys change the display, and that the view the
  person chose stays while cards come and go and when Android makes the activity again, until
  news the phone tells takes it back. And reading past exchanges: a row opens one, OLDER,
  NEWER and a swipe step (even when the faceplate is drawn again mid-swipe), Back returns to
  the list, what LOG holds is not in the saved state, and with large fonts the PAST mark stays
  in sight. Robolectric and
  Compose's test rule were chosen over Paparazzi or Roborazzi: one tool fewer, and the screens
  are drawn by Android's own renderer.
- **The plate's colours** (`ui/PlateContrastTest`), in both themes, by WCAG 2.2: the faceplate's
  words at 4.5:1 at least on the plate and the keys, at both ends of their gradients; a lamp lit
  at 3:1 against it unlit and against its socket, a key's lamp against its slot and against it
  unlit, the card in place against the plate. The display's words at 4.5:1 on its glass, dimmed
  or on the row read last, and the badges'; the trace's bars and marks at 3:1, dimmed too; the
  words of STOP and SCAN. The dark glass's faint ink and dimmed states, short of the bar since
  they were approved, are named in the test. `ui/DarkPlateTest` holds the dark plate and its
  amber glass to their approved values: a change to the light theme leaves them as they are.
- **The card side of the link** (`nfc/CardEngineTest`, on the fake card of the transcripts and a
  fake clock): activations and their numbers, a card told once it settled (one found and lost as
  it is laid reaches no PC), storage cards told with `max_frame`, class `FF` answered by the phone,
  a storage card's calls within one NFC timeout (`6F 00` once it passed between two, a failure
  judged by the card's presence alone, reader mode off and on for a card gone after a silence),
  its keys, its sector and its session gone with the link (an authentication that answers after
  its link ended included), the sector gone after a failed write and once the phone's own check
  ran, the check of the card left out while a sector, a session or a transparent exchange holds
  and not for a MANAGE SESSION refused, a cancel between its calls or during the check after a
  failed one, a call not connected with the card there,
  the optional `hi_layer_response` and `storage_classes` (left out rather than empty), the NFC
  timeout, shortened for a reading command soon after a failure and for no other, each failure's
  outcome with the card's news first, a time out, a call that never
  returns (one blocking a real thread, as the NFC service can), cancel through `close()` or before
  the NFC service, a card that doesn't connect again after it, a call queued behind a long one on
  its own deadline, Reset, the app away, NFC off; and what the faceplate shows of it, linked or
  not: the card in place, then looked for, the losses of the last minute, a storage card and what
  the phone reaches of its memory, a card that doesn't connect, the classes Android offers for a card's memory (said to be Android's,
  on this phone), a card whose answer doesn't fit a `card` message (`nfc/CardFactsTest`: which,
  and why), the phone's limits kept from an earlier run; a card gone out at the next check, every
  second or as a debug build sets it (`nfc/TuningTest`: its extras, out of range left out, its log
  of the cards and their counts).
  The vectors `apdu`, `nfc_timeout`, `classify`, `atr` and `get_data` run in `link/VectorsTest`,
  and `storage` there too, through the card engine on the fake card: each step's calls, in order
  and no others, then the phone's answer.
- **The link itself** (`link/LinkSessionTest`): the reader and the card first, one request at a
  time, the link's commands kept for the faceplate, across an automatic link to the same PC (a
  command left without its answer dropped, the new requests told apart by the link's number),
  cleared by Stop, a link asked for, or each end for good, `ping` answered during a command, 12 s
  of silence, Stop during a command, a link dropped during one, and linking again: 1 s, 5 s after
  `bye` `closing` (the phone says the PC closed, not that it can't reach it), twice as long after
  each failed try, a link failed out of view told so (a PC then not reached says so in its place),
  then "linked again" for 8 s or until a command, a first try that fails included, only while the
  app is on the screen; what the phone tells meanwhile (§10.3), and a command a dropped link left,
  which the next link waits for and Stop ends.
- **The transcripts** (`link/TranscriptsTest`): each of `tests/phone-link`'s transcripts that
  the phone replays (55 of the 68), as their README says, through `PhoneLink` and `CardEngine`
  themselves, with fakes for the PC's end, the transport, the NFC service and the clock: each
  message the phone sends compared with its line, each `phone.expect` checked, nothing more
  sent at the end. A person's event right after a PC's message comes in the same instant,
  before the phone answers it (`stop-before-reader`). ApduStudio's tests replay the same files
  from the PC's side.
  `link/TranscriptsHarnessTest` checks that a phone that strays fails, and says where.
- **The pairing code's scanner** (`scan/QrDecoderTest`): ZXing reads a code that ZXing drew in
  a camera's frame, with its padded rows and some noise.
- **The faceplate fed by the link** (`model/LinkFeedTest`, `model/TrafficTest`): what the display
  shows while pairing, the local network or the camera refused, forgetting a PC, Back, LIVE, a
  PC's key as the window shows keys, the days since it linked on the phone's calendar; linked,
  each command with ApduStudio's words (cleaned, in capitals, acted on never), its answer and
  status word, an error as ISO/IEC 7816-4 counts one, a card lost or a command not sent, a fault
  of the link before, or before a card told since, shown as past, and the round trip from a
  response to its `meaning`.
- **The link's codec** (`link/VectorsTest`, `link/CodecTest`): the vectors of
  `tests/phone-link/vectors.jsonl`, the file ApduStudio's tests read too, for messages, bytes,
  texts, versions, local addresses, pairing codes, fingerprints and comparison values.
- **Pairing, linking, forgetting** (`link/PhoneLinkTest`): `PhoneLink` on a fake transport and
  a fake clock: the comparison value before any connection, `pair` sent again for 130 s, each
  refusal, Stop while the window asks about the phone (`bye`), a PC that forgot the phone, Forget as the link starts (`bye` before `reader`, and
  the PC not kept again), a Keystore that fails, a PC's name with marks stacked
  on one character. **TLS** (`link/TlsTest`): the phone's TLS against a PC
  played by the JVM's, with keys keytool makes at test time: another key, an impostor holding the
  PC's certificate, a handshake dripped past its deadline, a connect cancelled, a close left to io
  (Android refuses TLS's close_notify on the main thread, where the link runs); Android's own TLS
  and Keystore are measured on a phone.
- **The merged manifest** of the release (`ManifestTest`): the application id, exactly the
  permissions the reader and the link need (NFC, vibration, the network and its low latency, the
  camera), NFC required and the camera not, the launcher as the only component other apps reach, no card
  emulation, nothing in a backup or a transfer to a new phone, the phone's theme, a keyboard and
  the navigation taken in place (`configChanges`; `MainActivityTest` checks that a theme change
  keeps the activity running).
- **The list of libraries** of the release (`ThirdPartyTest`), as the build writes it.

## On a phone

With USB debugging on:

```sh
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

A debug build also plays the mockup's states with made-up data, to look at the faceplate
without a card or a PC: `live`, `hold`, `lost`, `place`, `probe`, `pcs`, `pair`, `forget`,
`linking`, `no_network`, `nfc_off`, `nfc_v` and `memory` (storage cards in place).

```sh
adb shell am start -n com.ialto.apdustudio.dev/com.ialto.apdustudio.MainActivity -e demo live
```

To measure how often a card laid still is lost, a debug build takes two extras: how often the
app checks that the card is there (`checkMs`, every 1000 ms otherwise), and how often Android
itself does (`presenceDelayMs`, reader mode's `EXTRA_READER_PRESENCE_CHECK_DELAY`, Android's own
otherwise), each between 50 and 60 000 ms. They hold from the app's start: `-S` stops it first.
A debug build logs each card that comes or goes, with the counts since the start, under the tag
`ApduStudioCards`; with them, each failed command and whether the card was there just after, then,
while the phone is wary of that card, each check of it before a command, with what it saw and how
long it took, and how the command sent after it went. A release build reads no extra and logs
nothing.

```sh
adb shell am start -S -n com.ialto.apdustudio.dev/com.ialto.apdustudio.MainActivity --ei checkMs 3000 --ei presenceDelayMs 1000
adb logcat -s ApduStudioCards
```

Three things of storage cards are Android's and the card's, which only a card on a phone tells:

- whether `NfcV.transceive` gives the card's answer with its flags byte first, as §8.6 reads it:
  a transparent exchange of a read of one block shows the answer as Android gives it;
- whether a MIFARE Classic sector stays authenticated between GENERAL AUTHENTICATE and a READ
  BINARY sent seconds later, through Android's own check of the card, which the app's leaving out
  its own doesn't stop: try with `presenceDelayMs` far apart and close;
- whether a card that didn't answer a frame (`64 01`) is still there for `isConnected()`, or
  Android reports it as a new tag: the log of the cards says which.

## The code

| Folder | What |
|---|---|
| `nfc/` | `CardEngine`, the card as the link and the faceplate see it, behind the ports of `NfcPorts`, with a command's form, its NFC timeout and the outcome of a failure (`Apdu`); `AndroidNfc`, reader mode and each card's technologies, the one place that calls Android's NFC, on the thread of `NfcCalls`, written once over every technology with ISO-DEP as its first channel; each card's facts by technology (`CardFacts`); the PC/SC part 3 ATR, GET DATA and an ISO-DEP card's class `FF` (`Pcsc`); a storage card's class `FF` commands, as a contactless PC/SC reader's firmware carries them out (`StorageCard`); what Android says of the phone and its antenna |
| `link/` | The phone link of `docs/phone-link.md`: its JSON read strictly, its messages, lines and texts, the pairing code, the comparison value, the versions, and the PC's address, local only; the phone's key in the Android Keystore, TLS 1.3 pinned to the PC's key, the PCs kept, `PhoneLink`, which pairs, links, links again and forgets, and `LinkSession`, one link from `hello` to its end, with the log of its commands for the faceplate (`LinkLog`) |
| `feedback/` | The tones and vibrations when a card comes or goes, and the settings kept between runs: those that turn them off, the theme |
| `scan/` | The pairing code's scanner: the back camera through Camera2, each frame read by ZXing, then dropped |
| `model/` | What the faceplate shows (`Panel`, a pure function of the model and the time), the feed from the NFC side and the link (`LinkFeed`), the link's commands with ApduStudio's words (`Traffic`), the demo |
| `ui/` | The faceplate, the scanner, Settings and the licences, drawn with Compose |

The libraries: Kotlin's, kotlinx.coroutines, AndroidX (Activity, Compose UI and Foundation, no
Material), and ZXing's core, which decodes the QR code (the camera is Android's own, Camera2),
all under the Apache License 2.0. The build lists those a build ships, from its
dependencies, in the assets' `licences/THIRD-PARTY.txt`; a library of a group it doesn't know
stops the build until its licence is read and its group added to `apacheLibraries` in
`app/build.gradle.kts`. The fonts are Ubuntu's, unmodified, under the
Ubuntu Font Licence 1.0: Ubuntu Regular is the one in `assets/fonts` at the top of the
repository, copied at build time; the others are in `app/src/main/res/font`. Settings shows the
licences.
