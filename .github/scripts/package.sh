#!/usr/bin/env bash
# Packages the release build of this runner's system into dist/, for CI artifacts and releases:
#   Windows       dist/ApduStudio-windows-<arch>.zip, holding ApduStudio.exe and apdustudio-cli.exe
#   Linux, macOS  dist/ApduStudio-<os>-<arch>.tar.gz, holding ApduStudio and apdustudio-cli with
#                 their execute bit (a plain file would lose it on the way through GitHub).
# Each also holds the licences: LICENSE, NOTICE, the font's (assets/fonts/UFL.txt) and the
# crates' (THIRD-PARTY-NOTICES.txt); and the examples, which the README's first steps use with
# --demo (not what they write when they run, examples/js/out).
# Run after `cargo build --release`, from the repository's root.
set -euo pipefail

case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  arm64 | aarch64) arch=arm64 ;;
  *) echo "Unknown machine: $(uname -m)" >&2; exit 1 ;;
esac

root=$(pwd)
licences=(LICENSE NOTICE THIRD-PARTY-NOTICES.txt assets/fonts/UFL.txt)
examples=(examples/demo.apdu examples/js/*.js)
rm -rf dist
mkdir -p dist
case "${RUNNER_OS:-$(uname -s)}" in
  Windows | MINGW* | MSYS*)
    mkdir -p dist/pkg/assets/fonts
    cp target/release/ApduStudio.exe target/release/apdustudio-cli.exe dist/pkg/
    mkdir -p dist/pkg/examples/js
    for f in "${licences[@]}" "${examples[@]}"; do cp "$f" "dist/pkg/$f"; done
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
    tar -czf "dist/ApduStudio-linux-$arch.tar.gz" -C "$root/target/release" ApduStudio \
      apdustudio-cli -C "$root" "${licences[@]}" "${examples[@]}"
    ;;
  macOS | Darwin)
    tar -czf "dist/ApduStudio-macos-$arch.tar.gz" -C "$root/target/release" ApduStudio \
      apdustudio-cli -C "$root" "${licences[@]}" "${examples[@]}"
    ;;
  *)
    echo "Unknown system: ${RUNNER_OS:-$(uname -s)}" >&2
    exit 1
    ;;
esac
ls -l dist
