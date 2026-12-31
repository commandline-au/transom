# Updates

Transom keeps itself up to date. It downloads an update while you work, and the
new version starts the next time you restart.

The computer never restarts by itself.

## Install an update

There's nothing to do until a notification says *Transom … is ready*, and an
update icon appears beside the clock. Then restart when it suits you: from the
icon, or with **Restart** in the start menu.

Your files, programs and settings aren't touched. Windows programs take a few
seconds longer to start the first time.

**The old version stays on the disk in case the new one won't start.** Transom
tries the new one up to three times, then goes back by itself.

## Choose how updates work

**Settings**, **Updates** has these:

| Setting | What it does |
|---|---|
| **Where updates come from** | the address Transom looks at. **If it's empty, Transom never looks.** |
| **Look for updates** | every day, every week or never |
| **Install updates** | automatically, or only say that one is there |
| **Metered Wi-Fi networks** | networks not to download over, by name, with commas between |

If you choose only to be told, click the notification to install the update. An
administrator's password is asked for.

## On a phone's hotspot

An update is up to 2.3 GB, and about 1.5 GB when the manufacturers' drivers
haven't changed. If the connection drops, or you switch the computer off, the
download carries on later from where it stopped. Transom waits for another connection if you're online
through a phone's cable or Bluetooth, or a mobile broadband modem.

**It can't tell that a Wi-Fi network is a phone's hotspot.** Add its name to
**Metered Wi-Fi networks**.

## Look for an update now

In **Settings**, **Updates**, choose **Look for updates now**. If there's a newer
version, **Install it now** downloads and installs it (an administrator's password
is asked for); it starts the next time you restart. The page also says which
version is running and where updates come from, with Transom's own address beside
it if yours is different.

In Terminal:

| Command | What it does |
|---|---|
| `transom update check` | says whether there's a newer version |
| `transom update` | shows the two versions on the disk, and which one starts next |
| `transom admin update install ADDRESS` | installs from an address now |

## Update without the internet

1. On another computer, download the update, and copy its folder to a USB drive.
   The folder has a file named `manifest.ini` in it.
2. Plug the drive into this computer, and look up its letter in File Explorer.
3. In Terminal, with your own drive letter and folder in single quotes, run
   `transom admin update install 'E:\update'`.
4. Restart.

It doesn't matter where the folder came from. Transom installs it only if it's
signed by us and newer than what you have.

## If an update goes wrong

**It won't start.** Leave it alone: it restarts by itself, and goes back to the
old version after three tries. To go back sooner, choose **Transom: the system
that worked before** in the boot menu.

**It starts, but something is worse.** Report it: see [When something goes
wrong](troubleshooting.md). Once a new version has started properly, there's no
button for going back.

**You can't approve the update on the desktop.** Press **Ctrl+Alt+F2**, sign in
on the text screen, and run the command there. **Ctrl+Alt+F1** takes you back.

`transom log authd` records every update that was installed, and why one is
waiting.

## Secure Boot

PCs sold with Windows usually check what they start. Transom works with that
check on, once the PC knows Transom's key: see [Starting and
installing](install.md).

`transom secureboot` says whether the check is on and whether the key is known.
If it's off now and you plan to turn it on, add the key first:

1. Run `transom admin secureboot enroll`, and restart.
2. A blue screen appears. Press a key, then choose **Enroll MOK**, **Continue**
   and **Yes**.
3. Type the password `transom`, and choose **Reboot**.

## What's on the disk

You don't need to know this to use Transom.

| Partition | Size | What's in it |
|---|---|---|
| `BIOS-BOOT`, `EFI` | 301 MB together | what starts the computer |
| `TRANSOM-SYSTEM` | 8 GB | two complete copies of Transom, A and B |
| `TRANSOM-SWAP` | as big as the memory, up to 16 GB | room for hibernating, and for when memory runs short |
| `TRANSOM-DATA` | the rest | everyone's files, the programs and the settings |

One copy of Transom runs, and can't be changed while it does. An update is
written to the other copy. Beside Windows, Transom uses the `EFI` partition that
was already there.

If you encrypted the computer, the last two are encrypted. The copies of Transom
aren't, because they're the same for everyone and hold nothing of yours.

## Limits

- **There's no page that shows what's new**, and no progress while an update
  downloads.
- **An update is all of Transom each time**, not only what changed.
- **A download that's interrupted starts again** from the beginning, within the
  hour.
- **Only two versions are kept.** A new update replaces the older one.
- **You can't go to an older version** except by installing it afresh.
- **Apps aren't included.** Linux apps update in **Software**: see [Linux
  apps](linux-apps.md). Windows programs update themselves, as on Windows.
- **Some updates to Windows, or to the PC's own software, put Windows first
  again.** Choose Transom in the PC's boot menu, or put it first in the PC's
  settings.
- **The files that start the computer are replaced one restart later**, after
  the new version has proved itself. If the PC won't start after that, use the
  PC's boot menu to start the file `EFI\BOOT\previous\BOOTX64.EFI`. Beside
  Windows, it's `EFI\transom\previous\shimx64.efi`.
- **On a PC that starts the old BIOS way**, those files aren't updated.
- **If a small `EFI` partition is full**, they're left as they are, and
  `transom log transom-init` says so.
- **With Secure Boot on, the PC also accepts Fedora's software**, because
  Transom uses Fedora's starter, which trusts Fedora's key.
