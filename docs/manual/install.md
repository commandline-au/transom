# Starting and installing

You can try Transom from a USB stick without changing anything on your PC, and
install it when you're ready.

You need a USB stick of 4 GB or more, the Transom file (an `.iso`), and a
Windows PC to write the stick with. **Everything on the stick is erased.**

## Check the file

This shows the download arrived whole and is ours. In PowerShell on Windows:

```
Get-FileHash "$HOME\Downloads\transom-1.0.iso"
```

The long line it prints must match the one on the download page. If it doesn't,
download the file again.

## Write the USB stick

With **Rufus** (rufus.ie; the portable version needs no installing):

1. Plug in the stick and start Rufus. Under **Device**, choose your stick, and
   check its size: the one chosen here is erased.
2. Press **SELECT** and choose the Transom file. Leave the rest as Rufus sets
   it.
3. Press **START**. When Rufus asks how to write the image, choose **Write in DD
   Image mode**.
4. Wait for **READY**, and close Rufus.

**Choose DD mode.** A stick written in ISO mode won't start.

**balenaEtcher** also works, and always writes the right way.

Windows may then say the stick needs formatting. Choose **Cancel**: Windows
can't read it, but a PC can start from it. To use it for files again later,
format it in Windows.

## Start the PC from the stick

Switch the PC off and plug in the stick. Switch it on and tap the boot menu key
at once, several times, until a list appears. Choose the stick.

| Make | Boot menu key |
|---|---|
| Acer | F12. On some, switch it on first: press F2 at start and set **F12 Boot Menu** to **Enabled**. |
| Dell, Lenovo | F12 |
| HP | Esc, then F9 |
| Others | F8, F10, F11, F12 or Esc, often shown for a moment as the PC starts |

The stick may be listed twice, once with *UEFI* in front. Choose the same kind
your Windows uses. On most PCs sold with Windows 8 or later, that's UEFI.

**If a blue screen says *Verification failed***, Secure Boot is asking whether you
trust Transom. Choose **Enroll key from disk**, the stick,
`ENROLL_THIS_KEY_IN_MOKMANAGER.cer`, **Continue**, **Yes**, then **Reboot**, and
start from the stick again. It asks once. You can also switch Secure Boot off in
the PC's settings: Transom starts either way.

## The boot menu

![Transom's boot menu. It starts the first entry by itself after a few seconds.](../screenshots/install/01-boot-menu.png)

| Choose | When |
|---|---|
| **Transom** | Always, unless something below fits. It starts by itself. |
| **Transom (basic graphics)** | The screen stays black or garbled. The desktop is slower this way. |
| **Transom without manufacturer drivers** | You want only open-source software. Some Wi-Fi and graphics won't work. |
| **Memory test (memtest86+)** | The PC crashes for no clear reason: see [Devices](devices.md). |

## Look around

![The live desktop, running from the stick.](../screenshots/install/02-live-desktop.png)

This is the whole of Transom, running from the stick. You're signed in as `live`,
with no password. Try what you depend on: Wi-Fi (the network icon, at the right
of the taskbar), sound, the webcam, your printer, and one or two of your Windows
programs.

**Nothing you save here is kept** when you switch off, unless you save it to
another drive. To leave, open the start menu, press the power button, choose
**Shut down**, and take out the stick. Your PC starts as it always has.

## Install

**Copy off anything you want to keep first.** Unless you keep Windows beside
Transom (below), installing erases the whole disk.

Open the start menu and choose **Install Transom**.

![Choosing the disk.](../screenshots/install/06-disk.png)

1. **Which disk?** Every disk of 16 GB or more is listed, except the stick.
2. **What is this computer for?** **Desktop** for an ordinary PC, **Server** for
   one with no screen, or **Both**. Leave **Use manufacturer drivers and
   firmware** ticked: most PCs need them for graphics, Wi-Fi or sound.
3. **Time zone and keyboard.**
4. **Names and your account.** This first account is an administrator.
5. **Encrypt my files and settings**, if you want it. Transom then asks for a
   passphrase at every start. Without it nobody can read the disk, and neither
   can you. It's a good idea on a laptop.
6. Check the summary, press **Install**, and choose **Yes**.

It takes a few minutes.

![The last screen, with the recovery key.](../screenshots/install/12-done.png)

**Write down the recovery key** on the last screen, or save it to another USB
drive. If you forget your password, it lets you set a new one. It isn't shown
again. Keep it away from the computer.

Press **Restart**, and take out the stick while the screen is dark.

## Keep Windows as well

Transom can go beside Windows on a PC that starts the UEFI way from a GPT disk,
which most PCs sold with Windows 8 or later do.

1. **Turn off Fast Startup in Windows**: **Control Panel**, **Power Options**,
   **Choose what the power buttons do**. With it on, Windows leaves its drives half
   closed, and using them from Transom can damage them.
2. **Find your BitLocker recovery key** if your Windows drive is encrypted, as many
   laptops' are. Windows may ask for it after the PC's start order changes.
3. Open **Disk Management**, right-click drive C:, choose **Shrink Volume**, and free
   at least 16 GB. Leave more if you'll install games.
4. Shut Windows down fully. Start from the stick, choosing its *UEFI* entry.
5. In **Install Transom**, choose the disk and tick **Keep what is on this disk**.

The PC then starts Transom, and you press **W** in the first five seconds for
Windows. Your Windows drives show in File Explorer.

**Don't hibernate Windows and then use its drives from Transom.** Shut it down
instead.

If Windows starts by itself one day, an update has put it first again. Choose
Transom in the PC's boot menu, or put it first in the PC's settings.

If that box doesn't appear, this PC can't keep Windows, and installing would
replace it.

## If it won't start

| What happens | What to do |
|---|---|
| Windows starts instead | The key was missed. Switch off, and tap it as soon as you press the power button. |
| The stick isn't listed | Try another USB port. On an older PC, use a USB 2 port, not a blue one. On PCs from about 2008 to 2012, look under hard disks. In newer PCs' settings, switch **Fast Boot** off. |
| *no disc, USB stick or disk labelled TRANSOM_LIVE* | The stick was written in ISO mode, or came loose. Write it again in DD mode. |
| It says the system image doesn't match or is corrupted | Check the file, then write the stick again. |
| A black screen after the menu | Choose **Transom (basic graphics)**. |
| *transom-boot crashed* or *transom-init crashed* | Take a photo of the screen and report it. Hold the power button to switch off. |

## Install from Terminal

On the live desktop, `lsblk` lists the disks, and this erases one and installs on
it, with no account or settings:

```
transom admin install sda
```

Add `--beside` to use free space and keep what's there.

## Limits

- **The installer can't shrink a Windows partition.** Do that in Windows.
- **Ventoy and other multi-image sticks aren't supported.**
- **The installer needs a screen of 1366×768 or larger** to show all of itself.
- **Transom is in English only.** Dates, numbers and keyboards follow your region.
- **The time zone starts at UTC and the keyboard at US**: change both.
- **An encrypted computer can't be opened without its passphrase.** The recovery
  key doesn't help with that. After three wrong tries, Transom starts without your
  files: restart to try again. Settings can't change the passphrase, though
  `cryptsetup luksChangeKey` in an administrator shell can.
- **You can't choose partitions.** Transom uses a whole disk, or its largest free
  space.
- **If the PC starts the other way later** (UEFI after installing the BIOS way, or
  the reverse), Transom still starts.
