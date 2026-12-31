# Starting and installing Transom

How to put Transom on a USB stick, start a PC from it, try it without
changing anything, and install it. The details behind each step (disk
layout, Secure Boot, updates) are in `updates.md`.

## What you need

- **A USB stick of 4 GB or more.** Everything on it is erased. USB 3
  sticks are faster, and they work in USB 2 ports too.
- **The Transom disc image**, an `.iso` file of about 1.8 GB.
  - For the hardware tests the file is `transom-hwtest.iso`: the same
    system, with SSH open to the developer (`hardware-testing.md`).
  - Otherwise use `transom-live.iso`.
- **A Windows PC to write the stick**, with **Rufus** (rufus.ie, the
  portable version needs no installing) or **balenaEtcher**.
- For the hardware tests, **a network cable** from the laptop to the router
  is best. Wi-Fi works too, once you've joined the network from the
  desktop.

## 1. Check the image

The image comes with its SHA-256 checksum, a line of 64 letters and
digits. In PowerShell on Windows:

```
Get-FileHash D:\transom-usb\transom-hwtest.iso
```

The `Hash` it prints must be the checksum given with the image. If it
differs, the file is damaged: copy it again.

## 2. Write the USB stick

Transom's image is written to the stick as it is, byte for byte, not
unpacked onto it as files. In **Rufus**:

1. Plug the stick in and start Rufus. Under **Device**, choose the stick:
   check its size and name, because the device chosen here is erased.
2. **Boot selection**: *Disk or ISO image*, then **SELECT** and the
   `.iso` file. Leave the rest (partition scheme, file system) as Rufus
   sets it.
3. **START**. Rufus says the image is an *ISOHybrid image* and asks how to
   write it: choose **Write in DD Image mode**, then **OK**.
4. Rufus warns that everything on the stick will be destroyed: **OK**. It
   takes a few minutes; the bar says **READY** at the end. **CLOSE**.

**balenaEtcher** always writes the image as it is: *Flash from file*, the
`.iso`; *Select target*, the stick; *Flash!*.

Afterwards Windows may say the stick needs formatting, or show a small
drive it can't open. **Cancel**, and don't format it: Windows can't read
Transom's stick, but PCs can start from it.

Quirks and limits:

- **ISO mode in Rufus doesn't work.** It copies the files onto the stick
  and adds a boot loader of its own, and Transom then can't find its
  system image ("no disc, USB stick or disk labelled TRANSOM_LIVE"). Write
  the stick again in DD mode.
- **Ventoy** and similar multi-image sticks aren't supported yet.
- The stick's free space can't be used for files while it holds Transom.
  To use it as an ordinary stick again, format it in Windows (Disk
  Management, or Rufus with *Non bootable*).

## 3. Start the PC from the stick

With the PC switched off, plug the stick in, switch on, and press the
**boot menu** key at once, a few times, until a list of devices appears.
Choose the USB stick.

| PC | Boot menu key | The stick is listed as |
|---|---|---|
| HP Pavilion dv6 | **Esc**, then **F9** (*Boot Device Options*) | *USB Hard Drive* or the stick's name |
| Acer Aspire VN7-791 | **F12** (switch it on first: below) | *USB HDD* and the stick's name |
| Most other PCs | F12, F11, F10, F8 or Esc (shown briefly at start) | the stick's name; on UEFI PCs once with *UEFI:* in front |

**Acer: switching the F12 menu on.** Press **F2** at start for the
firmware's settings. On the **Main** page, set **F12 Boot Menu** to
**Enabled**, then **F10** and **Yes** to save and restart.

**Which way the PC starts.** Many PCs list the stick twice: one entry
starts it the *UEFI* way, the other the old *BIOS* (legacy) way. Both
work; choose the way the PC's own Windows starts, so an installed Transom
starts the same way. The HP dv6 has only the BIOS way, and the Acer's
Windows starts the BIOS way too, as it is set up now.

**Secure Boot** (UEFI PCs, when it is on): the first start stops at a
blue **MokManager** screen saying *Verification failed*. Choose **Enroll
key from disk**, the stick, `ENROLL_THIS_KEY_IN_MOKMANAGER.cer`,
**Continue**, **Yes**, then **Reboot**, and choose the stick again. From
then on it starts directly. (`updates.md`, *Secure Boot*.)

## 4. The boot menu

GRUB's menu appears for 3 seconds, then starts the first entry.

![Transom's boot menu. The first entry is the usual one; the arrow keys and Enter choose another.](screenshots/install/01-boot-menu.png)

- **Transom**: the usual start.
- **Transom (basic graphics)**: if the screen stays black or garbled with
  the first entry. The desktop is drawn by the processor instead of the
  graphics card, slowly but reliably (`hardware.md`, *Screens*).
- **Transom without manufacturer drivers**: leaves out the firmware files
  some devices need. Mainly for testing; Radeon graphics and some Wi-Fi
  cards don't work without it.

Text scrolls by for a few seconds: the kernel starting, then Transom
checking its system image. The live desktop follows.

## 5. The live desktop

The stick starts a complete Transom without touching the PC's disk: you
are signed in as **live**, an administrator with no password. Nothing is
kept: switching off forgets everything (files saved to the PC's own drives
or another stick stay, of course).

![The live desktop at about the HP dv6's 1366×768. The start button, search and the pinned apps are in the middle of the taskbar; the network, sound, clock and notifications on the right.](screenshots/install/02-live-desktop.png)

- **The start menu** (the Transom button, or the Windows key) has a
  search box, the pinned apps (**Install Transom** first, on the live disc
  only) and *All apps*.
- **Network**: a cable just works. For Wi-Fi, click the network icon at
  the right of the taskbar, then the arrow on the **Wi-Fi** tile, and
  choose your network (`network.md`).
- **Terminal** and `transom hardware-report` show what Transom made of
  the PC (`hardware-testing.md`).
- **To leave**: start menu, the power button (bottom right of the menu),
  **Shut down**; remove the stick, and the PC starts its own system again.

![The start menu: the search box at the top, the pinned apps with Install Transom first (on the live disc), the account and the power button at the bottom.](screenshots/install/03-start-menu.png)

### For the hardware tests

On `transom-hwtest.iso` the developer can reach the laptop over the home
network as soon as the desktop is up, at the name `transom-hwtest`. If
they ask for its address, open **Terminal** and type:

```
transom network
```

The address is the first one after the cable (`enp...` or `eth...`) or
Wi-Fi (`wlan...`) interface, before the `/`: in the picture `10.0.2.15`
(the test VM's), at home something like `192.168.1.23`.

![Terminal showing transom network: the wired interface enp0s2 and its address 10.0.2.15/24.](screenshots/install/04-network.png)

## 6. Installing

**Install Transom** puts Transom on the PC's disk. Unless you keep what is
there (UEFI PCs only, below), **the whole disk is erased**: Windows, its
recovery partition and every file. Copy anything you want to keep first.

Start it from the start menu: **Install Transom**, the first pinned app. It asks a step at a
time; **Next** goes on, **Back** returns.

Its first screen also says two things plainly (R15): **games whose
anti-cheat runs as a Windows kernel driver, or whose makers block Wine,
can't be played on Transom** (check yours at areweanticheatyet.com,
`compatibility.md`), and **Transom is in English for now** (dates and
numbers follow your region). Its **Reset a password on this computer…**
is for a Transom already installed here whose password is forgotten
(`accounts.md`).

![The welcome screen.](screenshots/install/05-welcome.png)

**The disk.** Every disk of 16 GB or more, with its size and model. The
stick you started from isn't offered. **Keep what is on this disk**
appears for disks that can keep their systems (a UEFI PC with a GPT
disk); then Transom goes in the disk's free space instead.

![Choosing the disk: the only one in the test VM, chosen already. On a real PC each disk shows its model too.](screenshots/install/06-disk.png)

**What the computer is for**: **Desktop** for an ordinary PC, **Server**
for one without a screen (`roles.md`), or **Both**. Leave **Use
manufacturer drivers and firmware** ticked (closed source, free of charge):
most PCs need them for graphics, Wi-Fi or sound (both test laptops do, for
graphics).

![Desktop, Server or Both, and the manufacturer drivers.](screenshots/install/07-kind.png)

**Time zone and keyboard**: they start at UTC and the US layout; choose
yours (for example *Australia/Sydney* and the layout printed on the
keyboard).

![The time zone and keyboard layout.](screenshots/install/08-region.png)

**Names and your account**: the computer's name (how it shows on the
network), your name, your account name (suggested from your name) and its
password, twice. This first account is an administrator.

**Encrypt my files and settings** (laptops especially) asks for a
passphrase of its own, which Transom asks for at every start. Without it
nobody can read the disk, and neither can you: don't lose it.

![The computer's name and the first account.](screenshots/install/09-names.png)

**The summary** lists what is about to happen. **Install** asks once more
on the secure prompt, the dimmed screen that only Transom can draw: it
names the disk again. **Yes** (or Enter) installs; the live account needs
no password.

![The summary before installing.](screenshots/install/10-summary.png)

![The secure prompt: Yes installs, No stops here.](screenshots/install/11-prompt.png)

Installing takes a few minutes: about 5 from a USB 2 stick onto a hard
disk. **Restart** appears at the end: press it and **remove the stick**
while the screen goes dark. The installed Transom starts from the disk and
shows its sign-in screen.

The last screen also shows your **recovery key** (R15): 48 digits. **Write
it down or save it** (*Save to a file…*, onto another USB drive), and keep
it apart from the computer: if you forget your password, the sign-in
screen's **Forgot password?** takes it (`accounts.md`). It isn't shown
again; Settings, System can make a new one.

![Done: Restart starts the installed system.](screenshots/install/12-done.png)

Quirks and limits:

- **Keeping Windows needs a UEFI PC with a GPT disk.** Neither test laptop
  is set up that way: the dv6 starts the BIOS way only, and the Acer's
  Windows is on an older MBR disk. On those, installing replaces Windows
  (`roadmap.md`, *Real-hardware test machines*).
- **The installer can't shrink Windows' partition.** Do it in Windows
  first: Disk Management, right-click C:, Shrink Volume (`updates.md`,
  *Beside Windows or another system*).
- **The installer's window is sized for 1366×768**, the smallest screen
  Transom supports. On a smaller screen, parts of it are off the edge.
- **Starting the installed system the other way** (UEFI after installing
  from a BIOS start, or the reverse) works: the disk has both boot
  loaders. Secure Boot needs Transom's key enrolled (step 3) either way.

## If something goes wrong

| What happens | What to do |
|---|---|
| The PC starts Windows instead of the stick | the boot menu key was missed: switch off and try again, pressing it repeatedly; or the stick was written in ISO mode (write it again in DD mode) |
| The boot order was changed to USB, but the PC still starts Windows | older BIOSes (about 2008 to 2012) list a USB stick as a **hard disk**: put it first in the *Hard Disk Drives* (or *Hard Disk Priority*) list, not just the boot order, or use the boot menu key instead (an AMD FX desktop with a 2010 BIOS, 2026-12-06) |
| The stick isn't in the boot menu | another USB port (on older PCs, a USB 2 port, not a blue USB 3 one); on UEFI PCs, look for *UEFI: ...* entries; switch *Fast Boot* off in the firmware's settings |
| *Verification failed*, a blue screen | Secure Boot: enrol Transom's key (step 3), or switch Secure Boot off |
| A black screen after the menu | restart and choose **Transom (basic graphics)** |
| *transom-boot crashed* or *transom-init crashed*, and nothing more happens | a fault in Transom: take a photo of the screen and report it (`hardware.md`, *If Transom stops while starting*) |
| *Kernel panic ... Attempted to kill init! exitcode=0x00006500* | a stick written before 2026-11-20 on a PC like the dv6: write the stick again with the current image |
| *no disc, USB stick or disk labelled TRANSOM_LIVE* | the stick was written in ISO mode, or came loose: write it again in DD mode |
| a message that the system image doesn't match, or is corrupted | the image or the stick is damaged: check the image's checksum (step 1) and write the stick again |
| The desktop is slow | `transom gpus` says whether the graphics card draws it; in software it is slow (`hardware.md`, *Screens*) |

`transom hardware-report` (in Terminal) writes down everything about the
PC, for reporting a fault: `hardware-testing.md`.
