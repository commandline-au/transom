# System images and verified boot

An image definition in `image/<name>.ini` says which packages make up a
Transom system. `tools/tb image <name>` turns it into a bootable ISO in
`out/`.

## What `tools/tb image live` does

1. **Collects packages.** It takes the packages listed in the definition and
   everything they need at run time. Only *runtime* packages go in: no
   headers, static libraries or manuals. Translations go in only for the
   `languages` the image offers.
2. **Assembles the root.** It lays out the top-level folders and links from
   `[layout]`, then unpacks the packages. A file supplied by two packages with
   different contents stops the build.
3. **Builds the caches** the system would otherwise have to build at every
   start: the library path cache (`ldconfig`), the kernel module list
   (`depmod`) and GLib's compiled settings definitions
   (`glib-compile-schemas`).
4. **Writes `/usr/lib/transom/image.ini`**, a readable list of every package
   and version in the image.
5. **Makes `transom/system.erofs`**, a compressed, read-only EROFS image.
   lz4hc is used because it is the fastest to decompress on old CPUs. All
   timestamps, owners and the filesystem UUID are fixed, so the same packages
   always give the same image.
6. **Makes `transom/system.verity`**, the dm-verity hash tree over every 4 KiB
   block. Its root hash, salt and block count go on the kernel command line in
   the bootloader menu.
7. **Writes `boot/initramfs.img`.** It holds just `transom-boot` as `/init`,
   plus `/dev/console`.
8. **Runs `grub-mkrescue`**, producing one hybrid ISO that boots BIOS and
   UEFI PCs and VMs, from a DVD or from a USB stick written with any image
   writer. grub-mkrescue ignores `SOURCE_DATE_EPOCH` and puts the current
   time into the ISO (its marker file `/.disk/<time>.uuid` and the EFI boot
   image's serial number), so tbuild runs it under libfaketime with the
   clock frozen at the build snapshot's date. The same packages therefore
   give a byte-for-byte identical ISO, and its sha256 is printed at the end.
   The ISO's file dates all show that snapshot date, not the day it was
   built.

## Out-of-date packages

An image isn't made from a Transom package (one built from this
repository: transom-init, transom-compositor, transom-desktop,
transom-boot ...) built before its sources last changed: `tools/tb image`
names them and stops (`tools/tb build NAME` first). A program built
before a setting was added would refuse system.ini as having an unknown
setting, and use the built-in values silently (found 2026-11-19: the
compositor and Settings ignored the settings that way).

## How the verified boot works

```
firmware ─▶ GRUB ─▶ kernel + initramfs (transom-boot)
                      │ finds the medium by its label (ISO volume ID or GPT partition name)
                      │ attaches system.erofs and system.verity to loop devices
                      │ creates /dev/transom-system: dm-verity with the root hash from the command line
                      │ mounts it read-only as / and starts /sbin/init
                      ▼
               every block read is checked against the hash tree; a changed block
               reads as an I/O error and the kernel logs "data block N is corrupted"
```

- **What it guarantees:** a system image changed after it was built (a stray
  write, a failing disc, or tampering) is refused. If the change hits
  anything needed to start, Transom doesn't start, and says why. Otherwise
  the changed part can't be read.
- **With Secure Boot** (UEFI PCs; `updates.md`) the root hash is inside a
  signed kernel image together with the kernel and transom-boot, so
  nothing on the disc can be changed unnoticed: the firmware checks shim,
  shim checks GRUB and the kernel image, the image's root hash checks
  every block of the system.
- **What it doesn't guarantee:** without Secure Boot (BIOS PCs, or Secure
  Boot switched off), the root hash sits in the bootloader's settings,
  which nothing checks: someone who can rewrite the whole disc or disk can
  change both. Updates are still checked (signed manifests, step 14).

## Kernel modules and signing

The kernel trusts one fixed Transom certificate
(`recipes/linux/transom-module-cert.pem`). Its private key lives outside the
repository, in `~/transom-work/secrets/` on the build PC for development
builds. The release key will be the project owner's (roadmap step 14):
until the release, updates are signed with a development key; then with the
maintainer's key, with a spare kept apart, both trusted by every install, so
losing one isn't fatal (owner, 2026-11-19).

Modules are built unsigned, which keeps the kernel package reproducible. The
kernel loads them and notes once that they are unsigned ("module
verification failed ... tainting kernel"). They needn't be signed: every
module comes from the system image, which dm-verity checks block by block
(and Secure Boot, the image's root hash), and the kernel's lockdown mode,
which would demand signatures, stays off so hibernation works (owner,
2026-11-19; `hardening.md`).

**The non-free firmware pack's kernel modules are signed** (from R12: the
NVIDIA driver's). `tbuild image` signs every `*.ko` in the pack with the
private key that goes with the kernel's certificate: the key file in
`/work/secrets` whose public key is the certificate's
(`transom-module-cert.pem`; `module-dev.key` is tried first, and
`TRANSOM_MODULE_KEY=NAME` names `NAME.key`, refused if it doesn't match),
as the kernel's own `sign-file` would: a detached CMS signature (SHA-512, no
signed attributes) and the kernel's signature trailer. The certificate's key
is ECDSA, and the signatures use deterministic nonces (RFC 6979, OpenSSL's
`nonce-type:1`), so the same module signs the same way every build and the
pack stays reproducible. The driver's package itself holds the modules
unsigned. Without the key the image is still built, the modules unsigned,
and tbuild says so; they then load as the system's own do (tainting the
kernel once), since signatures aren't enforced. Test: `nvidia-signed` (with
signatures enforced, the kernel takes each signed module and refuses the
same module with its signature cut off).

**The pack's libraries are in the system image's library cache**
(`/etc/ld.so.cache`): each `usr/lib/nonfree/<name>/lib` folder of a pack
package (the NVIDIA driver's) is added when the image is built, so programs
find those libraries by name while the pack is mounted. Without the pack
(the boot menu's *without manufacturer drivers*, or `transom admin firmware
off`) the cache still names them, and the loader, finding no file there,
searches on as it would have.

## transom-boot settings (kernel command line)

| Setting | Meaning |
|---|---|
| `transom.label=` | label of the medium to boot from |
| `transom.roothash=`, `transom.salt=`, `transom.blocks=` | dm-verity parameters, written by tbuild |
| `transom.image=`, `transom.hashtree=` | paths inside the medium (default `/transom/system.erofs`, `/transom/system.verity`) |
| `transom.init=` | program to start in the system (default `/sbin/init`) |
| `transom.wait=` | seconds to wait for a slow USB or CD drive (default 30) |

## Image definition

```ini
[image]
name = transom-live
version = 0.1.0
label = TRANSOM_LIVE
packages = transom-base, linux, glibc, bash, ...
initramfs = transom-boot
languages =
compression = lz4hc
cmdline = quiet console=tty0 console=ttyS0,115200

[layout]
dirs = dev, proc, sys, run, tmp, var, root, config, apps, users, data, mnt
links = bin -> usr/bin, sbin -> usr/bin, lib -> usr/lib, lib64 -> usr/lib, ...
```

- **`label`** must be unique to the release line: it is how `transom-boot`
  finds the medium.
- **`cmdline`** names the serial port last, which makes it the main console
  for the automated tests. Everything also appears on screen.
- **`edition`** (a word; left out by the ordinary Transom) is for an image made
  for something else: it takes only updates of its own edition (`updates.md`).
- **`[layout] drop`** leaves files out of the image's packages, by patterns
  (`usr/lib/modules/*/kernel/sound/**`); **`keep`** keeps some of those.
- **An image kept outside this repository**: with `TRANSOM_EXTRA=FOLDER`,
  `tools/tb` also finds recipes, images and local files in that folder (`/extra`
  in the build container). It can add to this repository's, never replace them.

## Test images

```
tools/tb exec bash /src/tests/vm/make-test-images.sh
```

This builds a 64 MB ext4 test data disk labelled `TRANSOM-DATA`, and two
deliberately broken ISOs made with `tbuild image live --tamper=...`: one
with a changed superblock, one with a change halfway through the image. The
`live-*` tests in `tests/vm` use them.

## The StepHub appliance

StepHub's ready-made virtual machine is built on a leaner image without the
desktop, in a project of its own that uses Transom's build tools with
`TRANSOM_EXTRA` (above). It takes only updates of its own edition (`updates.md`),
and asks for its administrator's password at its first start (`accounts.md`, A
system made to be copied). Until 2026-12-21 a script here made it from the live
disc, with one password for every copy.
