# Installing and updating

How Transom goes onto a disk, and how an installed Transom takes updates
(design 2.3; roadmap steps 13 and 14).

## Installing

**Install Transom** is in the live disc's start menu (only there). It
asks, a step at a time:

1. **Which disk**: every disk of 16 GB or more, with its size and model,
   except the disc or stick Transom is running from. Everything on it is
   erased, unless you keep what is there (below). The non-free firmware
   pack is chosen on the next screen (on by default; `hardware.md`).
2. **What the computer is for**: **Desktop**, **Server** (no desktop, nor
   its services: the Server profile, `roles.md`) or **Both** (the desktop,
   with server roles switched on later in Settings).
3. **Time zone and keyboard**: every zone, and the common layouts (more
   in Settings afterwards).
4. **Names and your account**: the computer's name, your name, your
   account name (suggested from your name) and its password. This first
   account is an administrator. **Encrypt my files and settings** (for
   laptops especially) encrypts the data partition with a passphrase of
   its own (LUKS2): Transom asks for it at every start, before anything
   uses the data disk. Without it the data can't be read, by anyone.

Then a summary, and **Install** asks once on the secure prompt. It takes a
few minutes; **Restart** at the end (remove the disc or stick first), and
the installed Transom asks you to sign in. The password goes to the
installer service directly, never on a command line.

The same, without the screens, from the live disc's terminal (no account
or settings: the installed system starts as the live session until one is
added):

```
lsblk                          which disk is which (sda, nvme0n1, vda ...)
transom admin install sda      erases sda and installs Transom on it
transom reboot                 remove the disc or stick first
```

The prompt names the disk, its model and size, and says everything on it
is erased. The live session's drives on that disk (it mounts the PC's own
disks read-only, as D:, E: ...) are let go of first. The disk needs at least 16 GB. Transom refuses the disc it is
running from and any disk with a mounted partition (a data disk in use).

### Beside Windows or another system

On a UEFI PC, Transom can go in the free space of a disk that already
holds Windows (or another system), keeping it. Make the room first, in
that system: in Windows, **Disk Management**, right-click the C: drive,
**Shrink Volume** by 16 GB at least (more for your files and games). Then
start the live disc *the UEFI way* (the firmware's boot menu names the
stick twice; choose the "UEFI" one), and in **Install Transom** choose the
disk and tick **Keep what is on this disk**. From the terminal:

```
transom admin install sda --beside
```

Transom's partitions (`TRANSOM-SYSTEM`, `TRANSOM-SWAP`, `TRANSOM-DATA`)
go in the largest free stretch; the partitions already there are left as
they are. GRUB goes in the disk's own EFI system partition, in
`EFI/transom` (and in the fallback path `EFI/BOOT` only when nothing uses
it), with a firmware boot entry named **Transom**, put first. GRUB's menu
then has an entry for each system found there (**Windows**: press **W**
during the countdown, 5 seconds), and Windows' drives appear in Transom
as other drives do (`desktop.md`). Test: `install-beside`.

The disk gets this layout (GPT):

| Partition | Size | Holds |
|---|---|---|
| `BIOS-BOOT` | 1 MiB | GRUB, for PCs that start in BIOS (legacy) mode |
| `EFI` | 300 MiB | GRUB, for UEFI PCs (FAT32, the standard removable path `EFI/BOOT/BOOTX64.EFI`) |
| `TRANSOM-SYSTEM` | 8 GiB | the two system slots, `/transom/A` and `/transom/B`, and GRUB's menu (ext4) |
| `TRANSOM-SWAP` | the memory's size, at most 16 GiB | swap: where hibernation saves memory, and room when memory runs short; encrypted with the data's passphrase when the data is (smaller or none on a small disk, so data keeps 6 GB) |
| `TRANSOM-DATA` | the rest | settings, people's folders, programs (ext4): the data disk |

Each slot holds one Transom system: its kernel and initramfs, the system
image and its dm-verity hash tree, the non-free firmware pack (when the
image has one), its boot entry (`slot.cfg`) and its signed manifest. The
entry has two forms: with the firmware pack and microcode, and without
them when GRUB's environment says `nonfree=no` (the installer's choice,
or `transom admin firmware off`; docs/hardware.md). A slot also brings
its own boot menu entries (`menu.cfg`, from the eighth update: the memory
test, with memtest86+'s files), which the boot menu takes from the slot
it is starting, so a new entry comes with an update without the shared
menu changing. The
live disc's files go to slot A, each checked against the manifest as it is
copied. One disk works in both BIOS and UEFI PCs.

The installed system finds its system partition by name and its data
partition by label, so it doesn't matter which port the disk is on.

## Secure Boot

PCs sold with Windows start only programs signed with keys their firmware
trusts (Microsoft's): Secure Boot. Transom starts with it on, through a
chain where each step checks the next:

1. **shim** (`shimx64.efi`), signed by Microsoft: Fedora's build, used as
   it is (a signed program can't be rebuilt). It trusts what Microsoft
   signs and the *Machine Owner Keys* (MOK) the PC's owner has enrolled.
2. **GRUB** (`grubx64.efi`), signed with Transom's key, every module
   built in (Secure Boot allows no loading).
3. **A signed kernel image** per entry (`transom.efi`, `live.efi` ...):
   the kernel, transom-boot and the command line with the system image's
   root hash, in one file, signed with Transom's key. Secure Boot covers
   it whole, so nothing can change what it starts.
4. **The system image**, checked block by block against that root hash
   by dm-verity (as on every start).

**The first time**, the PC doesn't know Transom's key: shim says
*Verification failed* and opens **MokManager** (a blue screen). Choose
*Enroll key from disk*, the disc or stick, `ENROLL_THIS_KEY_IN_MOKMANAGER.cer`,
*Continue*, *Yes*, then *Reboot*: from then on the live disc and the
installed system start. (Or switch Secure Boot off in the firmware's
settings; Transom starts either way.)

`transom secureboot` says whether Secure Boot is on and Transom's keys are
enrolled. `transom admin secureboot enroll` asks MokManager to enroll them
at the next start (its blue screen: *Enroll MOK*, *Continue*, *Yes*, the
password `transom`, *Reboot*): for a PC whose Secure Boot you'll switch on
later, or to add the spare key. BIOS PCs and starts the BIOS way don't
use any of this: GRUB loads the kernel and transom-boot directly.

Keys: a development key (images are signed with it) and a spare, made with
`tbuild keygen secureboot-dev` (and `secureboot-dev-spare`); their private
halves stay in the build's `/work/secrets`, their certificates are in
`/usr/lib/transom/secureboot`. Release keys come with the release (step
18). Test: `secureboot`.

## How a slot starts

GRUB keeps three values in its environment block (`/boot/grub/grubenv` on
the system partition): `good_slot` (the slot that last started properly),
`next_slot` (an update waiting to be tried) and `tries`.

- Normally GRUB starts `good_slot`.
- After an update, `next_slot` is the updated slot and `tries` is 3: GRUB
  takes one try away and starts it. A slot that can't start (a damaged or
  wrong system image: transom-boot checks it against its root hash)
  restarts the computer after 15 seconds and GRUB tries again; after three
  failed tries it goes back to `good_slot`.
- Once every startup item has started, Transom marks the running slot good
  (`good_slot`, and the trial is over; its log (`transom log transom-init`) says "updates: slot B
  started properly"). From then on GRUB starts it every time.
- GRUB's menu (3 seconds) also offers "the system that worked before".

## Updates

An update is a folder of files plus `manifest.ini`, which lists each file
with its SHA-256 and size, and `manifest.sig`, an Ed25519 signature of the
manifest. As an administrator:

```
transom update                                   the slots: what is in each, which runs, which starts next
transom admin update install 'E:\update'        from a folder on a drive (quoted for the shell; /volumes/E/update too)
transom admin update install file:///volumes/E/update   the same folder as a file:// address, as [updates] url writes it
transom admin update install https://example.org/transom/update
transom reboot
```

Drive letters (`E:\update`, `e:\update`) work from the second update on
(serial 1795251319); before it, only the real path (`/volumes/E/update`)
did. `file://` addresses work from the third; before it they were refused
as "unknown request 'update-install'" (the name of the request the command
sends), although the "update available" note offered one.

**If the desktop's password prompt doesn't work** (the first update on the
Dell M4700 fixed exactly that prompt, so it couldn't be installed from the
desktop): press Ctrl+Alt+F2 for a text console, sign in as an
administrator, and run the same command there. A text console asks for the
password in the terminal, without the desktop's prompt. Ctrl+Alt+F1 goes
back to the desktop. Before the third update tty2 had no sign-in, so
Ctrl+Alt+F2 showed only an empty screen with a cursor (Ctrl+Alt+F1 still
went back).

The update is refused unless the manifest is signed by a key Transom
trusts (`/usr/lib/transom/update-keys/*.pub`) and its serial is higher than
the running system's (no downgrades). An image's serial is the time of
the repository's last commit (`TRANSOM_SERIAL` overrides it), so each
committed build is newer than the last; until 2026-11-21 it was the
build snapshot's date, the same for every build. Its files go to the slot not in use,
each checked as it is written; a file that doesn't match stops the update
and empties the slot. The running system is never changed. It starts at
the next restart, on GRUB's three tries.

**Editions** (2026-12-21): one key may sign more than one kind of Transom, for
instance a server without the desktop. An image made for something else says
so (`[image] edition = server`, `images.md`), its manifest carries it
(`[update] edition`), and an update for another edition than the one running is
refused, and not reported as available. The ordinary Transom has none, so its
manifests are as before.

### Refreshing the EFI partition

UEFI PCs start Transom from files on the disk's EFI partition: shim,
Transom's GRUB, MokManager and the Secure Boot certificate
(`EFI/BOOT`, or `EFI/transom` beside another system). The installer puts
slot A's there; each update brings its own copies in its slot. From R12
they follow the system:

1. Nothing on the EFI partition changes while an update is on trial. An
   update that fails GRUB's three tries never touches it.
2. Once the new slot has started properly (and is marked good, started by
   the old shim and GRUB), each Transom folder there whose files differ
   from the slot's gets the slot's: the current files are first copied to
   `previous\` in that folder; then each new file is written beside the
   old one, flushed to the disk, read back and checked against the slot's
   signed manifest, and only then renamed over the old one, shim (which
   the firmware starts) last. The log says so (`transom log transom-init`:
   "EFI partition: EFI/BOOT now has slot B's shim ...").
3. The old copies stay in `previous\` until a later start gets as far as
   marking the slot good again, through the new files; then they go
   ("the old copies in EFI/BOOT are gone"). Until then, the firmware's
   boot menu (*Boot from file*, on most PCs) can start
   `EFI\BOOT\previous\BOOTX64.EFI` (or `EFI\transom\previous\shimx64.efi`)
   if the new ones won't start.

Test: `update-esp` (under Secure Boot: a failing update leaves the
partition alone; a good one with a GRUB of its own puts it there only
after starting, keeps the old copies, and the next start goes through the
new GRUB and drops them).

### Looking for updates, and automatic updates (R15)

Transom looks for updates while the computer is on and, as Windows does,
**installs them by itself** (the maintainer's decision, 2026-12-14): the
update is downloaded in the background, written into the spare slot, and
the tray offers **Restart to finish updating**; it starts at the next
restart, whenever that is (nothing restarts by itself), with GRUB's three
tries and the old system as the fallback, as for any update. Set where
updates are published:

```ini
[updates]
url = https://example.org/transom/update    ; or file:///volumes/E/update, a copy on a drive or share
check = daily                               ; daily (the default from R15), weekly or never
install = auto                              ; auto (the default) or notify: only say one is there
metered = Phone, Car hotspot                ; Wi-Fi networks not to download over
```

The `update-check` service stays running and wakes once an hour: when the
interval has passed since the last look it looks (`transom update check`
looks now, as anyone), and with `install = auto` it asks authd to install
what it found. authd does it unattended (no prompt: the setting is the
administrator's say-so), **not over a metered connection**: a phone's USB
or Bluetooth tethering, a mobile broadband modem, or a Wi-Fi network named
in `metered`; it waits until another connection is up, and logs why. An
update already in the spare slot isn't fetched again. A changed setting
is used within a minute (the service ends and is started again: its sandbox
can't read a settings file saved after it started), and it then looks if a
look is due. When an update is ready the desktop shows a notification (once) and the tray's update icon.

With `install = notify` it only says so ("Transom 0.2 is available", a
minute and a half after the desktop appears), and an administrator
installs it (`transom admin update install`). The update must be signed
by a trusted key to be reported or installed at all.

**Managed computers** (`[managed]`, `accounts.md`) do the same from the
organisation's own mirror (its `[updates] url`); the organisation's
settings can set `install = notify` to apply updates itself. **A server**
installs the update the same way but only starts it at a restart someone
chooses.

**Over the internet** (2026-12-19): a download goes on from where it stopped
after a dropped connection, and after the computer was switched off (what
came is kept in the spare slot, each file under the hash it is to have); a
file the running system has already is copied from it; and only one update is
installed at a time. Before, anything going wrong in 2.3 GB meant all of it
again. Tests: `update-web`, and authd's unit tests.

### Publishing

`tools/publish-update FOLDER PLACE` puts an update in the store behind the
update address: its files in a folder named by its serial
(`PLACE/1797619905/system.erofs`), and the signed manifest last, as
`PLACE/manifest.ini` and `.sig`. Transom looks for the files in that folder
first, then beside the manifest (as a folder on a drive has them). So a new
update doesn't disturb anyone still downloading the one before: keep that one's
folder for a week or two.

### Signing keys

Updates are signed when an image is built (`tools/tb image`, with the key
in the build PC's `/work/secrets`, never in the repository), and an update
folder is made from the ISO with `tools/tb exec tbuild update live`.

| Key | Use |
|---|---|
| `dev` | development builds, until the first release |
| `dev-spare` | a second development key kept apart, also trusted, so losing one isn't fatal |
| `release` | releases (`update-release`), on the release YubiKey (below) |
| `release-spare` | the release key's spare, on a second YubiKey kept elsewhere |

From R15 every image trusts all four, so a computer installed with a
development build takes a release-signed update. Images from before
2026-12-27 trust the 2026-12-14 stand-ins, not the YubiKeys' keys: such a
computer takes a development-signed update from after that date first. A
release (a build whose `TRANSOM_UPDATE_KEY` is `update-release` or its
spare, from 1.0) leaves the development keys' public halves and
certificates out of its image, so it trusts only the release keys: tbuild
removes them and refuses to go on if anything else is left. Development
builds keep all four, so the tests sign with the development keys; a
computer running a release takes only release-signed updates. The Secure Boot release key and its spare (`secureboot-release`,
`secureboot-release-spare`) are in the image too (from 2026-12-27), so
`transom admin secureboot enroll` enrols them with the development ones, but
only a release build signs with them (`TRANSOM_SECUREBOOT_KEY`). The four
release keys are on the two YubiKeys, made 2026-12-27. Stand-ins made on
2026-12-14 as plain files were never used for anything published; they are
set aside in the build PC's `/work/secrets/retired-2026-12-14` and trusted by
no image after that date.

### Release keys on YubiKeys

A release key is made on a YubiKey and can't leave it: signing takes the
key, its PIN and a touch. Two YubiKeys each hold an update key and a Secure
Boot key: one for releases, one a spare kept somewhere else, whose public
halves every image trusts too. They need firmware 5.7.4 or later (Ed25519
came with 5.7). There is no copy of a key made this way: if both YubiKeys
were lost, installed computers couldn't be updated.

**Signing.** Neither the build container nor WSL reaches the PC's USB
ports, so a window on the Windows side does the signing:

```
tools/yubikey-sign                               opens the window; type the PIN there
export TRANSOM_SECUREBOOT_KEY=secureboot-release TRANSOM_UPDATE_KEY=update-release
tools/tb keycheck                                both keys sign something; images trust them
tools/tb image live                              tbuild waits whenever a signature is needed
```

tbuild leaves what is to be signed in `/work/sign`; the window shows what it
is, has the YubiKey sign it, and puts the signature back. tbuild checks every
signature against the key's public half before using it. One image needs about
a dozen signatures (the kernel, GRUB twice, each kernel image, the memory test,
the manifest). The PIN is asked once, and again if the key comes out; the key
blinks when it wants a touch, and one touch lasts 15 seconds. If nobody
touches it, the window keeps asking (20 times), and tbuild waits up to 30
minutes for each signature before the build fails. Close the window after the
build: while it is open, anything that can write to that folder can ask for a
signature, though not without a touch.

A key asked for by name that isn't there stops the build (only the
development keys may be missing: the image is then unsigned, and tbuild says
so). So does a certificate or update key the image itself doesn't carry, and a
software copy left beside a key that is on a YubiKey.

**Making the keys** (once for each YubiKey, with Yubico's `ykman` on
Windows: the YubiKey Manager CLI, the `.msi` without `-qt` in its name).
`tools/yubikey-make release` (then `spare`) opens a window that does it all
for the one YubiKey plugged in: checks its firmware and that its slots are
empty, has the PIN, PUK and management key changed (typed there), makes the
two keys, and brings back their public halves with Yubico's attestations to
`yubikey-in/NAME-SERIAL` in the work folder. If it stops after the Secure Boot
key, running it again makes only the update key. Check the attestations
against Yubico's certificates (developers.yubico.com/PKI: the chain is the
key's, slot f9's, then `Yubico PIV Attestation B2 1`, `Yubico Attestation
Intermediate B 1` and `Yubico Attestation Root 1`); they also carry the
serial number, firmware and PIN and touch policies. By hand, it is
(`-spare` names for the second):

```
ykman piv access change-pin                      also change-puk, and
ykman piv access change-management-key --generate --protect
ykman piv keys generate -a RSA2048 --pin-policy ONCE --touch-policy CACHED 9c secureboot.pem
ykman piv keys generate -a ED25519 --pin-policy ONCE --touch-policy CACHED 9a update.pem
tools/tb keygen secureboot-release --public=/work/secureboot.pem
tools/tb keygen update-release --public=/work/update.pem
```

with the two `.pem` files copied to the work folder first (they are public).
`keygen` has the YubiKey sign at once, so a key that doesn't work is found
then: the Secure Boot key signs its own certificate (`NAME.cer`, for
`usr/lib/transom/secureboot` in `recipes/transom-init`), and the update key a
text as long as a manifest may be. It prints the update key's public half, for
`usr/lib/transom/update-keys`.

- **A manifest can be at most 3000 bytes** for a YubiKey to sign it (Ed25519
  signs the text itself, and the key takes about 3 KB at once); they are about
  2100 now. tbuild says so if one is longer.
- **The kernel modules' key stays a file** on the build PC: hundreds of
  modules are signed with it, and it only lets them load on a system whose
  image was checked already.
- Nothing else may use the YubiKey while the window is open (Yubico
  Authenticator, for one): the window says so and waits.
- A YubiKey touched when nothing asks it to sign types a one-time code into
  whatever window has the keyboard (its OTP feature, unused here): harmless.
- Windows stops its smart card service when the last YubiKey comes out; the
  signing window takes that as the key taken out and waits for the next one.
- Test: `tools/yubikey-test`, with a pretend YubiKey. Tried with the real
  ones on 2026-12-27: both made, attested, made known and signing.

## Quirks and limits

- **Not yet in the installer**: a choice of partitions (Transom uses a
  whole disk, or its largest free stretch), and shrinking another
  system's partition for it.
- **Beside another system only on GPT disks started the UEFI way**: a
  PC whose Windows starts in legacy BIOS mode (an MBR disk, such as the HP
  dv6's) can't have Transom beside it yet; the installer says so.
- **Windows may put itself first again**: some Windows updates and some
  firmware reset the boot order to Windows Boot Manager. Choose Transom in
  the firmware's boot menu (F9, F12 ... at power-on), or put it first in
  the firmware's settings.
- **Turn off Windows' Fast Startup** (Control Panel, Power Options, Choose
  what the power buttons do) and don't hibernate Windows while using
  Transom: Windows then leaves its drives half-closed, and Transom finds
  them read-only or, written to, damaged for Windows.
- **BitLocker** drives are listed as *locked by BitLocker* (from the
  tenth update) and can be unlocked read-only with their password or
  recovery key (from R12; `desktop.md`, Drives). Windows may ask for its
  recovery key after the boot order changes: have it to hand before
  installing.
- **The passphrase is asked as text** on the console at start, before
  the desktop appears (three tries; after the third, Transom starts with
  settings in memory and says why). With an encrypted swap partition the
  boot program asks, using the system image's own cryptsetup, and opens
  the swap (bringing back a hibernated system) and the data with the one
  passphrase. There is no way to change it from
  Transom yet (`cryptsetup luksChangeKey` in an administrator shell does);
  a forgotten passphrase means the data is gone. The system partition
  isn't encrypted: it holds only Transom itself, the same for everyone,
  checked by dm-verity.
- **Hibernation**: the saved memory goes to the swap partition (encrypted
  with the data when the data is); at the next start transom-boot points
  the kernel at it before anything is mounted for writing, and the saved
  system comes back.
- **An installed system without accounts starts as the live session**
  does; add an account (`transom admin account add NAME`) and it asks for
  sign-in from then on.
- **The update address is Command Line Automation's**
  (`https://download.commandline.com.au/transom/update`, from 2026-12-27):
  until the first release is published there, a check finds nothing. An
  organisation's own mirror, or a folder, is set with `[updates] url`.
- **A metered Wi-Fi network has to be named** (`[updates] metered`):
  Transom can't tell a phone's hotspot from a home network by itself, as
  Windows can't either without being told; a phone's USB or Bluetooth
  tethering is recognised.
- **The update's download isn't paused or resumed**: one interrupted (the
  computer put to sleep) starts again at the next hourly look.
- **The boot menu's start over** (`accounts.md`) comes with each slot's
  own entries (menu.cfg), so an installed computer has it from its first
  update after R15.
- **An update is the whole system** (up to 2.3 GB), not just what changed;
  files that are the same as the running system's are copied from it, which
  spares the manufacturer drivers and firmware (0.8 GB) when they haven't changed.
- **Two systems only**: installing an update replaces whatever was in the
  spare slot, including a system kept as a fallback.
- **Secure Boot trusts Fedora too**: shim, Fedora's build, also starts
  what Fedora signs (its key is built in), as any distribution's shim
  trusts its own. A shim of Transom's own needs Microsoft's review, at the
  release at the earliest.
- **The first start under Secure Boot needs MokManager** (above): a
  one-time step at the PC, which can't be done for you.
- **The EFI partition follows an update one start late** (R12, above):
  its shim and GRUB are replaced only after the new slot has started
  properly with the old ones. An update that needs a newer shim or GRUB to
  start at all (a new signing key, say) can't be taken this way; none has
  so far. Until R12 they were never replaced after installing.
- **A partition without room for both sets** (the new files beside the
  old ones and their copies in `previous\`, about 6 MB with a margin) is
  left as it is, and the log says so; it is tried again at the next start.
  Transom's own 300 MB partition always has room; a small one shared with
  Windows (100 MB) usually does.
- **The fallback path is refreshed only if it is Transom's**: beside
  another system, `EFI/BOOT` is refreshed only when Transom put its files
  there (its certificate is beside them); another system's loader there
  is never touched.
- **BIOS starts use the GRUB in the BIOS boot partition**, which an update
  doesn't replace (no Secure Boot there, so no revocations).
- **No Secure Boot for the firmware pack's choice per start**: each slot
  has two signed kernel images (with and without the non-free pack); the
  boot menu picks between them, nothing else on the command line can be
  changed under Secure Boot (that is the point).
- **Signed kernel images make the disc and each slot about 25 MB bigger
  per image** (the live disc has three: normal, basic graphics, without
  non-free firmware).
- **Bottles and Flatpak apps are untouched** by an update; Wine's own files
  change with it (design 5.1 explains how bottles follow).
