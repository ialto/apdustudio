# Set up PC/SC on your system

ApduStudio reaches readers through the system's smart card service: WinSCard on Windows,
pcsc-lite and its `pcscd` on Linux, Apple's own PC/SC on macOS. Most readers work as soon as they
are plugged in. This page covers what may need a setting of the system: escape commands to a USB
reader, the commands Windows sends to a card on its own, and who may use `pcscd` on Linux. Each
part says what you see, what to set, how to check it and how to undo it. ApduStudio changes none
of these settings itself.

## Escape commands to a USB reader

An escape command goes to the reader, by SCardControl, and what it does is the reader maker's own:
it can change the reader's settings and, on some readers, reach the card too. ApduStudio first asks
the reader for its features (GET_FEATURE_REQUEST, PC/SC part 10) and uses the control code the
reader gives for FEATURE_CCID_ESC_COMMAND. A reader that lists none gets the system's code:
IOCTL_CCID_ESCAPE (`SCARD_CTL_CODE(3500)`) on Windows, IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE
(`SCARD_CTL_CODE(1)`) with pcsc-lite. `SCARD_CTL_CODE(n)` is `0x00310000 | n << 2` on Windows and
`0x42000000 + n` with pcsc-lite and on macOS, so the same function has a different code from one
system to another. The exchanges say which code was used.

**What you see.** The CCID drivers of Windows and of pcsc-lite refuse escape commands until they
are allowed. ApduStudio then says that the reader refused the escape command, and names the
setting below. A reader that has its maker's own driver may have its own setting: see its
manual.

Allow them only on a reader you use for this: once escape commands are allowed, guarding against
harmful ones is up to the reader ([Microsoft][ms-ccid]).

### Windows

**Setting.** Windows' USB CCID driver lets escape commands through for a reader whose
`EscapeCommandEnable` value, a DWORD, isn't 0. Since Windows 7, the value goes in the reader's
`WUDFUsbccidDriver` key, under `Device Parameters` ([Microsoft][ms-ccid]):

```
HKLM\SYSTEM\CurrentControlSet\Enum\<the reader's instance path>\Device Parameters\WUDFUsbccidDriver
```

The instance path, `USB\VID_…&PID_…\…`, is in Device Manager (the reader's properties, Details,
"Device instance path"), or in PowerShell:

```powershell
Get-PnpDevice -Class SmartCardReader | Select-Object FriendlyName, InstanceId
```

In a PowerShell or Command Prompt run as administrator, with that path in place of
`<InstanceId>`:

```
reg add "HKLM\SYSTEM\CurrentControlSet\Enum\<InstanceId>\Device Parameters\WUDFUsbccidDriver" /v EscapeCommandEnable /t REG_DWORD /d 1 /f
```

Microsoft doesn't say whether the driver reads the value at once: if the reader still refuses,
unplug it and plug it in again.

**Check.** This lists the readers that have the value, and needs no administrator:

```
reg query "HKLM\SYSTEM\CurrentControlSet\Enum\USB" /s /v EscapeCommandEnable
```

Then send, from the window's CCID escape, an escape command that the reader's manual gives: an
answer in place of the refusal means the driver lets it through.

**Undo.** As administrator, then unplug the reader and plug it in again:

```
reg delete "HKLM\SYSTEM\CurrentControlSet\Enum\<InstanceId>\Device Parameters\WUDFUsbccidDriver" /v EscapeCommandEnable /f
```

### Linux, and other systems with pcsc-lite

**Setting.** The CCID driver reads its options from `ifdDriverOptions` in its `Info.plist`. The
bit `0x01`, DRIVER_OPTION_CCID_EXCHANGE_AUTHORIZED, lets escape commands through
IOCTL_SMARTCARD_VENDOR_IFD_EXCHANGE; the value is `0x0000` by default, and its other bits choose
other things, such as the voltages tried on a contact card ([CCID's Info.plist][ccid-plist]).
Keep them and add `0x01`: `0x0000` becomes `0x0001`. Without the bit, the driver passes only a
few commands of particular readers ([CCID's SCARDCONTROL.md][ccid-control]).

A driver built from its sources keeps the file in
`/usr/local/pcsc/drivers/ifd-ccid.bundle/Contents/Info.plist` ([CCID's README][ccid-readme]); a
distribution's package keeps it in its own drivers folder. To find it:

```sh
find / -path '*ifd-ccid.bundle/Contents/Info.plist' 2>/dev/null
```

Change it as root. The driver reads the file when it starts: unplug every CCID reader and plug
them in again, or restart `pcscd` ([CCID's README][ccid-readme]), for example with
`sudo systemctl restart pcscd`.

**Check.** ApduStudio's **Reader info** lists the features the reader gives: the CCID driver lists
FEATURE_CCID_ESC_COMMAND only when the bit is set ([the CCID driver's author][blog-esc]). Then
send an escape command from the reader's manual, as on Windows. To see what the driver does with
it, stop `pcscd` and run it in the foreground with the driver's log ([CCID][ccid-home]):

```sh
sudo LIBCCID_ifdLogLevel=0x000F pcscd --foreground --debug --apdu --color | tee -i log.txt
```

Ctrl+C ends it; then start the service again.

**Undo.** Put the value back as it was, then unplug the readers or restart `pcscd`.

### macOS

macOS has its own PC/SC, built on its CryptoTokenKit ([pcsc-lite][pcsclite-home]), and its own
build of the CCID driver, in `/usr/libexec/SmartCardServices/drivers/ifd-ccid.bundle`
([the CCID driver's author][blog-elcapitan]). System Integrity Protection guards `/usr`: only
processes signed by Apple may change it ([Apple][apple-sip]). The driver's `Info.plist` can't be
changed, so escape commands aren't available with Apple's driver, but for the few it lets through
by itself. Don't turn System Integrity Protection off for this: it guards the whole system.

**Check.** **Reader info** lists FEATURE_CCID_ESC_COMMAND only when the driver allows escape
commands. A reader maker's driver goes in `/usr/local/libexec/SmartCardServices/drivers/`
([the CCID driver's author][blog-elcapitan]), and may have a setting of its own: see its manual.

## Windows sends its own commands to a card

**What you see.** When a card is inserted, Windows looks for a driver for it before ApduStudio
sends anything: it reads the ATR, then selects applications and reads files on the card, with
SELECT, GET DATA, GET RESPONSE and READ BINARY ([Microsoft][ms-discovery]). The Certificate
Propagation service reads the certificates on the card too, and must run for that search to work
([Microsoft][ms-certprop]). ApduStudio doesn't see these exchanges: the card it connects to may
already have an application or a file selected.

**What you lose by turning them off.** With Smart Card Plug and Play off, Windows installs no
driver when a card is inserted. With certificate propagation off, the card's certificates aren't
copied to your certificate store, and applications such as Outlook can't use them
([Microsoft][ms-gpo]). Turn them off on a PC kept for testing cards; seldom on the one you sign
in to or sign with a card.

**Setting.** In the Group Policy editor (`gpedit.msc`), under
Computer Configuration\Administrative Templates\Windows Components\Smart Card, set "Turn on
Smart Card Plug and Play service" to Disabled, and if the certificates' reading is in your way,
"Turn on certificate propagation from smart card" as well. Neither needs a restart
([Microsoft][ms-gpo]).

The two policies write `EnableScPnP` under `HKLM\SOFTWARE\Policies\Microsoft\Windows\ScPnP` and
`CertPropEnabled` under `HKLM\SOFTWARE\Policies\Microsoft\Windows\CertProp`; Microsoft doesn't
give their data, so this page gives no command to write them on a Windows without the Group
Policy editor, such as Windows Home ([Microsoft][ms-csp]).

**Check.** In the Group Policy editor, or with the values: when one is missing, its policy isn't
configured, which for Microsoft is the same as Enabled ([Microsoft][ms-gpo]).

```
reg query "HKLM\SOFTWARE\Policies\Microsoft\Windows\ScPnP" /v EnableScPnP
reg query "HKLM\SOFTWARE\Policies\Microsoft\Windows\CertProp" /v CertPropEnabled
```

**Undo.** In the Group Policy editor, set the policies back to Not Configured.

## Who may use pcscd on Linux

Installing and starting `pcscd` is in the README's [Download](../README.md#download).

**What you see.** ApduStudio finds no reader, or is refused one, for one user or one session but
not another.

**Setting.** `pcscd` may ask polkit who can use it: polkit is on by default on GNU/Linux and
FreeBSD. Two actions are checked: `org.debian.pcsc-lite.access_pcsc`, to use `pcscd`, and
`org.debian.pcsc-lite.access_card`, to use a reader. A rule in `/etc/polkit-1/rules.d/`, which
polkit reads as it does the packages' `/usr/share/polkit-1/rules.d/` ([polkit][polkit]), can allow
a user one or both: pcsc-lite's README.polkit gives an example ([pcsc-lite][pcsc-polkit]).

**Check.** Run ApduStudio again as that user, or in that session.

**Undo.** Remove the rule's file.

[ms-ccid]: https://learn.microsoft.com/en-us/previous-versions/windows/hardware/design/dn653571(v=vs.85)
[ms-discovery]: https://learn.microsoft.com/en-us/windows-hardware/drivers/smartcard/discovery-process
[ms-certprop]: https://learn.microsoft.com/en-us/windows/security/identity-protection/smart-cards/smart-card-certificate-propagation-service
[ms-gpo]: https://learn.microsoft.com/en-us/windows/security/identity-protection/smart-cards/smart-card-group-policy-and-registry-settings
[ms-csp]: https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-smartcard
[ccid-home]: https://ccid.apdu.fr/
[ccid-readme]: https://github.com/LudovicRousseau/CCID/blob/master/README.md
[ccid-plist]: https://github.com/LudovicRousseau/CCID/blob/master/src/Info.plist.src
[ccid-control]: https://github.com/LudovicRousseau/CCID/blob/master/SCARDCONTROL.md
[blog-esc]: https://blog.apdu.fr/posts/2011/10/featureccidesccommand/
[blog-elcapitan]: https://blog.apdu.fr/posts/2015/10/os-x-el-capitan-and-smart-cards-status/
[pcsclite-home]: https://pcsclite.apdu.fr/
[pcsc-polkit]: https://github.com/LudovicRousseau/PCSC/blob/master/doc/README.polkit
[polkit]: https://www.freedesktop.org/software/polkit/docs/latest/polkit.8.html
[apple-sip]: https://support.apple.com/en-us/102149
