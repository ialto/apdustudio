# Contributing to ApduStudio

What the README leaves to those who change ApduStudio: how the code is laid out, the tests, the
checks before pushing, the workflows, how a release is published, where the studies of a feature
go, and where the Android app stands. Rust's version is the one in `rust-toolchain.toml`.

## Code

| Module | Role |
|---|---|
| `reader.rs` | The `CardSystem` / `CardLink` traits: real PC/SC (`pcsc` crate), plus a scriptable fake reader |
| `worker.rs` | The thread that owns the PC/SC service and the card connection |
| `card.rs` | Transmit (and following 61xx and 6Cxx), the standard control codes, Reader info (attributes, part 10 features) and the texts for their results and errors |
| `lib.rs` | The library both programs use; `main.rs` starts the window, `bin/apdustudio-cli.rs` the terminal program |
| `cli.rs` | `apdustudio-cli`: its entry point and exit codes; in `cli/`, the command line (`args.rs`), the runs (`run.rs`), the terminal as a script's host (`terminal.rs`), JSON lines (`json.rs`), `--watch` (`watch.rs`) and `init` (`init.rs`) |
| `iso.rs` | ISO 7816-4: status word meanings, command fields, instruction names, hex dump |
| `decode/` | The detail's decoding: fields and their text (`mod.rs`), the ATR (`atr.rs`: ISO/IEC 7816-3, historical bytes per 7816-4, PC/SC part 3 contactless), the command header and case and the status word category (`apdu.rs`) |
| `tlv.rs` | Answer data read as BER-TLV, with the ISO/IEC 7816-4 tag names and codings |
| `scenario.rs` | The `.apdu` format: reading (with the line of a mistake), writing, hex and answer comparison |
| `fuzz.rs` | Tests with pseudo-random inputs, from a fixed seed, for what reads a card's, a file's or a person's bytes and text (the ATR, commands and answers, BER-TLV, `.apdu` scripts): nothing may panic |
| `runner.rs` | A run, one command per step, to the card or the reader, with its report (also the log's layout); JavaScript runs use it to judge and count their commands |
| `js/` | JavaScript scripts: the engine on its own thread (`engine.rs`), the requests it sends to its host (`host.rs`), the native functions (`native.rs`), the run's accounts (`session.rs`), file permissions (`fs.rs`), the API's modules written in JavaScript (`lib/`) and `apdustudio.d.ts` |
| `crypto.rs` | DES, TDES, AES, CMAC, ISO/IEC 9797-1 MACs, SHA and HMAC, for `apdustudio/crypto` |
| `journal.rs` | The log file |
| `settings.rs` | The settings kept between runs (`ApduStudio.toml`) |
| `stack.rs` | The version of the system's smart card stack, for About |
| `demo.rs` | `--demo`: the fake reader with a scripted card |
| `icon.rs` | The icon's and Ialto's logo's pixels, for the window, About and the help |
| `pk.rs` | RSA and elliptic curves, for `rsa` and `ec` in `apdustudio/crypto` |
| `mcp.rs` | The MCP server: JSON-RPC over standard input and output, the tools' and prompts' descriptions |
| `mcp/` | The window's channel for agents (`channel.rs`: a named pipe on Windows, a Unix socket elsewhere), which commands only read (`guard.rs`), the prompts (`prompts.rs`) |
| `cli/mcp.rs` | An agent's session: its connection, its tools, served by `apdustudio-cli mcp` or in the window |
| `app/` | The window: state and frame loop (`mod.rs`), `actions/` (the connection, the readings, sending), `run` (`.apdu` runs), `script/` (JavaScript runs: opening, the run, its requests, its readers, the editor and library folders), `console` (the JavaScript console), `agent` (agents' calls and approvals), `decoders` (registered decoders), `editor` (the external editor), `editing`, `files`, `transcript` (the exchanges), `view/` (the panels: connection bar, Script panel of each kind, exchanges, command bar), `detail`, `dialogs`, `help/` (the help, its topics in `topics.rs`), `widgets` (theme) |

The icon is "AP" over "DU", white and amber on a slate square, drawn with strokes rather than a
font. Its source is `assets/icon.svg`, with `assets/icon-small.svg` (heavier strokes, less margin)
for 16 to 32 pixels. `assets/icon-256.png` (the window, About, the help), `assets/icon.ico`
(16 to 32 px from the small drawing, 48 to 256 px from the other) and `assets/icon.icns` (the
macOS application) are rendered from them, for example with
[resvg](https://github.com/linebender/resvg); render them again when an SVG changes. On Windows,
`build.rs` puts the `.ico` and the version details into the executable, which needs the Windows
SDK's resource compiler (`rc.exe`, installed with Visual Studio's C++ tools).

For the `.icns`, render the small drawing at 16 and 32 px and the other at 64, 128, 256, 512 and
1024 px, name the files as macOS expects them in a folder `icon.iconset` (`icon_16x16.png`, 16
px; `icon_16x16@2x.png` and `icon_32x32.png`, 32 px; `icon_32x32@2x.png`, 64 px;
`icon_128x128.png`, 128 px; `icon_128x128@2x.png` and `icon_256x256.png`, 256 px;
`icon_256x256@2x.png` and `icon_512x512.png`, 512 px; `icon_512x512@2x.png`, 1024 px), then on
a Mac: `iconutil -c icns icon.iconset -o assets/icon.icns`. `.github/scripts/macos-app.sh` puts it
in the application as `ApduStudio.icns`, which its `Info.plist` names.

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
Leave Card, so any card can stay in the reader. One opens a direct connection to the first
reader, which holds it for a moment: not while another program works with that reader.

`the_golden_runs_are_unchanged` compares the statuses, what was sent, the log and the exchanges
of several script runs in the window with `tests/golden/runs.txt` (times and folders left out).
A change of behaviour fails it; when the change is meant, write the file again and commit it
with the change, so the review shows what changed:

```sh
GOLDEN_UPDATE=1 cargo test golden
```

`tests/cli.rs` starts `apdustudio-cli` itself on the demo readers, with a settings folder of
its own: the arguments and exit codes, every example of `examples/js`, the MCP server over its
standard input and output. The fake reader (`reader::fake`) scripts what a card does: answers
once (`answer_once`) or computed (`respond`), an operation that fails once (`fail_next`), a card
taken out (`set_card(None)`), after which the connection answers `SCARD_W_REMOVED_CARD` until it
reconnects, as PC/SC does.

To look at the window after a change, capture it with the demo reader (the capture runs the
script and opens the first answer in detail; `--show help`, `--show about` or `--show approval`
captures those):

```sh
target\release\ApduStudio.exe --demo examples\demo.apdu --theme dark --screenshot shot.png
```

The README's picture, `docs/screenshot.png`, is `examples/first-steps.apdu` captured this way,
in the light theme. The window shows the script's path as it was given and the log's folder from
the settings, so capture it from the `examples` folder, with settings of its own whose log goes
to `C:\Tools\ApduStudio\ApduStudio.log`, as the Download section suggests; your settings would
show your folders (Git Bash, the debug build; keep the mouse off the window, where a tooltip
would show):

```sh
mkdir -p /tmp/shot/ApduStudio
printf "version = 1\nlog_file = 'C:\\\\Tools\\\\ApduStudio\\\\ApduStudio.log'\n" > /tmp/shot/ApduStudio/ApduStudio.toml
cd examples && APPDATA=/tmp/shot ../target/debug/ApduStudio.exe --demo first-steps.apdu --theme light --screenshot ../docs/screenshot.png
```

Checks are run locally, before pushing; GitHub's CI minutes are kept for releases:

```sh
scripts/check.sh                    # the version's notes, format, clippy and the tests, for this system
scripts/check.sh --cross            # also clippy for the other systems' targets
scripts/check.sh --cross --release  # and the release build
scripts/check.sh --android          # also the Android app's unit tests and lint
```

`--cross` checks the targets rustup has (`rustup target add x86_64-unknown-linux-gnu
aarch64-apple-darwin x86_64-pc-windows-msvc`). Clippy doesn't link, so no PC/SC library for the
other system is needed, but each target needs a C compiler: QuickJS is C, and its build script
compiles it even for clippy, with the compiler that `CC_<target>` names
(`CC_x86_64_unknown_linux_gnu`, `CC_aarch64_apple_darwin`), or `x86_64-linux-gnu-gcc` for Linux.
A target without one is skipped, and the checks end by naming it.

Nothing on GitHub runs by itself, neither for pull requests nor for pushes to `main`:

| Workflow | When | What |
|---|---|---|
| `release.yml` | A version tag `vX.Y.Z` | The checks on Windows, Linux and macOS (`ci.yml`), the three builds (`build.yml`), then the release, with the version's section of `CHANGELOG.md` as its notes and an attestation of each file |
| `ci.yml` | By hand: Actions, CI, Run workflow | The checks on Windows and Linux; macOS and the builds if ticked |
| `build.yml` | By hand: Actions, Build, Run workflow | The three builds, kept as the run's artifacts for 90 days |
| `android-release.yml` | An app tag `android-vX.Y.Z`, or by hand to rehearse | ApduStudio for Android: its checks and its App Bundle; for a tag, the bundle signed, then sent to Google Play's internal test ([android/RELEASING.md](android/RELEASING.md)) |
| `android-listing.yml` | By hand: Actions, Android listing, Run workflow | The app's store listing, checked by Google Play, or sent if ticked |
| `pages.yml` | By hand: Actions, Pages, Run workflow, with the branch, tag or commit to publish | The documentation site on GitHub Pages, from that ref's Markdown and `site/`; its home offers the latest release ([site/README.md](site/README.md)) |

Linux is built in an AlmaLinux 8 container, so the executable needs glibc 2.28 at most;
`.github/scripts/check-linux-abi.sh` refuses a build that needs a newer glibc or links a library
not every system has. It can check any Linux build: `check-linux-abi.sh target/release/ApduStudio`
(`MAX_GLIBC` sets another limit). Then the build is started on eleven distributions, in their
containers, with only the packages the Download section lists: under Xvfb, with Mesa's software
OpenGL, `ApduStudio --demo --screenshot` must draw its window and save it. The screenshots are
the run's `screenshot-*` artifacts, kept for a week.

## Publishing a release

1. Set the version in `Cargo.toml` (the app reads it from there), then run `cargo build` once: it
   writes the version into `Cargo.lock`, which goes in the same commit. The first line of
   `src/js/apdustudio.d.ts` and of `docs/js-api.md` names it too (a test checks the first). The checks and the
   workflows build with `--locked`, so they refuse a `Cargo.lock` that isn't up to date.
2. Add the version's section to [CHANGELOG.md](CHANGELOG.md), dated the day of the tag: it
   becomes the release's notes. `scripts/check.sh` and the Release workflow refuse a version
   without one.
3. Merge, then tag the merged `main` and push the tag with git:
   `git switch main && git pull && git tag vX.Y.Z && git push origin vX.Y.Z`. The Release
   workflow checks and builds, then creates the release, with the builds and the notes. It
   refuses a tag that doesn't match `Cargo.toml`, or that already has a release: don't publish
   one from GitHub's Releases page, which creates the tag along with an empty release.
4. Once the release is out, publish the site (Actions, Pages, Run workflow, `main`): its home
   then offers the new version.

The release holds the three archives, the macOS disk image and `SHA256SUMS.txt`, their SHA-256.
On macOS, `.github/scripts/package.sh` also makes `ApduStudio.app` (`.github/scripts/macos-app.sh`:
the window, its `Info.plist` with the version from `Cargo.toml`, the licences), signs it ad hoc
and puts it in `ApduStudio-macos-arm64.dmg`, with a link to Applications; `apdustudio-cli` stays
in the archive, with its icon, `assets/icon.icns`. The application isn't signed with a Developer
ID nor notarized, which needs an Apple Developer account: the README's Download section says how
to allow its first start. To try it on a Mac, after `cargo build
--release`: `.github/scripts/package.sh`, then open `dist/ApduStudio-macos-arm64.dmg`.

The Release workflow attests every file `SHA256SUMS.txt` lists
(`actions/attest-build-provenance`): the attestation ties the file's SHA-256 to the workflow,
the tag and the commit, and `gh attestation verify <file> --repo ialto/apdustudio` checks it.

To move to a newer Rust: set its version in `rust-toolchain.toml`, run `scripts/check.sh
--cross`, and fix what its lints find, before a tag rather than on its day.

## The Android app

ApduStudio for Android, which makes a phone a contactless reader, is in `android/`: a Gradle
project of its own, in Kotlin with Compose, that shares no code with the Rust one. Its
[README](android/README.md) says how to build it, test it and put it on a phone, and how its
code is laid out. An app tag (`android-vX.Y.Z`) has the Android release workflow build it, as
[android/RELEASING.md](android/RELEASING.md) says, and no release ships it yet.

The two sides meet in the phone link only. [docs/phone-link.md](docs/phone-link.md) is its
specification, and `tests/phone-link/` holds what both sides' tests read: `vectors.jsonl`, and
the transcripts each side replays from its end, as its
[README](tests/phone-link/README.md) says. A change to the protocol changes the document, those
files and both sides together; a change to one side alone leaves the files as they are.

`scripts/check.sh --android` runs the app's unit tests (`:app:testDebugUnitTest`, on the JVM
with Robolectric, no phone needed) and lint (`:app:lintDebug`). It needs JDK 17 and the Android
SDK, as `ANDROID_HOME` or `sdk.dir` in `android/local.properties`, and is skipped without them,
saying so. It runs Gradle offline, so it fetches nothing: Gradle and what the build needs come
from the caches that a first run of the same tasks filled, online (`./gradlew
:app:testDebugUnitTest :app:lintDebug` from `android/`), Robolectric's Android jar too. It runs
without a daemon: `./gradlew --stop` would stop every Gradle daemon on the machine, other builds' too.

## Studies

A study weighs a feature before it is built: what people need, what the platforms allow, the
options, the one chosen and why, what was measured. Each is a Markdown file in `docs/studies/`,
written for a visitor of this repository and kept factual: it cites its sources, says what
wasn't verified, and uses made-up values in its examples, as the rest of the repository does.
Under its title, a line gives its status:

- `**Status:** proposed on <date>.` while it waits for a decision;
- `**Status:** decided on <date>; not implemented.` once its choices are made;
- `**Status:** implemented in X.Y.Z.` once the feature has shipped;
- `**Status:** replaced by <its successor>.` when another study or document takes over.

A study is never the reference. When the feature ships, what must last (how to use it, its
limits, its rules) goes into the README, `docs/` or AGENTS.md, and the study stays as the record
of the choices, its status updated. The site doesn't publish the studies:
`site/scripts/sync-docs.mjs` takes a fixed list of files.
