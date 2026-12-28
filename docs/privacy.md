# Privacy policy: ApduStudio for Android

In effect from 28 December 2026.

ApduStudio for Android makes a phone a contactless reader for ApduStudio, the program on your PC.
Ialto publishes it, free and open source under the Apache License 2.0; its code is at
https://github.com/ialto/apdustudio, in its android folder.

## In short

The app collects no personal data. It has no account, no ads, no analytics and no crash
reporting of its own, and it sends nothing to Ialto or to anyone else. What it reads from a card
goes only to the PC you paired it with, on your local network.

## What the app reads, and where it goes

- The card you lay on the phone. The app shows what the card gives as it arrives, such as its
  identifier, and sends it no command of its own. Linked to a PC, it carries out the commands
  ApduStudio sends, as a PC/SC reader does, and passes the card's answers to that PC and no other.
- The pairing code. While you pair, the camera reads the QR code ApduStudio shows on your PC.
  Each frame is read on the phone and let go at once: none is kept or sent.
- The link to your PC. The phone links only to the PCs you paired, at addresses of your local
  network, over TLS 1.3 tied to each PC's own key, so that no other machine can read the link or
  pass for your PC. It tells the PC the phone's model, the app's version, the size of the
  commands the phone's NFC takes, and what it reads of the card. Nothing goes through a server,
  Ialto's or anyone else's.

## What the app keeps on the phone

- The PCs you paired: for each, its name, its key, its port and local addresses, when you paired
  it and when it last linked.
- The phone's own key for the link, in the Android Keystore, which never lets it out.
- Your settings: sound, vibration, theme, and the command sizes the phone's NFC takes.

They stay in the app's own storage, which no backup takes, nor a transfer to a new phone. FORGET
removes a PC; uninstalling the app removes everything.

The exchanges the app shows stay in its memory only: it writes none to a file or to Android's
log. Some phones keep a log of their own of NFC traffic, which goes into bug reports: that log is
Android's, not the app's. So is the picture of the app as you left it, which Android's recent apps
screen keeps.

## The permissions it asks for

- NFC: to read the card laid on the phone.
- Camera: to read the pairing code. Android asks you the first time you scan.
- Internet and local network: for the link to your PC, on your local network only. From Android
  17, Android asks you before the first link.
- Vibration: a short vibration for your touches and when a card comes or goes; Settings turns it
  off.
- Wake lock: to keep Wi-Fi quick while a PC is linked and the app is on the screen.

## Google Play

Google Play installs and updates the app, under Google's own privacy policy. Google gives Ialto
counts of installs and, from phones whose owners let Android share usage and diagnostics with
Google, reports of the app's crashes; none of them says who you are.

## Children

The app is a tool for people who work with smart cards. It is not meant for children.

## ApduStudio on the PC

ApduStudio, the program on your PC, sends nothing to Ialto either: it has no update check, no
analytics and no account. It listens for your paired phones only when you ask it to, on your
local network.

## Changes and contact

A change to this policy is published here and in the app, with a new date; the repository keeps
every earlier version. Questions: apdustudio@ialto.com, or an issue at
https://github.com/ialto/apdustudio/issues.
