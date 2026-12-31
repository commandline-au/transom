# Hardware

What roadmap step 8 adds: the manufacturer drivers and firmware (the non-free pack), sound and webcams,
access to devices for the person at the computer, game controllers, power
(battery, lid, power button, sleep, brightness, power modes), Bluetooth,
screens, hybrid graphics, printing and scanning. Each section ends with its
quirks and limits.

## If Transom stops while starting

Transom's first two programs, transom-boot (which finds and checks the
system image) and transom-init (which starts everything else), run as the
kernel's process 1. If either stops, it must not simply end: the kernel
then panics, and its report fills the screen, hiding the reason.

- **A fault in either program stops the system with its message on screen**:
  a line beginning `transom-boot crashed:` or `transom-init crashed:`, the
  place in the code and the reason, then *Please report the line above*. A
  photo of the screen is enough to report it. Holding the power button
  switches the computer off.
- **A PC with a serial port that isn't there.** Transom's command line names
  the screen and the first serial port as consoles, the serial port last,
  so that it is the main one (the automated tests read it). Some PCs'
  firmware describes a serial port with no chip behind it (laptops' docking
  ports: the HP Pavilion dv6); the kernel makes it the main console anyway,
  and nothing written to it arrives. transom-boot and transom-init notice
  (the port's type is *unknown*) and use the screen instead: their messages
  and the encrypted disk's passphrase prompt appear there, and no console
  sign-in is started on the dead port.
- `transom.crashtest=boot` or `transom.crashtest=init` on the kernel command
  line makes the program crash on purpose, for the tests (`boot-crash`,
  `init-crash`).

Quirks and limits:

- **Before 2026-11-20** a missing serial port stopped the start at once,
  with only the kernel's *Attempted to kill init! exitcode=0x00006500* on
  screen (101 is the code a Rust program ends with when it crashes). On the
  dv6 that happened 2 seconds after the kernel started, at transom-boot's
  first status line (its `ttyS0` has type 0); the message itself was lost.

## Testing the memory

The boot menu has *Memory test (memtest86+)*, on the live disc and (from
the eighth update) on an installed Transom, for a PC that
crashes or freezes for no clear reason (bad memory is a common cause). It
runs instead of Transom, testing the memory pass after pass; errors show in
red with the address. One full pass takes from minutes to an hour or more,
depending on the amount of memory. Esc or the power button ends it.

Quirks and limits:

- **An installed Transom** gets it from its slot: each update brings its
  own boot menu entries (`menu.cfg`, updates.md). A system installed
  before the eighth update gets the entry with that update: the update
  writes the boot menu again once, keeping its other systems (Windows),
  and keeps the old one as `grub.cfg.old`.
- On a UEFI PC with Secure Boot on, it starts only once Transom's key is
  enrolled (as for Transom itself, `install-guide.md`): the program is
  signed with Transom's key, like the kernel images.
- Tested in the VM, BIOS and UEFI with Secure Boot (`boot-memtest-bios`,
  `boot-memtest-uefi`); real PCs differ in how their keyboards work there
  (memtest86+ has options for USB keyboards on its own menu, F1).

## Manufacturer drivers and firmware (the non-free pack)

Many devices need a file from their maker loaded into them before they
work: Radeon and newer AMD graphics, Intel Wi-Fi and Bluetooth, Realtek and
MediaTek Wi-Fi, sound DSPs on newer laptops. These files are not open
source. Transom keeps them apart from the open system, in a pack of their
own (design 4.3). Since R16 everything a person sees calls it
**manufacturer drivers and firmware** ("closed source, free of charge"):
until then it was the *non-free firmware pack*, Debian's word, which read
as "costs money" (the maintainer, 2026-12-15). Its files, its settings and
`transom admin firmware on|off` keep their names (`nonfree.erofs`,
`/usr/lib/nonfree`).

- **On the live disc** the pack is a verified image of its own
  (`transom/nonfree.erofs`, checked block by block with dm-verity like the
  system image). The normal boot entries use it; the kernel looks in it
  first when a driver asks for a file, then in the open
  `/usr/lib/firmware`.
- **Transom without manufacturer drivers** in the boot menu leaves it
  out: the system is then 100% open source, and devices that need the pack
  don't work (a Radeon HD 5650, for example, gets no acceleration and no
  power management).
- **An installed system** uses the pack too, unless the installer's
  checkbox (*Use manufacturer drivers and firmware*, on by default) was
  cleared.
  `transom admin firmware off` (or `on`) changes it from the next start;
  the boot menu's *Transom without manufacturer drivers* leaves it out for
  one start (a system installed before R16 has its entry renamed at its
  next update).
- **CPU microcode** (Intel's and AMD's processor fixes) is part of the pack.
  The boot menu loads it before the kernel, so it applies from the very
  start. The "without" entry leaves it out too.
- **What's in it:** `transom firmware` lists the pack's packages, their
  versions and licences (the full licences are in `/usr/lib/nonfree/licenses`),
  and which drivers in this PC use firmware from it. An administrator also
  sees which files drivers asked for and didn't find this boot.

The pack holds the same firmware as Arch Linux's default `linux-firmware`
set (AMD, Intel, Atheros/Qualcomm, Broadcom, Cirrus, MediaTek, NVIDIA,
Realtek, Texas Instruments and the rest), plus Intel's microcode and, from
R12, NVIDIA's graphics driver (*The NVIDIA driver*, below). Arch's
optional server and ARM extras (Mellanox and Netronome network cards,
Cavium, QLogic, Marvell, Qualcomm SoCs) are left out.

**Quirks and limits**

- **The pack makes the disc bigger:** about 430 MB of the ISO's size is
  firmware, and from R12 about 336 MB more is NVIDIA's driver (765 MB in
  all).
- **If the pack fails its check** (a damaged disc), Transom starts without
  it and says so on the screen, rather than not starting.
- **The installer** (roadmap step 13) asks before copying the pack to disk;
  until then the pack exists only on the live disc.
- **NVIDIA's driver** is in the pack from R12 (*The NVIDIA driver*, below);
  without the pack, NVIDIA cards use nouveau.

## The NVIDIA driver

From R12 the non-free firmware pack carries NVIDIA's own graphics driver, so
an NVIDIA card gets full speed, Vulkan for DirectX games (DXVK,
VKD3D-Proton) and proper power management instead of nouveau. Nothing has
to be installed or chosen: at each start Transom looks at the NVIDIA cards
by their PCI device IDs and picks the driver for each.

**Which cards** (the 580 branch, decided 2026-12-04):

| Cards | Driver |
|---|---|
| Turing and newer: GeForce GTX 16, RTX 20, 30, 40, 50 | NVIDIA's, with its open kernel modules |
| Maxwell, Pascal, Volta: GeForce GTX 750, 900 and 10 series (and the 800M and 900M laptop chips) | NVIDIA's, with its proprietary kernel modules |
| Kepler and older: GeForce GTX 600, 700 (but the 750), and before | nouveau (the open driver) |

Why one branch, and why 580: NVIDIA's 580 branch is the last for Maxwell,
Pascal and Volta, and it also drives every newer card; the branches after
it support Turing and later only. Of Transom's test machines two have
Turing and newer cards (an RTX 4060, an RTX 2070) and one, the Acer VN7,
a Maxwell GTX 850M, which nouveau drives too slowly to play on (it can't
raise that chip's clocks). One branch covers all three in about 336 MB of
the pack (539 MB unpacked). Dropping Maxwell to Volta would save only the
proprietary kernel modules (about 100 MB) and allow a newer branch for the
Turing and Ada cards, whose newer features nothing in Transom uses yet;
two branches (580 for the old cards, a current one for the new) would add
about 235 MB. So 580 alone, until it stops being updated for Transom's
kernel or the VN7 goes. Sources: NVIDIA's README for 580.196.11
(*Supported NVIDIA GPU Products*: the GTX 850M, 10DE:1391, the RTX 2070,
10DE:1F02, and the RTX 4060, 10DE:2882, are on the list; Kepler cards such
as the GTX 650 are under *the 470.xx driver*; *Open Linux Kernel
Modules*: "The proprietary flavor supports the GPU architectures Maxwell,
Pascal, Volta, Turing, and later GPUs until Blackwell ... The open flavor
of kernel modules supports Turing and later GPUs"), and the README of the
newest branch at the time, 620.85.02, which lists Maxwell, Pascal and
Volta cards under "The 580.xx driver supports the following set of GPUs"
as legacy.

**How it is chosen.** Two startup items (`system-ini.md`):

- `gpu-select`, before the device manager starts, finds the NVIDIA cards
  and looks each up in the driver's own list (`/usr/lib/nonfree/nvidia/
  gpus.txt`, made from NVIDIA's `supported-gpus.json` when the driver is
  built). If NVIDIA's driver is to be used, it keeps nouveau from being
  loaded for this start.
- `gpu-driver`, once the data disk is mounted, reads `[graphics] nvidia`
  and whether the driver failed here before, then loads the kernel modules
  (`nvidia`, `nvidia-modeset`, `nvidia-drm` with kernel modesetting and its
  own text console, `nvidia-uvm`), makes NVIDIA's device files and puts
  its OpenGL and Vulkan files where programs look.

One kind of kernel module serves all the cards: the open ones when every
card takes them (as NVIDIA advises), the proprietary ones when a Maxwell to
Volta card is there (they drive Turing to Ada too). A Blackwell card beside
a Maxwell to Volta one gets the open ones and the older card goes without a
driver; a Kepler card beside a supported one keeps nouveau.

**If it fails, nouveau takes over by itself:**

- the driver doesn't load (`gpu-driver`): it is unloaded, nouveau loaded;
- the desktop doesn't start on it: if the compositor ends with an error,
  or hasn't started drawing within 30 seconds, or can only draw in
  software on an NVIDIA card that drives the screen, the sign-in program
  unloads the driver, loads nouveau and starts the desktop again.

Either way a notification on the desktop says what happened, `transom
gpus` says why, and on an installed system the failure is kept
(`/data/nvidia-failed`), so later starts use nouveau straight away (and
say so) until `transom admin nvidia retry`. If nouveau can't take over
without a restart (the driver won't unload), the screen shows a text
sign-in saying to restart. Never a black screen while either driver can
light it; for a card neither can, the boot menu's *basic graphics* starts
without either.

**Not using it:** `[graphics] nvidia = off` in system.ini (Settings, Games
and performance: *NVIDIA driver*), `transom.nvidia=off` on the kernel
command line (one start, or the live disc), the boot menu's *basic
graphics* or *without manufacturer drivers* entries.

**Hybrid laptops (Optimus):** the desktop stays on the integrated GPU; a
program goes to the NVIDIA card with PRIME render offload, exactly as with
nouveau (*Hybrid graphics*, below): `transom run-on discrete`, the start
menu's *Open on the discrete GPU*, an app's `gpu = discrete`. With NVIDIA's
driver that sets its own offload variables (`__NV_PRIME_RENDER_OFFLOAD`,
`__GLX_VENDOR_LIBRARY_NAME=nvidia`, and `__VK_LAYER_NV_optimus=NVIDIA_only`
for Vulkan). On a laptop whose NVIDIA card is Turing or newer, the card is
switched off when nothing uses it (runtime D3: `NVreg_DynamicPowerManagement
=0x02`, and runtime power management on for the card's graphics, sound,
USB and USB-C functions).

**Sleep and hibernation:** the driver keeps the card's video memory over
sleep (`NVreg_PreserveVideoMemoryAllocations=1`); the power service tells
it before sleeping and after waking (`/proc/driver/nvidia/suspend`), as
NVIDIA's own systemd services do elsewhere. The memory is saved in
`/var/tmp`, which is in memory, so a game with most of the card's memory in
use needs as much free memory to sleep; hibernation saves it with the rest.

**What's in it** (`/usr/lib/nonfree/nvidia`): the kernel modules of both
kinds, built for Transom's kernel and signed with Transom's module key (so
they load under Secure Boot; `images.md`); the GSP firmware the open
modules load; OpenGL (GLX, EGL, OpenGL ES) through libglvnd; Vulkan, with
NVIDIA's Optimus layer and ray tracing; the GBM backend and NVIDIA's EGL
platforms for Wayland, GBM and X11, which the compositor and XWayland draw
with; NVML and `nvidia-smi`; NVIDIA's application profiles; its list of
cards; the licences.

**Left out**, because nothing in Transom uses them yet: CUDA and OpenCL,
NVENC, NVDEC and VDPAU (video encoding and decoding: Transom has no VA-API
or VDPAU programs yet), DLSS (NGX), the smooth-motion layer (it needs
CUDA), OptiX, Vulkan SC, the X driver, `nvidia-settings`,
`nvidia-persistenced`, `nvidia-powerd` (Dynamic Boost on newer laptops),
and the 32-bit libraries (Transom's Wine is 64-bit only, WoW64; it runs
32-bit Windows programs without them). Together these would add about
290 MB to the pack (610 MB unpacked), and the 32-bit libraries more.

**Licence.** NVIDIA's licence (`/usr/lib/nonfree/licenses/nvidia/LICENSE`,
also listed by `transom firmware`) lets the driver be distributed with an
open-source kernel as long as its binary files aren't modified and the
licence goes with every copy: Transom copies NVIDIA's libraries as they
come (nothing stripped or patched); the kernel modules are built and
linked as NVIDIA's own build does, NVIDIA's binary object untouched, then
lose their debug information (as DKMS does by default) and get Transom's
signature appended. The open kernel modules are MIT/GPL (built from
NVIDIA's published source); the list of cards is under its own permissive
licence, kept beside it. Its terms for the person using it are NVIDIA's,
not Transom's: among them, the GeForce driver is licensed only for GeForce
cards you own, and not for data-centre use (its section 2.8), which
matters for a Transom server role on a GeForce card in a data centre.

**Quirks and limits**

- **The pack is bigger:** NVIDIA's driver adds about 336 MB to the pack
  (539 MB unpacked; the pack is 765 MB in all) and about 340 MB to the ISO
  (1876 to 2214 MB).
- **Without Secure Boot** (a PC with a legacy BIOS, such as the RTX 2070
  test desktop) the modules load the same way: their signature is still
  checked against Transom's key, but nothing would refuse an unsigned one.
- **A card's own USB and USB-C controllers** (Turing cards such as the RTX
  2070 have a USB 3.1 controller and a USB-C one beside the GPU) are driven
  by the kernel's own drivers (xhci_hcd, i2c-nvidia-gpu and ucsi_ccg),
  whichever GPU driver is loaded; NVIDIA's driver and nouveau leave them
  alone. Some such cards' USB-C controller is known elsewhere to answer
  slowly at start (a *ucsi_ccg* error in the kernel's log); whether it
  delays Transom's start is one of the RTX 2070's hardware checks.
- **Tested only in VMs so far** (no NVIDIA card was at hand): it builds,
  is signed, is chosen and falls back as it should, but driving a real card
  waits for the hardware tests (`hardware-testing.md`, *The NVIDIA driver*).
- **A card newer than the driver** (not on its list) gets nouveau, as
  does a Kepler or older card; `transom gpus` says which and why.
- **Only one kind of kernel module at a time**: see the mixed-cards rule
  above.
- **Maxwell, Pascal and Volta can't be switched off at idle** (no runtime
  D3 before Turing): on the Acer VN7, the GTX 850M stays powered at idle
  clocks while the driver is loaded. `[graphics] nvidia = off` leaves it to
  nouveau, which switches it off (design 4.4).
- **Runtime D3 on Turing laptops** depends on the firmware (ACPI) and, with
  the open kernel modules, NVIDIA's support (Ampere and newer for the
  full saving); desktop cards are never switched off.
- **NVIDIA's device files are readable and writable by everyone**
  (`/dev/nvidia*`, mode 0666), as NVIDIA's installer makes them, like
  render nodes: what a program may do with the card is the driver's to
  check. Bottles get them too (not `nvidia-uvm`, CUDA's).
- **Flatpak apps** bring their own copy of NVIDIA's libraries: Flatpak
  downloads the matching `org.freedesktop.Platform.GL.nvidia-580-196-11`
  extension (a few hundred MB) from Flathub on the first install or update
  after the driver is in use, and again whenever the driver's version
  changes. Until then Flatpak apps draw in software.
- **No hardware video decoding** for Transom's own programs (Jalousie
  decodes video on the processor); Flatpak players with their own NVDEC
  support (through the extension above) can use the card.
- **The smooth-motion layer** NVIDIA's Vulkan file names
  (`VK_LAYER_NV_present`) isn't in the pack: setting
  `NVPRESENT_ENABLE_SMOOTH_MOTION=1` makes Vulkan programs report it
  missing.
- **The fallback notice is longer than its pop-up**: the pop-up shows its
  first lines for 20 seconds; the whole text (why, and how to try again) is
  in the notification centre (the bell) and in `transom gpus`.
- **Leave `gpu-select` and `gpu-driver` both on, or both off.** With
  `gpu-driver = no` in `[startup]` alone, a card chosen for NVIDIA's driver
  gets neither it nor nouveau (only the firmware's screen); to keep
  NVIDIA's driver out, use `[graphics] nvidia = off`.
- **A driver update needs a new Transom update**: the modules are built for
  one kernel; if they don't match the running kernel (they always come
  with it), `gpu-driver` says so and nouveau is used.
- **The 580 branch gets fixes, not features**: NVIDIA keeps it up to date
  for security and new kernels as a long-term branch; when it stops
  building against Transom's kernel, Turing and newer cards move to a
  current branch and Maxwell to Volta to nouveau (roadmap).

## Device access

Sound cards, webcams, game controllers, optical drives, scanners, security
keys and the radio switches belong to whoever is signed in to the desktop
at the computer, and only while they are. Transom gives that person an ACL
on each such device when they sign in (and on each one plugged in later),
and takes it back when they sign out. This replaces logind's "uaccess" on
other Linux systems; no group membership is involved.

The list is in `/usr/lib/udev/rules.d/70-transom-uaccess.rules`.

**Quirks and limits**

- **Someone signed in over SSH, or on a text console, gets none of these
  devices**, even with the same account as the desktop.
- **A limited account gets no optical drive** (no block devices, R13,
  `accounts.md`): a data disc is a drive an administrator allows; audio
  CDs and burning need another account.
- **Keyboards and mice are not on the list.** The desktop reads them
  through seatd; a program can never read keys straight from the keyboard,
  which keeps the secure prompt's password private.
- **Raw access to game controllers** (for gyros, touchpads and lights, as
  Steam and SDL use) is limited to known controller makers: Valve, Sony,
  Nintendo, Microsoft's Xbox controllers, 8BitDo, PowerA, Hori, Nacon and
  Razer's controllers. A controller from another maker still works as a
  normal controller; only those extras are missing.

## Sound

PipeWire runs in each desktop session, with WirePlumber choosing the
devices and remembering volumes. Programs that use PulseAudio (most games
and browsers) or ALSA reach it without knowing. The volume is in quick
settings (the network/sound/battery icons on the taskbar) and on the
keyboard's volume keys, which show a small indicator.

- `alsamixer` and `speaker-test` are there for checking a card at the
  console; `wpctl status` lists PipeWire's devices.
- Sound threads run at real-time priority, so sound doesn't break up when
  the computer is busy. A real-time thread that runs for two seconds
  without pausing is stopped, and the kernel keeps 5% of each processor for
  the rest, so a faulty program can't freeze the computer. (The limit was
  200 ms until 2026-12-19. PipeWire catching up after the computer had
  stalled went past it, and was killed: all sound stopped for a second, and
  programs that don't connect again had none until restarted. Seen in VMs
  on a busy PC; the desktop's log then says `stopped (signal: 9
  (SIGKILL)); starting it again name="pipewire"`.) Jalousie connects again
  by itself (`jalousie-sound-restart`).

**Quirks and limits**

- **The volume shown in quick settings is read when the panel opens** and
  once a minute; a change made by another program shows from then on.
- **Volume keys change the volume in steps of 5%** (Windows uses 2%).
- **No JACK, AirPlay or network audio yet**, and no LDAC or AAC Bluetooth
  codecs (SBC, aptX, aptX HD and Opus are there).
- **Sound files:** `pw-play` plays WAV, AIFF and other uncompressed files
  only; media players bring their own decoders.
- **Internal microphones get at most +10 dB of boost** (the first step of
  the codec's boost stage). PipeWire merges the boost into the input
  volume, so without the limit 100% meant the full boost: on the HP dv6
  (+30 dB) the microphone hissed at 11% of full scale with no one speaking
  and speech clipped. A quiet microphone can be turned up past 100% in
  software (`wpctl set-volume @DEFAULT_AUDIO_SOURCE@ 1.5`). Microphones
  plugged into a jack aren't limited.
- **`speaker-test`'s voice files are mono**: played with `pw-play` they
  come from both sides. `pw-play --channel-map=FL` (or `FR`) sends one to
  one side.

## Touchpads

Tapping the touchpad clicks (as on Windows; Linux's own default is off),
two fingers scroll, two-finger tap is a right-click, and the pad ignores
touches while you type. Quirks and limits:

- **Quick settings** (Windows+A) has *Tap to click*, *Reverse scrolling*
  (the page follows the fingers, as on a phone) and *Pad off with mouse*
  (the touchpad does nothing while a mouse is plugged in, and works again
  when it is unplugged) when the computer has a touchpad. They are per
  person (`desktop.md`). Settings' **Mouse and touchpad** page (tenth
  update) has those, the pointer speed and *Tap with two fingers to
  right-click*. A laptop's pointing stick (the nub in the keyboard) stays
  on with a mouse.
- **Two-finger tap can't be switched off on its own**: libinput, which
  reads the touchpad, offers only which buttons taps of two and three
  fingers mean. With *Tap with two fingers to right-click* off, a
  two-finger tap is a middle click (it pastes in some Linux programs) and
  a three-finger tap right-clicks.
- Pads that click with the whole surface (clickpads) use the bottom
  corners as the left and right buttons, as Windows' older drivers did.
- **A tap at the bottom of a clickpad just after moving the pointer is
  sometimes ignored.** libinput takes a touch that starts in the pad's
  bottom strip for a resting thumb, and a tap there within a moment of the
  finger moving the pointer is dropped as one. It happens with the taskbar
  most, since the finger ends low on the pad. Tap a little higher on the
  pad, or after a short pause, or press the pad's left corner. libinput
  does this only on pads at least 50 mm tall (the HP dv6's is 52 mm).
- Not tested in the VM (QEMU has no touchpad); checked on the test laptops
  (roadmap step 15). A `libinput record` from a laptop can be replayed in
  the VM through libinput (`tools/evreplay.c`,
  `tests/vm/manual/tp-replay.ini`) to see what libinput made of each touch.

## Webcams

USB webcams (UVC, nearly all of them) appear in PipeWire as video sources
and are given to the person at the computer like sound cards.

**Quirks and limits**

- **The cameras built into some newer laptops (Intel IPU6 and later, "MIPI"
  cameras) don't work yet:** they need libcamera, which isn't included.

## Game controllers

Xbox (wired and wireless adapter: `xpad`), PlayStation 4 and 5
(`hid-playstation`), Switch Pro and Joy-Cons (`hid-nintendo`), Steam
Controller and Steam Deck (`hid-steam`) and generic USB pads work with the
kernel's own drivers, over USB and Bluetooth. Programs can make virtual
controllers (`/dev/uinput`, as Steam Input does).

**Through Steam** (R14): Valve's device rules (`steam-devices`) give the
person at the computer their controllers' raw HID devices, as Steam Input
needs for a DualSense's touchpad and gyro, Switch Pro controllers and
Steam Controllers, and VR headsets (Valve Index, HTC Vive, Oculus/Meta
and others) for SteamVR. Flatpak's Steam can't install udev rules itself;
Flathub asks the system to carry these. Not yet tried with real
controllers or a headset (to do on the test machines).

## Power

`transom-powerd` acts on the power and sleep buttons and the lid, warns
when the battery is low, and acts when it is nearly empty. The desktop
turns the screen off and puts the computer to sleep when nobody uses it. All
of it is set in `[power]` in system.ini. A change to the screen and sleep
times applies by the next time the idle timer runs out (from the eighth
update; before it, only at the next sign-in, so `sleep_after = never` set
while signed in still let the computer sleep once more):

| Setting | Default | Meaning |
|---|---|---|
| `power_button` | `sleep` | `sleep`, `hibernate`, `shutdown` or `nothing` |
| `lid` | `sleep` | closing the lid on battery: also `lock` |
| `lid_on_ac` | as `lid` | closing the lid while plugged in |
| `lid_docked` | `nothing` | closing the lid with another screen connected |
| `screen_off_after`, `screen_off_after_on_battery` | `10m`, `5m` | the screen turns off after this long unused (`never` to keep it on) |
| `sleep_after`, `sleep_after_on_battery` | `30m`, `15m` | then the computer sleeps (not while File Explorer is copying or moving files; `never` to stay awake) |
| `low_battery` | `10%` | a notification |
| `critical_battery` | `5%` | the computer hibernates (`critical_action`) |
| `critical_action` | `hibernate` | `hibernate`, `sleep` or `shutdown` |
| `profile`, `profile_on_battery` | `balanced` | power mode: `power-saver`, `balanced` or `performance` |

Quick settings has the screen brightness (where the screen's brightness
can be set) and the power mode (where it changes anything). The keyboard's
brightness keys show an indicator. `transom power` shows everything at the
console; `transom sleep`, `transom power-mode MODE` and `transom brightness
PERCENT` change it.

The power mode sets the laptop firmware's platform profile (fans and power
limits, where the laptop has one) and the processor's energy preference
(Intel and AMD processors from about 2015) or, on older processors, the
frequency governor (`schedutil`, or `performance` for best performance).

**While File Explorer copies or moves files, the computer doesn't sleep
for being idle**, as Windows' copies keep it awake; the screen still turns
off. `transom power` shows *Idle sleep: held off by 1 program* meanwhile.
Closing the lid, the sleep button and *Sleep* still put it to sleep.
Programs can do the same with the power service's `stay-awake` request
(`src/transom-powerd/src/main.rs`).

**Quirks and limits**

- **The screen locks whenever the computer goes to sleep.**
- **Only File Explorer's copies keep the computer awake**: a copy in
  Terminal (`cp`), a download in Jalousie or a program installing doesn't,
  so a long one needs the mouse touched now and then, or `sleep_after =
  never`.
- **Hibernation needs swap space** to save memory to: the installer makes
  a swap partition (`updates.md`; encrypted with the data when that is),
  so installed systems hibernate, and come back where they were at the
  next start. The live disc has none: there `hibernate` falls back to
  sleep, and a
  critical battery switches the computer off.
- **A video playing in a program that asks for it, or any full-screen
  window, keeps the screen on.** Older X11 programs that only use the X
  screensaver extension to ask don't, unless they are full screen.
- **The sign-in screen follows the same times** (screen off, then sleep).
- **Changing the power mode in quick settings lasts across restarts** (it
  is kept in `/config/power-mode`) and overrides `profile` until changed
  again; `transom admin config set power profile ...` doesn't override it.
- **Brightness steps are 10%**, and the screen never goes fully dark (1%
  at the lowest), because some panels switch their backlight off at 0.
- **Until brightness is first changed, some screens show as 100%** whatever
  they really are: their driver doesn't read the panel's level and reports
  0 (amdgpu on the Dell M4700, 2026-11-20). Transom never sets 0, so it
  takes 0 as "not known" and shows full rather than jumping to nearly
  black at the first brightness key.
- **Batteries in mice, keyboards and controllers aren't shown** yet.
- **Closing the lid again after the computer woke with it closed** is
  needed for the lid action to happen again; a computer that wakes on its
  own (a USB device) with the lid shut stays awake.

- **Power settings take effect at once.** Settings and `transom admin
  config set power ...` change system.ini; the power service reads `[power]`
  again before acting on the next button, lid or battery event (until the
  ninth update it read it only at start, so a lid set to do nothing still
  slept until a restart).

## USB controllers that don't start

Some USB controllers aren't reset by a restart, only by switching the
computer off: the HP desktop's front USB 3.0 controller (TI TUSB73x0)
sometimes comes up as "xHCI HW did not halt ... Host halt failed, -110",
and everything on its ports, keyboard and mouse included, is dead. After
the start-up device scan, the `usb-recover` startup item resets any USB
controller left without a driver and probes it again (up to three times),
and says so in `transom log usb-recover`. If it still has no driver,
switch the computer off at the wall for 30 seconds.

## Bluetooth

BlueZ runs only once a Bluetooth adapter is present: the `bluetooth`
startup item waits for one (`needs = /sys/class/bluetooth/*`) and starts
when it appears, including a USB adapter plugged in later. Pairings are
kept in `/config/bluetooth`. Quick settings switches Bluetooth on and off,
and its Bluetooth page (the arrow on the Bluetooth tile) finds, pairs,
connects and forgets devices; when a device shows a code, the page asks
whether it matches. `bluetoothctl` does the same at the console.

Bluetooth headphones and speakers play through PipeWire (SBC, aptX,
aptX HD, Opus), with the headset microphone where the device has one.

**Quirks and limits**

- **Any signed-in account can use Bluetooth** (BlueZ's own rule), including
  over SSH, as on other Linux systems. Roadmap step 16 reviews this.
- **No file transfer (OBEX) or Bluetooth MIDI.**

## Flight mode

Quick settings has flight mode, which switches every radio (Wi-Fi,
Bluetooth) off and on again through the kernel's radio switches.

## Screens

Every connected screen is used, side by side from left to right. Each one
gets a scale suggested from its size and resolution, as Windows does: 100%
up to about 120 dots per inch, then 125%, 150%, 175% and 200%. The taskbar
is on the main screen (a laptop's own panel, or the first screen); the
others show the wallpaper. `transom displays` lists the screens in use.

**Settings > Display** (or right-click the desktop, *Display settings*)
shows the screens drawn to scale: drag one to where it stands on your
desk (it snaps against the others, edges lined up), choose each one's
resolution and refresh rate and its scale, and which is the main display,
then Apply. Everything changes at once (from the eighth update; before it,
a new main display waited for the next sign-in and modes were set only in
the file). After a new resolution or refresh rate, the page asks *Keep
these display settings?* and goes back to the previous ones after 15
seconds unless you choose *Keep changes*, as Windows does, so a mode the
screen can't show puts itself right.

Settings are per person, in `C:\Users\<name>\Settings\displays.ini`:

```ini
[displays]
; The screen with the taskbar.
main = HDMI-A-1
; Variable refresh rate (FreeSync, G-Sync Compatible, HDMI VRR):
; auto (while a game or other window is full screen), always, or off.
vrr = auto

; One section per screen, named as transom displays shows it.
[HDMI-A-1]
; auto, or 100%, 125%, 150% ... up to 300%.
scale = 125%
; Where its top-left corner is, in scaled pixels; auto puts it to the
; right of the others.
position = 1920,0
; Width x height @ refresh rate; without one, the screen's preferred mode
; (at the highest refresh rate when only the size is given).
mode = 2560x1440@144
```

**Quirks and limits**

- **Changes to displays.ini** apply at once (the desktop follows the
  file), modes and the main display included. A mode written into the file
  by hand isn't put back after 15 seconds: only the Display page asks.
- **The recommended mode** is the one the screen itself prefers (its EDID),
  as on Windows. The list has each resolution and refresh rate the screen
  offers, largest first.
- **After a new resolution, other screens aren't moved**: the Display page
  places the screens again when the sizes change, but a mode changed in the
  file can leave a gap or overlap until the positions are set too.
- **The taskbar is only on the main screen.** Windows shows it on every
  screen by default.
- **Older X11 programs, which includes Windows programs and games through
  Wine, draw at the main screen's full resolution.** That keeps them sharp,
  and a full-screen game at 1920×1080 really renders 1920×1080. But on a
  screen set to 125%, their text and buttons look smaller than other
  programs' until the program is told the scale. Wine is told in roadmap
  step 9, so Windows programs will correct this. On the other screens, X11
  windows are shown at the main screen's scale.
- **VRR needs a screen and a graphics driver that support it** (AMD and
  Intel through Mesa, NVIDIA with its own driver); it is not used in VMs.
- **The pointer is drawn larger only at 200% and above**; at 125–175% it
  stays the 100% size.
- **HDR isn't supported yet** (design 4.1).

**Drawn in software.** `transom gpus` ends with what draws the desktop:
the graphics card's own driver (for example *AMD REDWOOD* or *Mesa Intel HD
Graphics 4600*), or *llvmpipe*, which is the processor doing the drawing.
Software drawing works, but slowly and with the processor busy, and games
won't run well. It happens:

- in VMs without 3D (expected);
- when the card's driver needs firmware and the computer was started
  *without manufacturer drivers* (Radeon cards of before about 2016 do);
- with **basic graphics**, the boot menu entry for PCs whose graphics
  driver fails: the kernel leaves the card's driver out (`nomodeset`) and
  draws on the screen the PC's firmware set up, at 1024×768 on a BIOS PC
  and the firmware's choice on a UEFI one. No brightness control, no
  second screen, and the size may not match the panel. It is for getting
  in and reporting the fault (`transom hardware-report`).

## Hybrid graphics

On a laptop with two GPUs (an Intel or AMD one that drives the screen, and
a discrete NVIDIA or AMD one), the desktop runs on the first. A program can
be sent to the discrete GPU:

- Right-click it in the start menu: **Open on the discrete GPU** (shown
  only when there are two GPUs).
- At the console: `transom run-on discrete PROGRAM ...`
  (`transom run-on integrated ...` takes it back).
- `transom gpus` lists the GPUs, their drivers and screens, and which one
  `discrete` means.

This is PRIME render offload (design 4.4): with Mesa drivers (Intel, AMD,
nouveau) through `DRI_PRIME` and Vulkan device selection, with NVIDIA's
driver through its own offload variables. Frames from the discrete GPU are
copied to the screen's GPU, which costs a little latency, as on Windows.

**Quirks and limits**

- **Games don't go to the discrete GPU by themselves yet.** Game Mode and
  each app's `gpu =` setting arrive with Windows apps and gaming (roadmap
  steps 9 and 10).
- **With NVIDIA's driver** (from R12, *The NVIDIA driver*), the discrete
  card uses NVIDIA's own offload; without it (no pack, an old card, basic
  graphics), nouveau, which is slow on older cards (the VN7's GTX 850M
  among them).
- **Idle discrete GPUs** are switched off by their drivers where they
  support it (AMD, nouveau on most cards, NVIDIA's driver on Turing and
  newer laptops, which Transom sets up); nothing else in Transom controls
  it yet.

## Printing

Printers are found by themselves. A network printer that needs no driver
(IPP Everywhere or AirPrint, which covers nearly every printer made since
about 2013) shows up in Settings' **Printers** page, in `transom printers`
and in programs' print dialogues once it is on the same network, and
printing to it needs no setup. Windows programs print through it too
(Wine, roadmap step 9).

Printing is CUPS, with the filters that turn documents into what the
printer takes (cups-filters and Ghostscript). Finding printers is Avahi,
the `discovery` service (mDNS, what Apple calls Bonjour). While discovery
is on, the firewall lets mDNS answers in (udp/5353; `transom firewall`
shows it). `discovery = no` in `[startup]` stops both, and network printers
are then no longer found.

### The Printers page

**Settings > Printers** (`transom-settings printers`) lists every printer:
the ones found on the network and the ones added (kept). Each shows its
name, its state as CUPS reports it (*Ready*, *Printing*, *Paused*, or
what is wrong: *Out of paper*, *Paper jam*, *A cover is open*, *Ink or
toner low*, *Can't reach the printer* ...), whether it is the
**Default**, its own description, its location and its address. The page
reads them again every few seconds while it is open, and at *Look again*.

| Action | Who |
|---|---|
| **Print a test page** (CUPS's own) | anyone |
| **Queue**: the documents waiting, and **Cancel** for your own | anyone |
| **Add this printer** (a found one, kept for good) | an administrator (secure prompt) |
| **Make default** (a found one is added as the default) | an administrator |
| **Pause** / **Resume** (paused, it still takes documents; they wait) | an administrator |
| **Remove** | an administrator |
| **Cancel** someone else's document | an administrator |
| **Add a printer by its address** | an administrator |

Print to PDF (below) is on the page too; it has no *Remove*.

*Add a printer by its address* takes an `ipp://` or `ipps://` address, or a
host name or IP address (`192.168.1.20`, `printer.local`,
`192.168.1.20:631`), which becomes `ipp://HOST/ipp/print`, where
driverless printers listen; a name is optional (letters, digits, `_`, `-`
and `.`). Printers are added driverless (CUPS asks the printer what it
can do: `lpadmin -m everywhere`) by transom-authd, which runs CUPS's
tools as root after the approval; there is no CUPS web interface, and
none is needed. Added printers are kept in `/config/cups`.

### Print to PDF

**Print to PDF** (CUPS's name: `Print_to_PDF`) is a printer that makes PDF
files, as Windows' "Microsoft Print to PDF": every program sees it,
Windows programs in bottles too. Printing to it brings Transom's **Save
as** window into the desktop of the person who printed, in their
Documents folder with a name from the document's title ("report.txt"
becomes "report.pdf"); **Save** writes the PDF there, as that person,
and **Cancel** (or Escape) saves nothing. The PDF is the one CUPS's
filters make, so text a program printed as text stays text (it can be
selected and searched).

How it is kept safe: CUPS hands the finished PDF to a small backend
(`transom-pdf`), which gives it to the person's own desktop through a
folder only they may open (`/run/cups/pdf/<their number>`); their desktop
asks where to save it and saves it itself. The backend never shows a
window and writes into someone's folder only as them. Printing to Print to
PDF needs the printing program's own account, which CUPS takes from the
connection itself (no password is asked), so a document can't claim to be
someone else's and turn up in their Save window. Documents aren't kept
once they are saved or cancelled (CUPS's `PreserveJobFiles No`, for every
printer).

### Printers connected by USB

The maintainer's decision, 2026-12-18, for the first release: people with
older PCs often have a USB printer, and until then none worked. **IPP over
USB** carries a printer's own web protocol over the cable, so a printer
that speaks it needs no driver, and its scanner comes too (eSCL).

- **ipp-usb** (OpenPrinting's; `recipes/ipp-usb`) is the `usb-printers`
  service. It gives each such printer a port on this computer alone
  (60000 and up; `ss` shows it on every address, but ipp-usb drops what
  doesn't come through 127.0.0.1 or ::1, and the firewall has no opening)
  and announces it there through Avahi with *(USB)* after its name; CUPS
  and sane-airscan then find and use it as they do a network one, so the
  Printers page, Scan and Windows programs needed no change but the words
  *Connected by USB*.
- **It runs only while such a printer is plugged in**:
  `90-transom-ipp-usb.rules` knows one by its USB interfaces (the
  standard's, printer class and protocol 4, or HP's earlier own) and keeps
  a link to it in `/dev/ipp-usb`, which is the service's `needs`. ipp-usb
  ends when the last one is unplugged, and transom-init has the service
  wait for the next (`system-ini.md`, `needs`).
- **Test**: `usb-printer`, with OpenPrinting's simulator standing in for a
  Kyocera M2040dn and an HP M426fdn (their real answers), plugged into the
  VM over USB/IP (`tests/usb-printer/build.sh`).

At the console:

| Command | What it does |
|---|---|
| `transom printers` | The printers, found and added: state, default, address |
| `lp -d PRINTER FILE` | Prints a file (PDF, text, pictures) |
| `lpstat -o` | The print jobs waiting |
| `cancel JOB` | Cancels one of yours |
| `transom admin printer add NAME ADDRESS [--default]` | Keeps a printer (asks for an administrator) |
| `transom admin printer remove\|default\|pause\|resume NAME` | The page's other actions |
| `transom admin printer cancel JOB` | Cancels anyone's job |

**Quirks and limits**

- **A found printer's state shows once it is added or printed to.** Until
  then it is *Found on the network*: CUPS keeps no queue for it (it makes
  one while a document is printing, and drops it a minute later).
- **Adding a printer asks it what it can do**, so it must be switched on
  and reachable; this takes a few seconds, and gives up after 90.
- **A found printer is kept by its network name** (an address such as
  `dnssd://Canon%20TS9500%20series._ipp._tcp.local/`), so it keeps working
  when the router gives it another IP address. Removing it makes it a
  found printer again while it is on the network.
- **The default printer is the computer's**, for everyone, not each
  person's as on Windows. A program's print dialogue can still choose
  another; `lpoptions -d PRINTER` sets a personal default, which Settings
  doesn't show.
- **Other people's documents** show in a queue as "unknown", with their
  titles withheld (CUPS keeps them private); cancelling one asks for an
  administrator.
- **Print to PDF is always there**: it can't be removed (Settings has no
  *Remove* for it, and `transom admin printer remove` refuses); it can be
  paused and made the default. If it was removed by hand (`lpadmin` in
  `transom admin shell`), it is back at the next start.
- **A plain text file printed straight to Print to PDF** (`lp file.txt`)
  gives a PDF whose text can't be searched or copied: CUPS's own
  converter for text (cups-filters' texttopdf) embeds its font without a
  character map. Programs that print (Notepad, browsers, office programs)
  send their own PDF or PostScript, and their text stays text.
- **Print to PDF needs someone signed in to the desktop**: a document
  printed by an account with no desktop session (from SSH, say) is
  cancelled ("isn't signed in to the desktop, so nothing was saved"), as is
  one nobody answers within 10 minutes. The Save window waits that long;
  the document waits in the queue meanwhile.
- **Print to PDF from a program that talks to CUPS over the network**
  (`localhost:631`) instead of its socket can't print to it: it would be
  asked for a password, and there is none to give. Programs use the socket
  (CUPS's library does, Windows programs' too).
- **A cancelled or printed document is gone from CUPS at once** (no
  reprinting a finished job from the queue), for every printer.
- **Printers that need a driver aren't supported**: no printer drivers
  are included (Gutenprint, HPLIP and the makers' own). Most such
  printers from after about 2010 also speak IPP Everywhere over the
  network; over USB, a printer needs IPP over USB (below), which
  AirPrint printers mostly have.
- **Printers on this computer aren't shared** with other computers.
- **Print jobs waiting when the computer is switched off are lost**: the
  queue is kept in memory. A paused printer's documents go with them.
- **The default paper size is A4.** A printer that says its own default
  uses that.
- **No "Manage Printing" in the start menu** (until the eleventh update
  CUPS's own entry was there, opening a web interface Transom doesn't run;
  it did nothing). The image build refuses any start menu entry whose
  program isn't there, or that opens CUPS's web interface or runs Wine
  outside a bottle.

## Scanning

**Scan** (in the start menu; `transom-scan`) scans from any scanner SANE
reaches: network scanners (nearly every scanner and all-in-one printer
with a network connection made since about 2013, which speak eSCL, Apple's
AirScan, or Microsoft's WSD) and USB scanners with a SANE driver. Choose:

- the **scanner** (*Look again* if it was switched on after Scan opened);
- the **source**: the *Glass*, or the *Document feeder* (*both sides*
  where the scanner can);
- the **paper size**: A4, Letter, Legal, Foolscap (8 x 13 in), A5 or
  *the scanner's largest*, those the source takes (a feeder that takes
  Legal-long pages offers Legal; a glass of A4 doesn't). It is what is
  scanned, and so the size of a PDF's pages; the one chosen is kept for
  next time (`~/Settings/scan.ini`), A4 at first (Letter in the United
  States, Canada and Mexico, by the region);
- **colour** or **greyscale**, and the **resolution** (100, 150, 200, 300
  or 600 dpi, those the scanner has; 300 at first). These are asked of the
  scanner again when the source changes, because a source can offer other
  resolutions than the other (the Canon TS9500 series' feeder stops at 600
  dpi, its glass at 1200): a choice the new source has stays, one it
  hasn't goes back to 300 dpi (or the nearest above);
- **Preview** (from the glass), then **Scan**;
- **Save as** a PDF (the feeder's pages all in one PDF), a JPEG or a PNG
  picture, in your **Documents** (PDFs) or **Pictures** (pictures)
  folder, named "Scan 2026-12-01 1430" at first (with " (2)" if that is
  taken). *Open* and *Show in folder* follow.

Network scanners are found the way printers are, through the `discovery`
service: eSCL scanners announce themselves over mDNS, and WSD ones answer
a WS-Discovery question (the firewall lets those answers in from the home
network while discovery is on: udp from port 3702, `transom firewall`).
The SANE backend for them is sane-airscan. At the console, `scanimage -L`
lists the scanners and `scanimage` scans; `airscan-discover` lists the
network scanners' addresses.

A scanner that isn't found by itself (on another network) can be added by
an administrator in a file in `/config/sane/airscan.d/` (from `transom
admin shell`), for example `office.conf`:

```
[devices]
"Office scanner" = http://192.168.1.20/eSCL, eSCL
```

USB scanners with a SANE driver work as they did (the person at the
computer may use them, as with webcams). So do all-in-one printers that
speak IPP over USB (Printing, above): they show as eSCL scanners.

**Windows scanning programs** reach the same scanners through Wine's
TWAIN bridge (sane.ds): each scanner is a TWAIN source, listed by its SANE
name (a network scanner's maker shows as "eSCL" or "WSD"). In a bottle, USB
scanners are always there (as printers are), and network scanners when the
program may use the network (its `network` permission, `bottles.md`):
the bottle gets a copy of the system's D-Bus that carries only Avahi, for
finding them.

**Quirks and limits**

- **A maker's own scanning program can't use its scanner**, for example
  Canon's IJ Scan Utility for a Canon inkjet with AirPrint and eSCL: it
  needs the maker's Windows scanner driver (WIA or TWAIN), and Windows
  scanner drivers can't run in Wine. Use Scan, or choose the scanner's
  TWAIN source (Wine's) in the Windows program instead.
- **Scanners without a SANE driver don't work**, even with a Windows
  driver. The SANE project's list (sane-project.org, Supported devices)
  says which USB scanners work; network scanners need eSCL or WSD.
- **Previews are from the glass only**: a preview from the feeder would
  feed a page. The feeder scans every page in it; an empty feeder says so.
- **The area scanned is the paper size**, from the glass's top-left corner
  (where the page goes), or centred across the feeder (whose guides centre
  the pages); there is no area to drag out, and a scanner that doesn't say
  how large its area is offers only its largest. A preview shows the whole
  glass. There are no brightness or contrast settings and no text
  recognition: a PDF's pages are pictures (JPEG), not searchable text.
- **Several pages saved as JPEG or PNG** become one file per page
  ("... - page 2").
- **Finding scanners takes about five seconds** each time (network
  scanners answer in that time); one switched on later is found at *Look
  again*.
- **With discovery off** (`[startup] discovery = no`), network scanners
  aren't found, except those added by hand.
- **TWAIN in Windows programs** uses Wine's own scanning dialogue (the
  scanner's options as SANE names them), not the maker's.
- **When a scan fails**, Scan says what scanimage said; the session's log
  (`desktop.log` in the runtime folder, `$XDG_RUNTIME_DIR`) has every
  scanimage command Scan ran ("transom-scan: /usr/bin/scanimage ...") and,
  for a failing one, its exit status and messages, for working out why
  afterwards. A network scanner not found yet when scanimage opens it
  ("open of device ... failed: Invalid argument", scanimage's own search
  still going) is asked once more, logged as "again:".
- **"Invalid argument" on the first switch to the feeder** (the
  maintainer's Canon, R11, 2026-12-02; it worked the second time) isn't
  explained for certain: Scan now reads the feeder's own choices and
  retries a scanner not found yet, the two likely causes, and logs the
  commands, so a repeat can be read.
