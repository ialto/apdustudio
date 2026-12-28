#!/usr/bin/env bash
# Makes the window a Mac application, ApduStudio.app, and puts it in a disk image, for releases:
#
#   .github/scripts/macos-app.sh dist/ApduStudio-macos-arm64.dmg
#
# The image holds ApduStudio.app and a link to /Applications, to drag it to. The bundle holds:
#   Contents/MacOS/ApduStudio   target/release/ApduStudio, as built
#   Contents/Info.plist         its identity (com.ialto.apdustudio), the version from Cargo.toml
#   Contents/Resources/         the licences: LICENSE, NOTICE, THIRD-PARTY-NOTICES.txt and the
#                               font's, at assets/fonts/UFL.txt where NOTICE says; the icon,
#                               ApduStudio.icns, from assets/icon.icns (CONTRIBUTING.md says how
#                               it is rendered from assets/icon.svg)
#
# The bundle is signed ad hoc (codesign -s -), which seals its files but names no developer:
# Gatekeeper still stops it on the first start after a download, until the person allows it (the
# README's Download section says how). Signing with a Developer ID and notarizing need an Apple
# Developer account. Run on macOS after `cargo build --release`, from the repository's root;
# package.sh calls it.
set -euo pipefail

dmg=${1:?usage: macos-app.sh <image.dmg>}
work=$(dirname "$dmg")/app
app="$work/ApduStudio.app"

# CFBundleShortVersionString and CFBundleVersion are numbers and dots only: 1.5.0-rc.1 gives 1.5.0.
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
bundle_version=${version%%[-+]*}
copyright=$(sed -n '2p' NOTICE)

rm -rf "$work"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/assets/fonts"
cp -p target/release/ApduStudio "$app/Contents/MacOS/ApduStudio"
cp LICENSE NOTICE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
cp assets/fonts/UFL.txt "$app/Contents/Resources/assets/fonts/"
cp assets/icon.icns "$app/Contents/Resources/ApduStudio.icns"

# LSMinimumSystemVersion: Rust's aarch64-apple-darwin target builds for macOS 11 and later.
# NSLocalNetworkUsageDescription: the words of macOS's Local Network alert (macOS 15 and later).
# Listening and accepting a phone's connections need no such permission (Apple's TN3179), so no
# alert is expected; the words are there should macOS ask all the same.
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>ApduStudio</string>
	<key>CFBundleExecutable</key>
	<string>ApduStudio</string>
	<key>CFBundleIconFile</key>
	<string>ApduStudio</string>
	<key>CFBundleIdentifier</key>
	<string>com.ialto.apdustudio</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>ApduStudio</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$bundle_version</string>
	<key>CFBundleVersion</key>
	<string>$bundle_version</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>$copyright</string>
	<key>NSLocalNetworkUsageDescription</key>
	<string>ApduStudio listens on your local network for the phones you paired as contactless readers, while Listen for the paired phones is on in Phones...</string>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"

codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

# The image's folder: the application and the link to drag it to.
ln -s /Applications "$work/Applications"
rm -f "$dmg"
# hdiutil now and then fails with "Resource busy" on CI's runners: try again.
for try in 1 2 3; do
  if hdiutil create -volname ApduStudio -srcfolder "$work" -fs HFS+ -format UDZO -ov "$dmg"; then
    break
  fi
  [ "$try" = 3 ] && exit 1
  echo "hdiutil create failed, trying again in 5 seconds" >&2
  sleep 5
done
hdiutil verify "$dmg"
rm -rf "$work"
