#!/usr/bin/env bash
# The checks CI doesn't run by itself: run them before pushing. From the repository's root:
#
#   scripts/check.sh            the version's notes in CHANGELOG.md, format, clippy and tests,
#                               for this system
#   scripts/check.sh --cross    also clippy for the other systems (Windows, Linux, macOS targets
#                               that rustup has: rustup target add x86_64-unknown-linux-gnu
#                               aarch64-apple-darwin x86_64-pc-windows-msvc)
#   scripts/check.sh --release  also the release build (target/release/ApduStudio)
#
# The flags combine. Cross-checking needs no PC/SC library for the other system, since clippy
# doesn't link, but it needs a C compiler for it: QuickJS is C, and its build script compiles it
# even for clippy. Name one in CC_<target> (CC_x86_64_unknown_linux_gnu...), or have
# x86_64-linux-gnu-gcc for Linux; a target without one is skipped, and named at the end. It uses
# its own target folder, target/cross, so the normal builds aren't redone.
set -euo pipefail

cross=0
release=0
for arg in "$@"; do
  case "$arg" in
    --cross) cross=1 ;;
    --release) release=1 ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
  esac
done

export CARGO_INCREMENTAL=0
step() { printf '\n== %s\n' "$*"; }

step "changelog"
# The Release workflow publishes the version's section as the release's notes, and refuses a
# tag without one.
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
.github/scripts/changelog-section.sh "$version" > /dev/null
echo "CHANGELOG.md has a section for $version"

step "third-party notices"
# The release archives ship THIRD-PARTY-NOTICES.txt: it must follow Cargo.lock.
if python3 --version > /dev/null 2>&1; then py=python3; else py=python; fi
"$py" .github/scripts/third-party-notices.py --check
step "format"
cargo fmt --all -- --check

step "clippy"
cargo clippy --all-targets --locked -- -D warnings

step "tests"
cargo test --locked

# The C compiler the cc crate would take for target $1, as rquickjs-sys's build script asks it:
# CC_<target> or TARGET_CC, else its default name for Linux. A macOS or Windows target needs one
# named: cc's default there is the other system's own compiler.
c_compiler() {
  local named
  named=$(printenv "CC_$1" || printenv "CC_${1//-/_}" || printenv TARGET_CC || true)
  if [ -n "$named" ]; then
    echo "$named"
  elif [[ "$1" == *-linux-gnu ]] && command -v "${1%%-*}-linux-gnu-gcc" > /dev/null; then
    echo "${1%%-*}-linux-gnu-gcc"
  fi
}

skipped=()
if [ "$cross" = 1 ]; then
  host=$(rustc -vV | sed -n 's/^host: //p')
  installed=$(rustup target list --installed)
  for target in x86_64-pc-windows-msvc x86_64-unknown-linux-gnu aarch64-apple-darwin; do
    [ "$target" = "$host" ] && continue
    if ! grep -qx "$target" <<< "$installed"; then
      echo "skipping $target: not installed (rustup target add $target)"
      skipped+=("$target")
      continue
    fi
    if [ -z "$(c_compiler "$target")" ]; then
      echo "skipping $target: no C compiler for it, which QuickJS needs even for clippy" \
        "(name one in CC_${target//-/_}; see the comment at the top of this script)"
      skipped+=("$target")
      continue
    fi
    step "clippy for $target"
    # pcsc-sys looks for the PC/SC library only to link, which clippy doesn't do.
    PCSC_LIB_DIR="${PCSC_LIB_DIR:-/tmp}" CARGO_TARGET_DIR=target/cross \
      cargo clippy --target "$target" --all-targets --locked -- -D warnings
  done
fi

if [ "$release" = 1 ]; then
  step "release build"
  cargo build --release --locked
  ls -l target/release/ApduStudio* 2>/dev/null | grep -v '\.d$' || true
fi

if [ ${#skipped[@]} -gt 0 ]; then
  printf '\nAll checks passed, but clippy skipped: %s.\n' "${skipped[*]}"
else
  printf '\nAll checks passed.\n'
fi
