# Security and stability review, November 2026

A review of Transom's code before the sixth update (2026-11-24), at the
maintainer's request: the parts that act as root or for other accounts (the
password service `transom-authd`, the sign-in launcher `transom-login`,
process 1, the drive and power services), the bottle sandbox, and the
desktop's stability (the compositor, the shell, Explorer). The rule: fix
what changes nothing a person would notice; list for the maintainer what would.

## Fixed in the sixth update

**Accounts and the password service**

- **A standard account could take the computer over through remote desktop.**
  Signing in over RDP made a folder in the person's own runtime folder and
  changed its owner as root, following a link the person could have put
  there (to `/config`, so they would own the accounts and password files).
  The folder is now made and changed without following links.
- **The live account signed in over remote desktop with any password**, though
  the documentation said it can't. It is now refused remotely.
- **An installed program's folder could be swapped for a link** while the
  administrator approved it, leaving the person in control of a program
  every account runs. The folder must be a real folder, and the one that
  was checked; settings files are written without following links.
- **Copying a game server's or the Freelancer server's files followed links**,
  so a swapped file could have copied the password file somewhere readable.
  Files are copied only if they are plain files, into new files.
- **Requests were described before checking them**: a crafted program name
  or settings file (a pipe, or `/dev/zero`) could stall or crash the
  password service for everyone. Names are checked first, and settings
  files are read with a size limit and never from pipes.
- **The password service could be flooded**: unlimited line length, no time
  limits, any number of connections. Lines are limited to 64 KB, the first
  message must come within 10 seconds, and one account may hold 16
  connections at once.
- **The five-wrong-passwords-a-minute limit could be raced** by many
  connections at once. Checks for one account now happen one at a time.
- **A new account could get a removed account's user number**, and with it
  the removed account's kept home folder and anything it left running. New
  accounts skip numbers still in use.
- **The new password file was readable by everyone for a moment** while it
  was written. It is now made private from the start.
- **The service's log could be given fake lines** through a request's text,
  and a malformed request could crash one connection. Control characters
  are shown escaped; the decoding no longer crashes.
- A Flatpak repository name starting with `-` was read as an option.

**Process 1, drives and power**

- **Any program could stall process 1** (and so restarts, the power button
  and shutting down) by sending its request one byte at a time; the same
  for the power service (the lid and power button). Requests must now
  arrive whole within a second. The power service also limits how many
  programs may watch it.
- **Shutting down unmounted disks while killed programs still held files**,
  so a disk could stay open and its journal be replayed at the next start.
  Shutdown now waits up to 5 seconds for them to go.

**The bottle sandbox**

- **A program run without installing could get the whole home folder** (or
  `/tmp`, or settings folders) as its own writable folder when it lay
  directly in one, opening every other bottle and the person's keys to it.
  Such a program is now refused with a message to move it into a folder of
  its own.
- **An installer in Downloads or the home folder could read everything beside
  it.** It now sees only itself there.
- **Programs in a bottle could open the person's other terminals** (the
  system's terminal devices were shared in), and so read what was typed at
  a password prompt. Each bottle now has terminal devices of its own.
- **Programs in a bottle could make new namespaces** through `clone`, a route
  to a class of kernel bugs. Refused, as `unshare` already was.
- The bottle's layer could stop before Wine saved its settings at sign-out;
  security keys (FIDO) were offered to games as controllers; a stale
  process file could make a program join another bottle; two first
  portable programs at once could spoil the shared base; file descriptors
  from whatever started a bottle reached its programs. All fixed.

**The desktop**

- **Several requests a program can make crashed the compositor** (a window
  resize asked for just after a quick click, a request for a window not
  shown, a full-screen request with no screen), and some faults outside
  event handling ended the session at once. Fixed, and the whole of each
  pass is now guarded.
- **Reading a window's icon could freeze the whole desktop** while an X11
  program was busy. Icons are now read in the background and kept small.
- **The taskbar could be crashed by a tray icon** claiming a huge size; it
  froze while a hung Wi-Fi or Bluetooth service answered; and it decoded
  large wallpapers on its main thread. All fixed.
- **Memory**: animated GIFs in Photos, thumbnails of huge pictures in
  Explorer, the start menu's search index and a drawing list in the UI
  library could grow without limit. All now limited.
- Explorer read the whole folder again for every file copied into it, and
  read every drive's free space whenever any folder was shown. Fixed.

## Decided by the maintainer (2026-11-24), in the seventh update

These change what a person notices, so they waited for the maintainer, who
approved all five:

1. **A removed account's programs end at once.** Removing an account still
   keeps its home folder, but everything it runs (signed in over SSH or
   remote desktop, programs left behind) is ended as it is removed: an
   account is most likely removed because of an intrusion. (authd,
   `actions.rs`; test auth-accounts.)
2. **Linux file systems on USB drives wait to be opened.** FAT, exFAT, NTFS
   and discs are opened as soon as they're plugged in, as before; a
   removable drive with ext4, btrfs or xfs shows in File Explorer's This
   PC as "not opened" and is mounted when double-clicked (or `transom
   mount E`; no password at the computer itself). The first time only:
   a drive opened before (known by its UUID) opens by itself, so Linux
   drives already in use keep working. Internal disks are
   mounted whatever their file system (the laptop's ext4 D: with its Steam
   library). (transom-volumes; test drives-linux.)
3. **The data disk is the one on the disk Transom starts from.** An
   installed system uses only the TRANSOM-DATA and TRANSOM-SWAP volumes on
   the same disk as its TRANSOM-SYSTEM partition; a USB stick labelled like
   them is ignored (and the start-up says so). Nothing is stored for it, so
   the installations made before work unchanged. The live disc still takes
   any data disk. (transom-boot, transom-init.)
4. **Programs prove who they are by how they were started**, not only by
   their program file. The secure prompt is shown only by a compositor
   that the sign-in program (root) started itself. Jalousie's password
   vault opens without asking only for a browser the desktop started (the
   start menu, the taskbar); one started another way (a link opened from
   another program) asks for the person's password once on the secure
   prompt. A program of the same account can no longer start the browser
   under its own control and take the key: only a process's ancestors may
   trace it (the kernel's Yama setting, on by default). (authd,
   `secure.rs`, `keyring.rs`; tests jalousie-vault, desktop-prompt.)
5. **Thumbnails are limited to 1 GB** (about 35,000 to 70,000 pictures; the
   maintainer asked for room for at least 25,000). Past it, the ones used
   longest ago go, which includes those of pictures since deleted or
   changed. (File Explorer, `thumbs.rs`.)
