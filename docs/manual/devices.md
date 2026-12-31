# Devices

Most devices work as soon as you plug them in. Nothing needs a driver from the
maker's website, and Windows drivers can't be used.

## See what's in the computer

In Terminal:

```
transom hardware-report
```

This lists every part, the driver it uses, anything without one, temperatures,
and the health of your disks. It's shown on screen and saved in your home folder
as `hardware-report-NAME-DATE.txt`. Nothing is sent anywhere.

An administrator approves it. If you cancel, or add `--as-me`, you get the
report without the parts only an administrator may read, such as disk health.

Add `--measure` to see how busy the computer is and how much power it uses when
idle. Leave it alone for a minute or two while it measures.

If you're reporting a problem, use `transom report` instead: see [When something
goes wrong](troubleshooting.md).

## Manufacturer drivers and firmware

Many devices need a file from their maker before they work: most Wi-Fi and
Bluetooth, AMD and newer Intel graphics, and the sound in newer laptops.
NVIDIA's graphics driver is another, and so are Intel's and AMD's own fixes for
their processors. These files are free of charge but closed source, so Transom
keeps them apart from the rest, and you can leave them out.

You chose when you installed Transom. To change your mind, then restart:

```
transom admin firmware on
```

Use `off` to leave them out. To try that for one start only, choose **Transom
without manufacturer drivers** in the boot menu. Transom is then entirely open
source, and devices that need the files don't work.

`transom firmware` lists what's in the collection, the licences, and which of
your devices use it. If the collection is damaged, Transom starts without it and
says so on the screen.

## Graphics cards

Transom picks the driver. There's nothing to install.

| Graphics | What to expect |
|---|---|
| AMD Radeon HD 7000 and newer | Everything, including games |
| AMD Radeon older than that | The desktop and older games. No Vulkan. |
| Intel from 2014 (Broadwell) and newer | Everything the chip is fast enough for |
| Intel older than that | The desktop and older games. No games that use DirectX 10, 11 or 12. |
| NVIDIA GTX 750, 900, 10 and 16 series, and all RTX | Everything, with NVIDIA's own driver |
| NVIDIA older than that, or newer than Transom's driver | The open driver, *nouveau*, which is slow on older cards |
| A virtual machine | The desktop, often drawn by the processor |

`transom gpus` in Terminal names your card, its driver, and what's drawing the
desktop. If it says *in software*, the processor is doing the work: the desktop
is usable, and games aren't. That happens when the driver needs the
manufacturer's files and they're left out, or after choosing **Transom (basic
graphics)** in the boot menu.

**Basic graphics** is for getting in when the screen stays black. It has one
screen, no brightness control, and a size that may not suit your panel.

### If NVIDIA's driver fails

Transom switches to the open driver by itself, and a notification says so. Its
full text is behind the bell, and `transom gpus` gives the reason. Transom stays
on the open driver until you ask it to try again, at the next start:

```
transom admin nvidia retry
```

To keep NVIDIA's driver out, open **Settings**, **Games and performance**, and
set **NVIDIA driver** to *nouveau (the open driver) for every NVIDIA card*.

### Laptops with two graphics chips

The desktop runs on the one that uses less power. To start a program on the
other, right-click it in the start menu and choose **Open on the discrete GPU**.

For an installed Windows program, you can set it for good:

```
transom admin bottle set NAME graphics gpu discrete
```

In Terminal, `transom run-on discrete PROGRAM` does the same for anything else.

## Screens

Plug in a screen and it's used, beside the others. Open **Settings**,
**Display**, or right-click the desktop and choose **Display settings**.

1. Drag the screens to where they stand on your desk.
2. Choose each one's **Resolution and refresh rate** and its **Scale**. Turn on
   **Make this my main display** for the one that should have the taskbar.
3. Press **Apply**.
4. After a new resolution, choose **Keep changes** within 15 seconds. If you
   can't see the question, wait: the old setting comes back.

These settings are yours alone. They're kept in `Settings\displays.ini` in your
own folder, and a change made there applies at once. `transom displays` lists
the screens and their names.

```ini
[displays]
main = HDMI-A-1
vrr = auto

[HDMI-A-1]
scale = 125%
position = 1920,0
mode = 2560x1440@144
```

`vrr` is the variable refresh rate (FreeSync, G-Sync Compatible): `auto` uses it
for full-screen windows, and `always` and `off` do what they say.

## Sound

Press **Windows+A** for the volume, or use the volume keys. Transom chooses the
output: plug in headphones, or connect a Bluetooth speaker, and sound moves to
it.

If there's more than one output, they're listed under the volume. Click the one you
want, and Transom goes back to it whenever it's there.

If a microphone is too quiet, this turns it up past 100%:

```
wpctl set-volume @DEFAULT_AUDIO_SOURCE@ 1.5
```

## Webcams

USB webcams work in any app that uses a camera. An installed Windows program
needs permission first: see [Windows programs](windows-programs.md).

## Bluetooth

1. Put the device in pairing mode.
2. Press **Windows+A**, and click the arrow on the **Bluetooth** tile.
3. Click the device when it appears. If it shows a code, choose **Yes** if the
   code matches.

**No Bluetooth tile?** Then Transom has found no Bluetooth in this computer. It
was an optional part in many older laptops. A USB Bluetooth adapter adds it: the
tile appears a few seconds after you plug one in. If you know the computer has
Bluetooth, check that it's switched on in the computer's BIOS settings, and with
the wireless switch if there is one.

Click a connected device to disconnect it, and the cross beside it to forget it.

**Flight mode**, in the same place, switches Wi-Fi and Bluetooth off together.

## Touchpads

Tap to click, scroll with two fingers, and tap with two fingers to right-click.
**Settings**, **Mouse and touchpad** has the pointer speed, reversed scrolling,
and **Off while a mouse is plugged in**.

## Game controllers

Xbox, PlayStation 4 and 5, Switch Pro, Joy-Con, Steam Controller and generic USB
controllers work over USB or Bluetooth. Steam can use their gyros, touchpads and
lights as well.

VR headsets (Valve Index, HTC Vive, Meta and others) are set up for SteamVR, but
we haven't tried one yet.

## Printers

**A network printer made since about 2013 needs no setup.** Switch it on, on the
same network, and it's in every program's print window.

**Settings**, **Printers** lists what was found, with each one's state. There
you can **Print a test page** and see the **Queue**, where you can cancel your
own documents. An administrator can also:

- **Add this printer**, to keep it in the list even when it's off.
- **Make default**. The default is for everyone on the computer.
- **Pause** it, so documents wait, or **Remove** it.

**A printer connected by USB** works the same way if it's made for AirPrint: look
for that word on the box or in its manual. Plug it in and switch it on, and it's in
the list within half a minute, as *Connected by USB*. If it's an all-in-one,
**Scan** finds it too. A few AirPrint models don't offer it over USB, so try yours.

If a network printer isn't found, scroll to **Add a printer by its address** and type its
address, such as `192.168.1.20`. It must be switched on. Adding one can take a
minute.

### Print to a PDF

Choose **Print to PDF** in any program, Windows ones included. Transom asks
where to save the file.

### Print from Terminal

| Command | What it does |
|---|---|
| `transom printers` | lists the printers |
| `lp -d PRINTER FILE` | prints a PDF, text or picture file |
| `lpstat -o` | lists the documents waiting |
| `cancel JOB` | cancels one of yours |
| `lpoptions -d PRINTER` | sets a default for you alone (Settings doesn't show it) |
| `transom admin printer add NAME ADDRESS` | adds a printer (`--default` makes it the default) |
| `transom admin printer pause NAME` | also `resume`, `default` and `remove` |
| `transom admin printer cancel JOB` | cancels anyone's document |

## Scanners

Open **Scan** from the start menu. It finds network scanners, which includes
nearly every all-in-one printer made since about 2013, and many USB ones.

1. Choose the **Scanner**. If it isn't there, switch it on and press **Look
   again**. Looking takes about five seconds.
2. Choose the **Source**: the glass, or the document feeder, one side or both.
3. Choose **Colour**, **Resolution**, what to **Save as** (PDF, JPEG or PNG),
   the folder and the **File name**.
4. Press **Scan**. With a page on the glass, **Preview** shows it first.

The feeder's pages go into one PDF, or one picture each.

A Windows program that scans can use the same scanners: choose its TWAIN source.
For a network scanner, the program needs permission to use the network.

If a network scanner isn't found, perhaps because it's on another network, an
administrator can add it. Open `transom admin shell`, make a file such as
`/config/sane/airscan.d/office.conf`, and put in it:

```
[devices]
"Office scanner" = http://192.168.1.20/eSCL, eSCL
```

## Power and battery

Press **Windows+A** for the battery, the screen's brightness and the **Power
mode**: **Best efficiency**, **Balanced** or **Best performance**. The
brightness keys work too.

**Settings**, **Power** has the rest. It applies at once.

| What happens | To begin with |
|---|---|
| The power button | Sleep |
| Closing the lid | Sleep |
| Closing the lid with another screen connected | Nothing |
| The screen turns off | After 10 minutes, or 5 on battery |
| The computer sleeps | After 30 minutes, or 15 on battery |
| A low battery warning | At 10% |
| The computer hibernates to save your work | At 5% |

For the two times, type a length such as `20m`, or `never`.

- **The screen locks** whenever the computer sleeps.
- **A video or a full-screen window keeps the screen on.**
- **Copying in File Explorer keeps the computer awake**, though the screen turns
  off. Closing the lid still puts it to sleep.
- **Hibernating** saves everything to the disk and switches off. The next start
  brings it all back.

| Command | What it does |
|---|---|
| `transom power` | shows the battery, the power mode, and what this computer can do |
| `transom sleep`, `transom hibernate` | does it now |
| `transom power-mode performance` | or `balanced`, `power-saver` |
| `transom brightness 60` | sets the screen's brightness |

## Test the memory

If the computer crashes or freezes for no clear reason, its memory may be
faulty.

1. Restart, and choose **Memory test (memtest86+)** in the boot menu. The menu
   shows for three seconds: press an arrow key to stop the countdown.
2. Let it finish at least one pass. That takes from a few minutes to over an
   hour.
3. Errors show in red. Any error means a memory stick needs replacing.

Press **Esc** to end it. If your keyboard doesn't work there, try another USB
port, or press **F1** as it starts for keyboard options.

## Limits

**Graphics and screens**

- **No HDR.**
- **Video is decoded by the processor**, not the graphics card, in Transom's own
  apps and Windows programs. Linux video players that bring their own support
  can use an NVIDIA card.
- **NVIDIA's CUDA, OpenCL, DLSS, video encoding and Smooth Motion aren't
  included.** No card has OpenCL.
- **With an NVIDIA card, Linux apps download a matching copy of its driver**, a
  few hundred MB, at their first install or update, and again when the driver
  changes. Until then they draw slowly.
- **NVIDIA's driver changes only with a Transom update.** Its licence doesn't
  allow GeForce cards in a data centre.
- **On laptops, an NVIDIA GTX 750, 900 or 10 series chip stays powered** while
  its driver is loaded, which costs battery. Choosing the open driver switches
  it off. On newer chips, how much is saved depends on the laptop.
- **Two NVIDIA cards of different ages** may not both work. With a GTX 600 or
  700 series card beside a newer one, both use the open driver. With an RTX 50
  series beside a GTX 10 series or older, the older one gets no driver.
- **Programs don't move to a faster graphics chip by themselves.** You choose.
- **The taskbar is on the main screen only.**
- **Windows programs draw at the main screen's scale** on every screen.
- **The pointer grows only at 200% scale and above.** For a bigger one, see
  [Accessibility](accessibility.md).
- **An unplugged screen takes five seconds** to be noticed. Its windows then
  move to another screen.
- **A mode you type into `displays.ini`** isn't undone after 15 seconds, and the
  other screens aren't moved to fit it.

**Sound, webcams and Bluetooth**

- **There's no list of outputs in the desktop** yet, only in Terminal.
- **Volume keys move in steps of 5%**, not 2% as on Windows.
- **The volume in quick settings** is read when you open it. A change made in
  another program may take a moment to show.
- **No AirPlay or network sound**, and no LDAC or AAC for Bluetooth headphones.
  They use SBC, aptX, aptX HD or Opus.
- **A built-in microphone's boost is limited**, so that it doesn't hiss.
- **Built-in cameras in some newer laptops don't work**: those with Intel's IPU6
  and later. A USB webcam does.
- **No sending files over Bluetooth**, and no Bluetooth music keyboards (MIDI).
- **The battery level of mice, keyboards and headphones isn't shown.**

**Touchpads and controllers**

- **Turning off two-finger tap makes it a middle click**, not nothing.
- **A tap low on the pad, straight after moving the pointer, may be ignored**,
  because it looks like a resting thumb. Tap a little higher.
- **A controller from a lesser-known maker** works as an ordinary one, without
  its gyro, touchpad or lights in Steam.

**Printing and scanning**

- **Printers that need a driver don't work**, whether by USB or on the network.
  That's most older models, and some of the cheapest new ones. If yours has a
  network connection, try that.
- **A printer that was found, not added**, shows no state until you print to it.
- **A printer stays in the list for about five minutes after it last printed**, even
  if you've unplugged it or switched it off. One you added always stays.
- **Documents waiting are lost when you switch off**, and a printed document
  can't be printed again from the queue.
- **Other people's documents show as *unknown*** in the queue.
- **Printers connected to this computer can't be shared** with others.
- **The paper size starts as A4**, unless the printer says otherwise.
- **Print to PDF needs you at the desktop.** If nobody answers its window within
  10 minutes, the document is cancelled. It can't be removed.
- **A text file sent to it with `lp`** gives a PDF you can't search.
- **Network printers and scanners aren't found** if you've switched off
  `discovery`: see [Network](network.md).
- **A maker's own scanning program can't find its scanner.** Use Scan instead.
- **A scanner connected by USB works** if it's part of a printer that needs no
  driver. Any other works only if the SANE project supports it: its list is at
  `http://www.sane-project.org`.
- **Scan takes the whole glass.** It can't scan part of it, change the contrast,
  or turn a page into text you can search.

**Power**

- **Some older programs can't keep the screen on** during a video, unless it's
  full screen.
- **Only File Explorer's copying keeps the computer awake.** For a long download
  or an install, set **Sleep after** to `never` first.
- **Some computers can't hibernate**, such as one running from the USB stick.
  They sleep instead, and switch off at a critical battery. `transom power`
  says.
- **With an NVIDIA card, a game using most of its memory** needs as much free
  computer memory before it can sleep.
- **A computer that wakes with its lid closed stays awake** until you open and
  close it again.
- **Brightness moves in steps of 10%**, and never goes fully dark. Some screens
  show 100% until you first change it.
- **The sign-in screen** turns off and sleeps after the same times.

**Everything else**

- **Sound, webcams, controllers and scanners belong to whoever is signed in at
  the desktop.** Someone signed in over SSH or on a text screen can't use them.
- **With Secure Boot on, the memory test starts only once the PC knows Transom's
  key**: see [Starting and installing](install.md).
- **The hardware report can't read every USB drive's health**, because many
  adapters don't pass it on.
- **After a restart, a USB port may be dead on a few PCs.** Transom tries to
  revive it. If that fails, switch the computer off at the wall for 30 seconds.
