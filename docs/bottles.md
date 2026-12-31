# Windows programs (bottles)

What roadmap step 9 adds: Windows programs run on Transom through Wine,
each in its own *bottle* (design 5.1). Each section ends with its quirks
and limits.

## Running a program without installing it

Double-clicking a Windows program (`.exe`) that isn't an installer runs it
where it is, as Windows does (from the fifth update; until then every
program was installed). A portable program on a drive or a USB stick (the
maintainer's Starsworn) needs nothing more:

- **No administrator** is asked, and nothing is copied: it is yours alone,
  as running a program from a USB stick is on Windows.
- **Each program gets a light bottle of its own** in your profile
  (`AppData\Bottles\Portable\<name>-p<number>`), made the first time it
  runs and kept, so its settings (registry, AppData) last and programs
  can't see each other's. Two copies of a program in different folders are
  two programs.
- **The first program you run this way takes about a minute longer**, once:
  Transom makes the shared base the light bottles are built on (a fresh
  Windows folder), in a Terminal window that shows it; the program then
  starts on its own. Every new program after that is ready at once. (In
  the fifth update the program ran inside that Terminal window, which
  closed when the base was ready and took the program with it: the first
  start showed nothing and the second worked.)
- **It is checked before it first runs** (R12, `security.md`): who signed
  it and whether it is on a list of known harmful programs. A program that
  isn't validly signed runs in **trial mode** (below); a known harmful one
  isn't run.
- **It may use what an installed program may** by default: your Desktop,
  Documents, Downloads, Music, Pictures and Videos, other drives, the
  network and game controllers, and its own folder (it can save beside
  itself, as portable programs do). It runs in its own folder. One
  somewhere Windows programs can't see (a folder of your own, rather
  than Documents) gets its folder as a drive letter of its own (`P:`).
- **It needs a folder of its own** for that: a program lying directly in
  your home folder, in `AppData` or another settings folder, or in a
  system folder such as `/tmp`, isn't run; Transom says to move it into a
  folder of its own (for example `Documents\Programs\Name`). Its folder
  becomes writable to it, and your home folder as a whole would have let
  it change every other program's bottle and read your keys (found in the
  sixth update's security check).
- **It isn't in the start menu** and has no per-program settings
  (`app.ini`): Game Mode, the GPU choice and upscaling are for installed
  programs. To have those, install it.
- From Terminal: `transom-bottle portable FILE [ARGUMENTS]`. To forget a
  program's settings, delete its folder in `AppData\Bottles\Portable`.
- **Not for a limited account** (R13, `accounts.md`): it runs only
  installed programs, and is told so (*This program isn't installed...*).

To **install** a program instead (for every account, in the start menu,
with its own `app.ini`): File Explorer's right-click, **Install…**.

## Installing a program

Right-click a Windows program (`.exe`) in File Explorer and choose
**Install…**, or double-click an installer (`setup.exe`, `.msi`):

- **An installer** (`setup.exe`, or any program an installer maker built)
  runs in a new bottle. When it has finished, Transom finds the program it
  installed from the Start Menu shortcuts it made.
- **A program that needs no installer** (many games and tools are a folder
  you unpack and run) is copied into a new bottle with its folder. A lone
  program in Downloads or on the desktop is copied on its own. Every
  windowed program at the top of the folder gets a start-menu entry (Quill's
  folder: Quill and qupid); console programs (`qllc.exe`) and
  uninstallers don't. Double-clicking any of its programs in File Explorer
  (`C:\Programs\<name>\...`) runs it in the bottle.

**File types.** When a program registers a file type, as Windows programs
do (Quill's `.qll`: *Run*, *Edit with qupid*, *Check for errors*), Transom
reads it from the bottle: double-clicking such a file in File Explorer runs
its default action in the bottle, and right-clicking it lists the others
after *Open*. *Open with* (Notepad, each bottled program, Linux apps for
that type) is in the same menu. The file goes to the program as the bottle
sees it (`C:\users\User\Documents\...`, `E:\...`), so it has to be
somewhere the program may look: your Desktop, Documents, Downloads, Music,
Pictures, Videos or another drive. `transom-bottle verb FILE [VERB]` and
`transom-bottle open-with NAME FILE` do the same from Terminal.

Either way, an administrator approves installing it *for every account*,
and it goes in `C:\Programs\<name>`. The approval prompt lists what the
program may use: by default each person's Desktop, Documents, Downloads,
Music, Pictures and Videos folders, other drives, the network and game
controllers, as on Windows. To give it less, an administrator changes its
`app.ini` (below), for example:

```
transom admin bottle set NAME permissions folders documents,downloads
```
 A window shows how it goes; it stays
open if something goes wrong. Then the program is in the start menu (search
works, and *Open on the discrete GPU* on laptops with two GPUs).

At the console:

```
transom-bottle install FILE|FOLDER [--name NAME]
transom-bottle list
transom-bottle run NAME [ARGUMENTS ...]
transom-bottle run NAME --exe 'C:\Programs\NAME\other.exe' [ARGUMENTS ...]
transom-bottle info NAME
transom-bottle reset NAME     # forget your changes to it
transom-bottle remove NAME    # uninstall it for everyone (administrator)
```

`NAME` is the program's folder in `C:\Programs`.

**Quirks and limits**

- **A newly registered file type shows within half a minute**: Wine writes
  its registry to disk then (or when the program's last window closes).
- **File types are read from the first bottle that registered them**, and
  only the classic `Software\Classes` entries (an extension, its ProgID,
  `shell\VERB\command`); a program's "Default apps" choice of Windows 10
  and later isn't read. The verbs' icons and submenus aren't shown.
- **A program is installed for every account.** There is no "just for me"
  install.
- **While an installer runs, its own folder is drive `D:`**, as a CD or a
  USB stick would be (installers look for their other files there). It
  sees none of your other drives or folders until it's installed. An
  installer lying in your home folder, Downloads or another of your
  standard folders sees only itself there, not everything beside it (from
  the sixth update): an installer that needs files beside it should be in
  a folder of its own, as it is on a CD or once unpacked.
- **A program without an installer is copied** into `C:\Programs`, so a
  large one takes a while to install and needs its space twice until you
  delete the folder you installed it from (an 8 GB game took 12 to 30
  minutes in the test VM, whose disk is slow; a real SSD is much quicker).
- **Setting up a new bottle takes a while** (a minute or more on slower
  computers) before an installer starts: Wine prepares a fresh Windows
  folder for each program.
- **A program in a bottle starts in a second or two** on top of its own
  start-up (1.6 s on the Dell M4700 for a command that does nothing; Wine
  starts its services each time the bottle starts). Until the fourth update
  it took about 15 s more on that laptop: Wine's USB driver and SDL's way
  to game controllers each looked through every USB device, waking each
  sleeping one, although a bottle can't use USB devices directly. A bottle
  now has no USB or Bluetooth driver, and controllers come through hidraw
  and the input devices (the `controllers` permission), not libusb. A
  program that talks to a USB device of its own (a programmer for a
  microcontroller, a licence dongle) can't, as before.
- **An installer that makes no Start Menu shortcut** can't be installed this
  way: Transom can't tell which program to start. Install its folder
  instead, or choose the program in `app.ini` (below).
- **Script files don't run** (design 5.1): there is no Windows Script Host
  (`wscript`, `cscript`) and no `mshta`, so `.vbs`, `.js`, `.wsf` and `.hta`
  files can't be run by double-clicking; a `.vbs` file opens in Notepad.
  Quill is Transom's scripting host. Programs that use the VBScript or
  JScript engines themselves (many installers do) still work.
- **Programs that need the .NET Framework** use Wine Mono, which covers most
  of it. Programs that embed Internet Explorer (Wine Gecko) don't work yet.

## Trial mode (R12)

Before a Windows program runs for the first time, Transom checks it
(`security.md`): its Authenticode signature, checked on this computer, and
its SHA-256 against a list of known harmful programs kept on this computer.

- **Validly signed**: it runs as described above.
- **Unsigned, or its signature doesn't check out**: it runs in **trial
  mode**: only its own folder (and fonts, printers, sound and the screen),
  not your Desktop, Documents, Downloads, Music, Pictures, Videos or other
  drives, and no game controllers. It may use the network (installers
  download; `[security] trial_network`). A notification says so the first
  time. A program lying loose in Downloads (or another of your folders)
  gets a folder of its own in its bottle (`AppData\Bottles\Portable\NAME\program`),
  with only itself in it: what it saves beside itself stays there.
- **On the known-bad list**: it isn't run, and Transom says why. An
  administrator can allow it (`transom admin security allow FILE`).

**Trusting it**: right-click it in File Explorer, *Trust this program*; or
Settings, Security, *Trust*; or `transom-bottle trust FILE|NAME`. A program
you run without installing is yours to trust (no administrator); an
installed one needs an administrator (`transom admin bottle trust NAME`,
kept in its `app.ini` as `[trust] mode = trusted`). Trust lasts when the
program updates itself. `transom-bottle check FILE` says what the check
finds without running anything.

**Installing**: the approval prompt says what the check found, and an
unsigned program is installed in trial mode ("It is unsigned: it doesn't
say who made it, so it runs in trial mode: nothing outside its own folder").
A validly signed installer vouches for what it installs; without an
installer, the program's own signature decides. `transom-bottle info NAME`
shows it.

**Quirks and limits**

- **Only the program that is started is checked**, not the other programs
  in its folder or what it downloads and runs later; trial mode confines
  the whole bottle, whatever runs in it.
- **A program updated in your layer is checked again** when its main
  program file changed: if it was normal because it was signed and the new
  file isn't validly signed, it runs in trial mode until trusted. Other
  people's layers aren't affected.
- **Programs installed before R12** keep their permissions (their `app.ini`
  has no `[trust]` section); they are checked again only if their program
  file changes in your layer.

## Uninstalling a program

Right-click the program in the start menu (its entry, or any of its
folder's other programs, such as qupid) and choose **Uninstall...**; or
`transom-bottle remove NAME` in Terminal. An administrator approves it on
the secure prompt, and a notification says how it went. It is refused
while the program runs, in anyone's session (close it first): its files
would go from under it. It goes for every account, with its start-menu
entries and the file types it registered; your own changes to it (your
layer) go too, while other accounts' stay in their profiles
(`AppData\Bottles\NAME`) until removed there. Until the fifth update it
could be done only from Terminal, and even while the program ran.

## Each person's layer

A program is installed once, read-only, for everyone. Whoever runs it gets
their own *layer* over it, in `C:\Users\<name>\AppData\Bottles\<name>`: the
program sees its folder and its own Windows (the registry, `C:\Windows`,
its AppData) as writable, and everything it writes goes to that person's
layer. So programs that save next to their exe (many games do) keep
working, and accounts don't see each other's saves or settings.

`transom-bottle reset NAME` throws your layer away; the program starts as
installed. Uninstalling a program leaves each account's layer until they
remove it.

**Quirks and limits**

- **Inside a bottle, your name is `User`**, and your profile is
  `C:\users\User`: Wine keeps the profile's path in the shared registry, so
  it can't be each person's own name. Your Desktop, Documents, Downloads,
  Music, Pictures and Videos are linked into it.
- **A layer can grow large** if a program rewrites big files in its own
  folder (each changed file is copied into the layer whole).
- **Updating a program** happens in your layer: other accounts keep the
  installed version.

## When a program doesn't work

Started from the start menu or File Explorer, a program's messages (and
Wine's) go to `AppData\Bottles\<name>\run.log` in your profile, started
afresh when the bottle starts (programs started while it runs add to it). Run
from a terminal, they show there (or wherever its output is sent).
Wine, DXVK and VKD3D-Proton are kept quiet unless you ask:

```
WINEDEBUG=+loaddll DXVK_LOG_LEVEL=info transom-bottle run NAME
```

`VKD3D_DEBUG` and `VKD3D_SHADER_DEBUG` work the same way.
`JALOUSIE_WEBVIEW_DEBUG=1` makes the WebView2-compatible runtime
(`browser.md`) write every call, event and placement, and its pages'
console messages, to the same place.

## What a program may use: app.ini

Each bottle has an `app.ini` (`C:\Programs\<name>\app.ini`). Changing it
needs an administrator.

```ini
[app]
name = Privateer
exe = C:\Programs\Privateer\Privateer.exe
arguments =
; The working folder; the exe's own folder when empty.
folder =
; yes: a game, and Game Mode is on while it runs.
game = no

[graphics]
; auto (DXVK on a Vulkan GPU, otherwise Wine's own), dxvk or wine
direct3d = auto
; auto, discrete or integrated (laptops with two GPUs)
gpu = auto
; none, fsr or nis: the game draws at render and gamescope scales it
; up to the screen (for old GPUs)
upscale = none
render = 1280x720

[permissions]
; Your folders it may see: desktop, documents, downloads, music, pictures,
; videos, home (all of them), or none.
folders = desktop, documents, downloads, music, pictures, videos
; Other drives (D:, E: ...).
drives = yes
network = yes
controllers = yes
webcam = no

[trust]
; What the first-run check found when it was installed (docs/security.md):
; signed, unsigned or invalid. mode: normal, trial (only its own folder)
; or trusted (an administrator trusted it).
mode = normal
check = signed
detail = signed by ...
```

In trial mode (`[trust] mode = trial`), `[permissions]` is set aside: the
program gets only its own folder (above, "Trial mode").

A program sees nothing else of yours: not your other folders, not other
accounts' files, not Transom's settings (`C:\Config`). Sound, the screen,
printers, USB scanners SANE has a driver for, and the fonts are always
there. With `network = yes` it also reaches network scanners (Wine's TWAIN
bridge; `hardware.md`, Scanning): the bottle gets a copy of the system's
D-Bus that carries only Avahi, the service that finds them, and nothing
else on that bus. Printing to Print to PDF works as the person (a relay
outside the bottle tells CUPS who they are, as CUPS asks for that
printer), so the Save window comes up on their desktop.

**Quirks and limits**

- **Turning the network off** cuts the program off from other computers
  and from programs on this one alike.
- **A controller plugged in while a program without network access runs**
  isn't seen until it starts again (device news comes over a network
  socket).
- **Programs' tray icons don't show yet**: the tray only has room for
  programs that talk to it over D-Bus, which bottles can't reach (their
  only D-Bus is the system bus's Avahi, for network scanners).
- **A program's print jobs to ordinary printers are listed as root's**
  in CUPS's queue (the program is root inside its sandbox), so cancelling
  one from Settings' Printers page asks for an administrator; Windows'
  own print queue in the program still works.
- **A USB scanner plugged in while a program runs** isn't seen until the
  bottle starts again (its device is given to the bottle at the start).

## The sandbox

Each bottle runs in its own sandbox (design 5.1): Linux namespaces give it
its own view of the files (only the bottle, the folders it's given and the
system's programs), of other processes (only its own) and, without network
access, of the network. Landlock stops it reaching past those places even
by their Linux paths, signalling processes outside the bottle, or using
their abstract sockets. Seccomp refuses the system calls a Windows program
never needs (mounting, namespaces, kernel modules), and calls in the 32-bit
or x32 numbering other than the two Wine needs for 32-bit programs; these
fail rather than end the program (since 2026-11-13: Chromium, in the
WebView2 runtime's engine, tries one and carries on). Nothing in a bottle can
ask authd for a system change.

`transom ps` and Task Manager show a bottle's processes as `bottle NAME of
PERSON`.

**A second program in a running bottle** (qupid from the start menu while a
Quill script runs) joins it: the same sandbox and the same Wine server. It
keeps the bottle's network setting until everything in the bottle has
ended; a change to `permissions` applies at the next start. Until the third
update joining never worked: the second program waited until the bottle
had ended (on the Dell M4700, qupid didn't come up at all, since Quill's
WebView2 engine stayed after its script and kept the bottle running), then
failed. The engine now ends with its program, at most 8 seconds after it
(docs/browser.md).

**Sound** (R12 engine work): a program plays and records through
PipeWire's PulseAudio-compatible server, as Windows programs do through
Wine (its sound driver speaks PulseAudio), and records from the
microphone as freely as it plays (nothing is asked, as before). A bottle
gets only that server's socket for bottles (`$XDG_RUNTIME_DIR/pulse/bottle`,
shown inside as the usual `pulse/native`), never PipeWire's own socket,
through which every PipeWire node can be listed and linked: webcams, and
a shared screen's stream (R12's screen sharing). Connections on the
bottles' socket are marked by the sound server, not by the program
(pipewire-pulse's `client.access = "bottle"` for that address; a program
naming its own access in its property list is ignored), and WirePlumber
gives them read-and-call permissions on sound devices and streams only:
everything else with a media class (cameras, video streams, MIDI) is
hidden from them altogether, so it can't be listed or linked. They also
can't load sound-server modules (those run outside the sandbox; a network
tunnel would reach past `network = no`) or change settings and the default
devices. This is how Flatpak does it: an app given the PulseAudio socket
(`--socket=pulseaudio`) gets no PipeWire socket, pipewire-pulse marks its
connections ("flatpak", from the app's `.flatpak-info`; PipeWire's
`module-protocol-pulse/server.c`) and WirePlumber gives them read and
call permissions; cameras and screen streams reach it only through the
portals' restricted PipeWire connections (OpenPipeWireRemote), which
bottles don't have. Sources: Flatpak's sandbox permissions
(https://docs.flatpak.org/en/latest/sandbox-permissions.html), the
ScreenCast portal's OpenPipeWireRemote
(https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html),
PipeWire's access module (https://docs.pipewire.org/page_module_access.html)
and its pulse server's per-address `client.access` and module loading
(https://docs.pipewire.org/page_module_protocol_pulse.html), and
WirePlumber's client access policy and `access.permission-managers`
(https://pipewire.pages.freedesktop.org/wireplumber/policies/client_access.html,
https://pipewire.pages.freedesktop.org/wireplumber/daemon/configuration/access.html).
The configuration is in `recipes/pipewire` and `recipes/wireplumber`
(`50-transom-bottles.conf` in each, and pipewire's `bottle-access.patch`).
Checked with a screen share running (R12, `bottle-audio`): the share's
node (a `Video/Source` made by transom-portal) isn't among the bottle's
sources, has no permissions for the bottle's client, and the bottle's
recordings that asked for it by node id and by serial weren't linked to
it (its only link is to the sharing app's own stream). Windows programs
can't share the screen themselves: Wine has no path to the ScreenCast
portal (`screen-sharing.md`).

**After Wine changes** (R12 patch, 2026-12-06): a bottle's Windows folder
(its Wine prefix: the registry, `C:\windows`) is brought up to date for
the Wine it runs on. Wine does this itself only when the date of its
`wine.inf` file changes, and Transom's builds give that file the same
date every time, so bottles made before R12 were never brought up to
date for R12's Wine: they had no copy of Wine's PulseAudio driver
(`winepulse.drv`) in `C:\windows\system32`, Wine fell back to its ALSA
driver, which can't reach the sound server from a bottle, and programs
had no sound at all (a game's sound failed to start). Transom now keeps
its own mark in each prefix (`.transom-wine`: the wine package's version
and a fingerprint of Wine's files) and, when a bottle starts and the mark
is another Wine's (or missing, as in every bottle made before this
update), first runs the bottle on its own while Wine's start-up brings it
up to date, as Wine does after an update; then the program starts as
usual. That run is in the bottle's sandbox, but with empty folders
standing in for your Desktop, Documents and the rest, and no drives or
network: Wine's update makes folders in the profile's Documents and
Pictures (Proton's Music, Videos, Templates, Screenshots ...), which would
otherwise appear in your own (where a bottle's profile folders aren't
yours, as in the shared base, the empty ones it made are removed again). Its messages go to `refresh.log` beside the
bottle's `run.log`. It is done in the bottle as you see it: your layer over an installed
program (your own registry files there hide the installed ones), or a
portable program's layer; the shared base that portable programs are
built on is brought up to date before a new portable program's first
start. Installed programs' own folders (`C:\Programs`, the system's) are
never run by Wine as an administrator: their files came from an
installer, and running Wine there outside a sandbox would run whatever it
left. The new driver files are linked to the system's copies as that run
ends, as in a new bottle. Sound devices Wine's ALSA driver had
recorded stay in the registry, marked not present (as unplugged devices
are on Windows); programs play on the PulseAudio driver's devices.

- **The first start of each bottle after Wine changes takes longer**:
  about 4.5 s more in the test VM (bringing the bottle up to date took
  4.5 s, then the program started as usual: 7 s for a test program that
  otherwise starts and ends in 2.5 s); a new portable program's first
  start after it also brings the shared base up to date, about 4 s, once.
  On a slower computer it takes longer. Each person's layer and each
  portable program is brought up to date once, at its own first start.
- **A program started while another program of the same bottle runs**
  doesn't bring it up to date (Wine is running there already); the
  bottle's next start does.

- **Quirks and limits**: a program can still hear what other programs play
  (a sink's monitor, as with PulseAudio itself and Flatpak) and see other
  programs' sound streams and their names; with read-and-call permissions
  it can stop another program's stream, as PulseAudio always allowed. A
  Linux program a Windows program starts inside the bottle has the same
  sound access, and no PipeWire: PulseAudio programs (`pactl`, `paplay`)
  work there, PipeWire's own tools (`pw-cat`) and ALSA programs don't
  (Transom's ALSA goes to PipeWire's socket). Wine's own sound driver for
  Windows programs is the PulseAudio one, so this doesn't touch them.

**Web links** a program opens (a link in its window, Help pages, "visit
our website") open in Jalousie, outside the bottle: Wine hands them to the
bottle's `xdg-open`, which passes the address to the desktop shell through
a socket (since 2026-11-14, docs/browser.md J8). Only http and https
addresses leave a bottle, and at most five in ten seconds; a program can't
have files or other programs opened outside it this way, so a `file:`
link (a report a program saved and opens in the browser) and a `mailto:`
link do nothing.

## Theme (R12 patch)

Windows programs that follow Windows' theme (light or dark, and the
accent colour: Starsworn, Quill, SASFlat and StepBench among them) read
it from the registry. In a bottle they found nothing there and fell back
to Windows' light defaults and blue. Each time a bottle starts, Transom
writes your current theme where Windows keeps it, in the bottle's
registry (your own, in your layer):

- `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`:
  `AppsUseLightTheme` and `SystemUsesLightTheme`, 1 in the light theme
  and 0 in the dark one (`theme =` in your `desktop.ini`).
- `...\Software\Microsoft\Windows\DWM`: `AccentColor` (0xFFBBGGRR),
  `ColorizationColor` and `ColorizationAfterglow` (0xC4RRGGBB, as Windows
  writes them for an accent chosen in Settings): your accent (`accent =`,
  or your colour scheme's).
- `...\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent`:
  `AccentPalette` (eight colours of four bytes, red, green, blue and a
  zero, lightest first, your accent fourth), `AccentColorMenu` (the
  accent) and `StartColorMenu` (the first darker shade), 0xFFBBGGRR.
  Wine's own WinRT colours (`UISettings`, which .NET and other programs
  ask) come from this palette too.

The palette's shades are made as Windows makes its own as closely as can
be measured: Windows doesn't document it. Its palette for its default
blue keeps the hue; the darker shades are the accent scaled towards black
(74.5%, 54.8% and 31.2% of each of red, green and blue) and the lighter
ones the accent mixed with white (27%, 48% and 70% of the way). Made so,
Windows' own blue palette comes back to within 4 steps a channel, the
lightest shade within 13.

**Quirks and limits**

- **A change shows at the program's next start**: programs read the theme
  as they start, and Transom writes it as a bottle starts. A program that
  is running doesn't change colour (Windows tells running programs with a
  message, `WM_SETTINGCHANGE` "ImmersiveColorSet"; that is a later step).
- **A program started while another program of the same bottle runs**
  gets the theme as it was when the bottle started: Wine holds the
  registry in memory while the bottle runs and writes it back when it
  ends, so the file is only changed while it doesn't run.
- **Wine's own controls follow the dark setting a little**: Wine's
  `ShouldAppsUseDarkMode` (which some programs ask for dark title bars and
  menus) reads `AppsUseLightTheme`, so programs that ask it now get the
  dark answer in Transom's dark theme, as on Windows.
- **High contrast isn't set**: Transom has no high-contrast theme, so
  programs see it off, as on a Windows computer that never turned it on.
- **The eighth colour of `AccentPalette`**, which Windows fills with a
  colour of its own, is the darkest shade again.

## Graphics: DXVK and Wine's own Direct3D

Direct3D 9, 10 and 11 run on Vulkan through DXVK, and Direct3D 12 through
VKD3D-Proton, the same versions as in Proton 11.0-2e. On GPUs without
Vulkan (Radeon HD 2000 to 6000, such as the dv6's HD 5650, and NVIDIA cards
on nouveau) `direct3d = auto` uses Wine's own Direct3D on OpenGL instead.

**Upscaling** (design 7; roadmap step 10): with `upscale = fsr` (AMD
FidelityFX Super Resolution) or `nis` (NVIDIA Image Scaling) in
`[graphics]`, the program runs inside **gamescope**, full screen, drawing
at `render` (1280x720 unless set), which gamescope scales up to the screen:
a game an old GPU can't run at the screen's size runs at a smaller one and
still fills it. Set it as an administrator: `transom admin bottle set ID
graphics upscale fsr`.

**Quirks and limits**

- **Upscaling hasn't run on a real GPU yet**: gamescope needs a Vulkan GPU
  that can share its images, which the test VM's software Vulkan can't, so
  only the command it runs is tested (step 15, on the midrange laptop).
- **No upscaling without Vulkan**: the worst-case laptop's Radeon HD 5650
  (and other GPUs without Vulkan) can't run gamescope; `upscale` there
  leaves the program unable to start.
- **Direct3D 12 needs a Vulkan GPU**: there is no fallback.
- **Wine's own Wayland support isn't used**: programs show through
  XWayland, as in Proton.

## .NET programs

Programs built on .NET 5 and later (and .NET Framework, through Wine Mono)
run as on Windows, self-contained or not: Windows Forms, console programs,
and libraries such as Microsoft.Data.Sqlite.

**Quirks and limits**

- **Wine Mono is found by its Linux path**: each bottle's start names its
  folder (`/usr/share/wine/mono`) in the registry, where Wine looks first
  (`HKCU\Software\Wine\Mono`, `RuntimePath`): Wine otherwise looks for
  it only through a drive letter, and bottles have no drive for the
  system's folders (R12 patch; until then .NET Framework programs in a
  bottle couldn't find it once the bottle was made).
- **Culture data comes from Windows' own tables** (Wine's NLS files), as
  .NET on Windows can be set to do (`DOTNET_SYSTEM_GLOBALIZATION_USENLS`):
  .NET's usual ICU library isn't one Wine provides in a form it accepts.
  Dates, numbers and sorting follow the Windows rules for the culture, which
  differ in small ways from ICU's (some sort orders, rarer cultures).
- **Microsoft Edge WebView2 is Transom's own runtime**, on the browser's
  Chromium (`browser.md`): programs that show their window through it
  (SASFlat Studio, Quill's `document` control) find it where Edge's would
  be. It differs from Edge's in small ways, listed in `browser.md`; only
  64-bit programs find it, and only in bottles made since it was installed.

## Fonts and text

Windows programs ask for Windows' fonts by name; each bottle maps the names
to installed fonts with the same letter widths, so forms and documents lay
out as on Windows: Segoe UI is Selawik, Arial is Liberation Sans, Times New
Roman is Liberation Serif, Courier New is Liberation Mono and Consolas is
Cascadia Mono. Programs that open the font files themselves (games, PDF
writers) find them in `C:\windows\Fonts` under Windows' file names
(`segoeui.ttf`, `arial.ttf` and the like).

Characters a program's font doesn't have come from DejaVu Sans (symbols:
arrows, shapes, ticks and crosses, warning signs; Greek and Cyrillic) and
Noto Emoji, as Windows takes them from Segoe UI Symbol and Segoe UI Emoji.

**Quirks and limits**

- **Emoji are drawn in one colour** in forms and other Windows text drawing
  (GDI), as on Windows, but in Noto's outline style rather than Segoe's.
- **Selawik has no italic**: italic Segoe UI text is slanted by Wine.
- **Chinese, Japanese, Korean and other scripts Selawik and DejaVu Sans
  don't cover** show as boxes: no fonts for them are included yet.

## Video and sound files

Programs and games play video and sound files through Media Foundation or
DirectShow, as on Windows. Wine reads the files with FFmpeg and decodes them
with GStreamer (and FFmpeg's decoders), as Proton does: MP4, MOV, Matroska
and WebM, AVI, WMV and WMA (ASF), MPEG program and transport streams, WAV,
MP3 and AAC; H.264, H.265, VP8, VP9, AV1, MPEG-1, -2 and -4, the WMV and
VC-1 codecs, and most sound codecs.

**Quirks and limits**

- **Video is decoded by the processor**, not the graphics card: VA-API and
  the like aren't used (as in Proton). Very large videos (4K) can stutter on
  older computers.
- **Ogg (Vorbis, Theora) doesn't play through DirectShow**: GStreamer's
  Ogg reader isn't included. Windows doesn't play Ogg there either without
  extra codecs; games that use Ogg decode it themselves.
- **Proton's video conversion for games whose videos Wine can't play**
  (its "media converter", which swaps in pre-converted copies from Steam)
  isn't used: games here play their own files.
