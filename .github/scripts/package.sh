#!/usr/bin/env bash
# Packages the release build of this runner's system into dist/, for CI artifacts and releases:
#   Windows       dist/ApduStudio-windows-<arch>.zip, holding ApduStudio.exe and apdustudio-cli.exe
#   Linux, macOS  dist/ApduStudio-<os>-<arch>.tar.gz, holding a folder of the same name, so that
#                 unpacking it doesn't scatter its files, with ApduStudio and apdustudio-cli and
#                 their execute bit (a plain file would lose it on the way through GitHub).
#   macOS, also   dist/ApduStudio-macos-<arch>.dmg, a disk image holding ApduStudio.app, the window
#                 as a Mac application (started from Finder without a terminal), and a link to
#                 /Applications to drag it to. apdustudio-cli stays in the tarball only: a
#                 command-line program needs no application bundle.
# Each also holds the licences: LICENSE, NOTICE, the font's (assets/fonts/UFL.txt) and the
# crates' (THIRD-PARTY-NOTICES.txt); and the examples folder, all of it, which the README and the
# site point to (the .apdu scripts, the JavaScript scripts and their library, examples/js/lib), but
# for what the scripts write when they run (examples/js/out).
# Run after `cargo build --release`, from the repository's root.
set -euo pipefail

case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  arm64 | aarch64) arch=arm64 ;;
  *) echo "Unknown machine: $(uname -m)" >&2; exit 1 ;;
esac

licences=(LICENSE NOTICE THIRD-PARTY-NOTICES.txt assets/fonts/UFL.txt)
# Every file of examples/, but for examples/js/out; a loop, as macOS's bash 3.2 has no mapfile
examples=()
while IFS= read -r f; do examples+=("$f"); done < <(find examples -path examples/js/out -prune -o -type f -print | sort)
rm -rf dist
mkdir -p dist

# A tarball of the folder ApduStudio-<os>-<arch>: the programs (cp -p keeps their execute bit),
# the licences and the examples.
tarball() {
  local name="ApduStudio-$1-$arch"
  mkdir -p "dist/pkg/$name"
  cp -p target/release/ApduStudio target/release/apdustudio-cli "dist/pkg/$name/"
  for f in "${licences[@]}" "${examples[@]}"; do
    mkdir -p "dist/pkg/$name/$(dirname "$f")"
    cp "$f" "dist/pkg/$name/$f"
  done
  tar -czf "dist/$name.tar.gz" -C dist/pkg "$name"
  rm -rf dist/pkg
}

case "${RUNNER_OS:-$(uname -s)}" in
  Windows | MINGW* | MSYS*)
    mkdir -p dist/pkg/assets/fonts
    cp target/release/ApduStudio.exe target/release/apdustudio-cli.exe dist/pkg/
    for f in "${licences[@]}" "${examples[@]}"; do mkdir -p "dist/pkg/$(dirname "$f")"; cp "$f" "dist/pkg/$f"; done
    # Windows' own tar (bsdtar) writes a zip with / in its paths, as unzip tools expect;
    # PowerShell 5's Compress-Archive writes \.
    (cd dist/pkg && "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -a -cf \
      "../ApduStudio-windows-$arch.zip" ApduStudio.exe apdustudio-cli.exe "${licences[@]}" \
      "${examples[@]}")
    rm -rf dist/pkg
    ;;
  Linux)
    # Refuse an executable that wouldn't start on the oldest supported systems.
    "$(dirname "$0")/check-linux-abi.sh" target/release/ApduStudio
    "$(dirname "$0")/check-linux-abi.sh" target/release/apdustudio-cli
    tarball linux
    ;;
  macOS | Darwin)
    tarball macos
    "$(dirname "$0")/macos-app.sh" "dist/ApduStudio-macos-$arch.dmg"
    ;;
  *)
    echo "Unknown system: ${RUNNER_OS:-$(uname -s)}" >&2
    exit 1
    ;;
esac
ls -l dist
