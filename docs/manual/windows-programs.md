# Windows programs

Transom runs programs made for Windows. Each one gets a space of its own,
called a *bottle*: its own Windows folder, registry and settings. Programs
can't see or break each other, and none of them can change Transom.

Many Windows programs work, and some don't. The way to find out is to try
yours.

## Run a program

Double-click its `.exe` in File Explorer. It runs where it is, as on Windows:
nothing is copied, and no administrator is needed.

- **The first program you run takes about a minute longer**, once, while
  Transom prepares its Windows folder. A window shows how it's going.
- **Give each program a folder of its own**, such as
  `Documents\Programs\Name`. A program lying loose in your home folder won't
  run, because it would be able to write to everything around it. Transom tells
  you when to move one.
- Its settings are kept and are there next time.

A program you run this way isn't in the start menu. To have it there, install
it.

## Install a program

Double-click the installer (`setup.exe` or an `.msi` file). For a program that
comes as a folder with no installer, right-click its `.exe` and choose
**Install…**.

An administrator approves it, and the question lists what the program will be
allowed to use. It's then in the start menu for everyone who uses the computer.

A program without an installer is copied into `C:\Programs`, so a big one needs
twice its space until you delete the folder it came from.

## Trial mode

Before a program runs for the first time, Transom checks who signed it. The
check happens on your computer, and nothing is sent anywhere.

| What the check finds | What happens |
|---|---|
| A valid signature | The program runs normally |
| No signature, or one that doesn't match | It runs in **trial mode** |
| It's on your list of known harmful programs | It isn't run, and Transom says why |

In trial mode a program can use its own folder, the internet, your screen,
sound and printers. It can't see your documents, pictures or other personal
folders, your other drives, or your game controllers.

Plenty of good programs are unsigned. If you trust one, right-click it in File
Explorer and choose **Trust this program**. An installed program needs an
administrator's approval. It stays trusted when it updates itself.

The list of known harmful programs is empty until an administrator adds a free
key for it: see [Staying safe](safety.md).

## Remove a program

Right-click it in the start menu and choose **Uninstall…**. Close it first:
Transom won't remove a program that's running. It goes for everyone, along with
your settings for it. Other people's settings stay in their own folders, in
`AppData\Bottles`, until they delete them.

To forget the settings of a program you ran without installing, delete its
folder in `AppData\Bottles\Portable`.

## Where programs keep your files

A program sees your Desktop, Documents, Downloads, Music, Pictures and Videos,
and your other drives, as on Windows. Save where you usually would.

Two things look different from inside a program:

- **Your name is `User`.** Your Documents folder shows as
  `C:\users\User\Documents`, and it's the same folder.
- **Changes are yours alone.** If a program writes next to its own `.exe`, as
  many games do with their saves, the files go to your own copy. Other people
  on the computer don't see them.

## Open a file with a Windows program

When a program registers a file type, double-clicking such a file opens it in
that program. This starts within half a minute of installing. To choose another
program, right-click the file and use **Open with**.

## Change what a program may do

Each installed program has a settings file, `C:\Programs\NAME\app.ini`.
Changing it needs an administrator. In Terminal:

```
transom admin bottle set NAME permissions folders documents,downloads
```

| Section | Setting | Values |
|---|---|---|
| `permissions` | `folders` | any of `desktop`, `documents`, `downloads`, `music`, `pictures`, `videos`, or `home` (all of them), or `none` |
| `permissions` | `drives`, `network`, `controllers`, `webcam` | `yes` or `no`. Only the webcam starts as `no`. |
| `app` | `game` | `yes` turns on Game Mode while it runs: see [Games](games.md) |
| `app` | `exe`, `arguments`, `folder` | which program starts, and how |
| `graphics` | `gpu` | `auto`, `discrete` or `integrated`, on laptops with two graphics chips |
| `graphics` | `direct3d` | `auto`, `dxvk`, or `wine` for graphics cards without Vulkan |
| `graphics` | `upscale`, `render` | `fsr` or `nis`, and a size such as `1280x720`: see [Games](games.md) |

A change takes effect the next time the program starts.

## When a program doesn't work

1. **Was it in trial mode?** If it can't find your files, trust it and try again.
2. **Close it fully and start it again.** Task Manager shows whether it's still
   running: look for `bottle NAME`.
3. **Read its log**: `AppData\Bottles\NAME\run.log` in your own folder. The last
   lines often name what's missing.
4. **Start afresh.** `transom-bottle reset NAME` in Terminal throws away your
   settings for an installed program.
5. **Tell us**, with the program's name and version, from the website's *Report
   a problem* page.

To see more in the log, start the program from Terminal:

```
WINEDEBUG=+loaddll transom-bottle run NAME
```

## Commands

| Command | What it does |
|---|---|
| `transom-bottle list` | the installed programs |
| `transom-bottle run NAME` | runs one |
| `transom-bottle portable FILE` | runs a program without installing it |
| `transom-bottle check FILE` | says who signed a program, without running it |
| `transom-bottle trust FILE` | trusts a program you run without installing |
| `transom admin bottle trust NAME` | trusts an installed one |
| `transom-bottle info NAME` | what a program may use, and where it is |
| `transom-bottle reset NAME` | forgets your settings for it |
| `transom-bottle remove NAME` | uninstalls it for everyone |

## Limits

- **Programs that install a Windows driver don't work**: most antivirus, some
  VPNs, some copy protection.
- **Programs can't use a USB device directly**, such as a licence dongle or a
  device programmer. Keyboards, mice, controllers, printers and scanners are
  fine.
- **Programs' icons don't show in the tray**, beside the clock. A program that
  closes to the tray is still running: Task Manager shows it.
- **Script files don't run**: `.vbs`, `.js`, `.wsf` and `.hta`. Programs that
  use scripts inside themselves still work.
- **Programs that show web pages with Internet Explorer** don't work. Those that
  use Microsoft Edge WebView2 do, if they are 64-bit.
- **Older .NET Framework programs** mostly work. .NET 5 and later work as on
  Windows, with small differences in sorting and in rarer languages' dates.
- **Chinese, Japanese and Korean text shows as boxes** in Windows programs: no
  fonts for them are included.
- **Emoji are drawn in one colour** in most Windows programs.
- **An installer sees only its own folder**, as drive `D:`. If it needs other
  files, put them in the same folder as the installer.
- **An installer that makes no start menu shortcut** can't be installed:
  Transom can't tell which program to start. Install the program's folder
  instead.
- **Programs install for everyone.** There's no "only for me".
- **A program that updates itself updates only your copy.** Other people keep the
  installed version.
- **A program's first start after a Transom update** takes a few seconds longer.
- **A change of theme, text size or high contrast** shows in Windows programs the
  next time they start.
- **Links to web pages open in Jalousie.** A program can't open a saved file in
  the browser, or start an email from a link.
- **Windows programs can't share your screen** in a call.
- **Video plays through the processor**, not the graphics card, so 4K video can
  stutter on older computers. Some programs can't play Ogg files.
- **Cancelling a Windows program's print job** from Settings asks for an
  administrator. The program's own print window can cancel it without.
- **Plug in a USB scanner before starting the program** that uses it.
- **A limited account** can run installed programs only.
- **Windows programs can hear other programs' sound**, and use the microphone
  without asking.
