# AGENTS.md

ApduStudio sends APDUs to smart cards through PC/SC: a window (`ApduStudio`), a terminal program
(`apdustudio-cli`) and an MCP server for agents, on one Rust library, and ApduStudio for Android
(`android/`), which makes a phone a contactless reader for them. This file holds what an agent
changing it wouldn't guess. The rest is in [CONTRIBUTING.md](CONTRIBUTING.md) (the code's
layout, the tests, the checks, a release) and [README.md](README.md) (what the programs do).

## Principles

- **A generic core.** Rust holds what ISO/IEC 7816, ISO/IEC 14443-3, PC/SC and BER-TLV define.
  What a family of cards needs (GlobalPlatform, EMV, Calypso...) goes in JavaScript libraries,
  which scripts `import()` and which declare their reading commands in `apdustudio.json`, not in
  Rust.
- **Read by the standards.** A decoding follows a standard and says which one (ISO/IEC 7816-3 or
  7816-4, PC/SC part 3 or 10). It never guesses: what no standard defines is called proprietary,
  or shown as it is.
- **The card and the person first.** Reading commands go at once. Any other (one that writes,
  verifies a PIN or authenticates, or a CCID escape) waits for the person's approval in the
  window, and is refused without it (`src/mcp/guard.rs`, `src/app/agent.rs`). Never widen what
  counts as reading to make something easier. Test cards only.
- **Made-up values, not a real card's.** An example, a test, the demo card or a screenshot uses
  values made up for ApduStudio: the AID `F0 41 50 44 55 01` (category F, proprietary), the
  `DF 20` counter, the RID `A1 23 45 67 89`. Never a real card's ATR, AID, file layout, key or
  tag, nor the commands or data structures of a specification sold under licence: name a card
  family to say what it is, no more. What ISO/IEC 7816, PC/SC or BER-TLV define is said in our
  own words.
- **One engine.** The window, `apdustudio-cli` and the MCP server share the library
  (`src/lib.rs`, `src/runner.rs`). A feature goes there, not into one of them, so a script that
  passes in the window passes in CI.
- **Nothing else to install.** One executable per system, no runtime; a Linux build needs glibc
  2.28 at most (`.github/scripts/check-linux-abi.sh`). A new dependency must earn its size, its
  licence and the system libraries it links. `THIRD-PARTY-NOTICES.txt` follows `Cargo.lock`
  (`python3 .github/scripts/third-party-notices.py --check`).
- **Tested without hardware.** The fake reader (`reader::fake`), `--demo`, the golden runs and
  the window drawn headless in both themes cover the behaviour. A change of behaviour comes with
  its test.
- **Words that help.** A message says what happened, why, and what to do: the MCP server's
  refusal of a VERIFY names `--allow`. Write for the person at the reader, in plain English.
  `README.md` and `docs/` change with the feature they describe; a change to the JavaScript API
  changes `src/js/apdustudio.d.ts` and `docs/js-api.md` with it.

## Pitfalls

- **The window serves the agents.** Started without `--demo` or `--screenshot`, it takes the
  calls of every `apdustudio-cli mcp` of the person on this machine. While agents work here,
  open it with `--demo`, or capture it:
  `target/debug/ApduStudio --demo examples/demo.apdu --theme dark --screenshot shot.png`.
- **A capture shows what the window holds:** the script's path as it was given, the log's
  folder from the settings. Capture with settings of their own (`APPDATA` on Windows) and a
  script opened by its name, as `CONTRIBUTING.md` says for `docs/screenshot.png`, so no folder
  of yours is published.
- **Leave `target/release` alone** while an MCP client runs `apdustudio-cli mcp` from it: build
  in debug, or with another `CARGO_TARGET_DIR`.
- **Golden runs.** `GOLDEN_UPDATE=1 cargo test golden` only when the change is meant, and commit
  `tests/golden/runs.txt` with it. Never write it again to make a test pass.
- **Live tests only read:** `cargo test real -- --ignored --nocapture`. Send nothing else to a
  real card.
- **Versions.** The version in `Cargo.toml` and `Cargo.lock` go in one commit (the checks build
  with `--locked`), and each version has its section in `CHANGELOG.md`, whose head says which
  number a change raises.
- **Nothing runs on GitHub by itself.** Run `scripts/check.sh` before pushing (`--cross` for the
  other systems, `--android` for the app). Don't raise `rust-toolchain.toml` in passing.
- **The Android app is a project of its own** (Kotlin, Gradle), with its guide in
  `android/README.md`. It shares no code with the Rust side: the two meet in the phone link only,
  `docs/phone-link.md` and the vectors and transcripts of `tests/phone-link/`, which both sides'
  tests read. A change to the protocol changes the document, those files and both sides
  together.
- **Gradle's daemons are shared** by every build on the machine: build with `--no-daemon`, as
  `scripts/check.sh --android` does, and never run `./gradlew --stop`. A new library or version
  needs `gradle/verification-metadata.xml` written again, online, and its diff read
  (`android/README.md`).
- **A phone is the person's.** Ask before installing anything on it, and leave its prompts (USB
  debugging, a permission) to the person.

## Conventions

- Everything in English: code, comments, messages, docs, commit messages.
- A source file starts with the SPDX licence line and the copyright line the others have.
- `scripts/check.sh` runs `cargo fmt --all -- --check` and `cargo clippy --all-targets --locked
  -- -D warnings`: a warning fails the checks.
