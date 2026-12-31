# Testing on real hardware (roadmap step 15)

How Transom is tried on real PCs: the hardware test disc, the hardware
report, and the checklist each test laptop has to pass. The laptops
themselves are described in `roadmap.md` (*Real-hardware test machines*);
how to write the disc to a USB stick and start from it is in
`install-guide.md`.

## The hardware report

`transom hardware-report` writes down what the computer is made of and how
Transom gets on with it. This report is for everyone, not only for testing.

- **What it covers:** the computer and its firmware; the processor and its
  security mitigations; every PCI and USB device with the driver it uses
  (or none, with the kernel modules that would claim it); firmware files;
  screens and what draws the desktop; sound cards and their codecs;
  network and radio switches; Bluetooth; input devices; webcams; battery
  and backlight; temperatures and fans; disks and their health record
  (S.M.A.R.T., through `smartctl`: reallocated, pending and uncorrectable
  sectors, hours, temperature, with a warning when a disk reports damaged
  sectors); the kernel's errors and warnings; Transom's own warnings.
- **Where it goes:** to the screen and to a file. The default file is
  `hardware-report-HOST-DATE.txt` in your home folder; a file name given
  after the command is used instead.
- **It asks for an administrator** (from the tenth update): disk health,
  the kernel's messages, missing firmware, file system types and power
  readings need root. On the desktop the secure prompt asks; on the live
  disc, Enter approves. The report is made as root and handed back, and
  saved as you (nothing is written in your folders as root). Refused or
  cancelled, or with `--as-me`, it is made as you, without those parts,
  and says so. Until the tenth update it only ran as you (or as root from
  `transom admin shell`).
- **Devices that need no driver are marked normal** (tenth update): host
  bridges (the memory-error driver takes only machines with ECC memory),
  LPC and ISA bridges, power management controllers and Intel's system
  peripherals that nothing uses. The rest are marked *MISSING*.
- **`--measure`** adds start-up times and a minute of idle measurement:
  - what share of the processor is busy, and the busiest processes;
  - interrupts and context switches a second;
  - memory in use;
  - the processor's power draw (Intel RAPL);
  - on battery, the whole computer's draw.

  It waits until two minutes after start, so start-up work doesn't count.
  Leave the computer alone while it measures.

Quirks and limits:

- **Firmware time** before the kernel is only known on UEFI PCs that report
  it (the ACPI FPDT table). BIOS PCs give no figure.
- **Power from the battery** is only measured while the charger is
  unplugged. Some batteries report only current and voltage, and then the
  report leaves the figure out.
- **No GPU power** figures. RAPL covers the processor package (and an
  integrated GPU in it), not a separate graphics card.
- **Disk health needs the disk's own record.** USB enclosures and adapters
  often don't pass S.M.A.R.T. on, and then the report says so; the drive
  database that names the attributes is the one in the system image.

## The hardware test disc

The hardware test disc is the live disc plus one package, `transom-hwtest`.
It exists so that the developer can do the testing over the home network,
with the maintainer's hands needed only for what must be touched: plugging
things in, closing the lid, listening to the speakers.

- **Building it:** `tools/tb image hwtest` makes `out/transom-hwtest.iso`.
  The developer's public SSH key must be at `/work/hwtest/ssh.pub`
  in the build area; it is never in the repository.
- **SSH is on from the start**, with keys only (`[remote] ssh_passwords =
  no`). The live account has no password, so it can't sign in over SSH.
- **The developer's key signs in as root**, and only that key (sshd's
  `PermitRootLogin prohibit-password` with a key file in the read-only
  system image). Every other Transom image keeps `PermitRootLogin no`, and
  root's account stays locked.
- **The host name is `transom-hwtest`**. Its address on the home network is
  `transom-hwtest.local` (mDNS), or the address `transom network` shows on
  the laptop itself.
- **It says so**: the console's start-up summary shows *HARDWARE TEST
  IMAGE*, and so does the report.

Connecting from the developer's PC:

```sh
tools/hwtest-ssh                                  # a shell as root on the test PC
tools/hwtest-ssh transom hardware-report --measure
tools/hwtest-ssh 192.168.1.23 lspci -nnk          # a known address
```

`tools/hwtest-ssh` asks Windows for `transom-hwtest.local` (WSL itself
doesn't resolve mDNS names), then looks through the PC's /24 network for
SSH servers that take the key, and remembers the address it found.

Quirks and limits:

- **The laptop's SSH identity (host key) is new at every start**, because
  the live disc keeps nothing. `tools/hwtest-ssh` therefore doesn't check
  or remember it: on the home network that is accepted, but it means the
  connection can't tell the test PC from an impostor at its address.
- **Anyone with the private key is root** on a laptop running this disc.
  The key stays on the developer's PC (`~/.ssh/transom_hwtest`; a copy for
  the automated test is in `/work/secrets`, readable by root only). The
  laptop's firewall lets SSH in only while the disc runs.
- **Installing from the test disc keeps it a test system.** The installed
  system is the disc's system image, so SSH and the key come along, but the
  host name is whatever the installer was told. To end that, install from
  a normal disc, or update to a normal image.
- **Not for anything but test machines.** It is never part of a release
  (`image/live.ini` doesn't include it).
- Test: `hwtest-ssh` (the key signs in as root, runs the report and an
  administrator action without a prompt; the live account can't sign in).

## Checklist

Step 15 is done when each laptop has a result for every line: works,
fails (with the fix or the reason), or doesn't apply. Results go in
`roadmap.md` under the laptop.

- *Remote*: the developer checks it over SSH.
- *Owner*: it needs hands or ears at the laptop.

### Starting

| Check | How | Who |
|---|---|---|
| Live USB starts (BIOS) | the stick in the boot menu (HP: Esc, F9; Acer and Dell: F12) | owner |
| Live USB starts (UEFI, Secure Boot) | Acer only: Boot Mode UEFI, enrol Transom's key in MokManager | owner |
| Blu-ray drive starts the disc | the ISO burnt to a DVD | owner |
| Basic graphics entry starts the desktop | the boot menu's second entry | owner |
| Installed system starts (BIOS; and UEFI on the Acer) | install, remove the stick, restart | owner, then remote |
| Hibernate and resume, sleep and resume | `transom hibernate`, `transom sleep`, the lid | owner |
| Start-up time against Windows | `transom hardware-report --measure`; a stopwatch for the firmware part | both |

### Hardware

| Check | How | Who |
|---|---|---|
| Every PCI device has a driver | report: *PCI devices with no driver* | remote |
| No firmware missing | report: *Firmware*, kernel messages | remote |
| Desktop drawn by the GPU, not software | `transom gpus` (dv6: AMD REDWOOD; Acer: Intel HD 4600) | remote |
| Native panel resolution, brightness keys | `transom displays`; the Fn keys | both |
| External screen (VGA, HDMI) | plug one in | owner |
| NVIDIA discrete GPU (Acer) | `transom gpus`, `transom run-on discrete` | remote |
| Speakers, headphones (switching), microphone | play a sound; plug headphones in | owner |
| HDMI sound | a TV or monitor with speakers | owner |
| Wired network | report: *Network* | remote |
| Wi-Fi: finds and joins the home network | the network icon | owner |
| Bluetooth: pairs a device | a headset or controller | owner |
| Keyboard, Fn keys, touchpad (tap, two-finger scroll) | try them | owner |
| Webcam | the camera app | owner |
| Battery level, charger in and out | `transom power` | remote |
| Fan and temperatures at idle and under load | report: *Temperatures and fans* | remote |
| Disk health | report: *Disk health (S.M.A.R.T.)* | remote |
| Clock set by network time | report: *Transom* (`network time: in step`, no `clock: WARNING`) | remote |
| Card reader, USB ports | a card, a stick in each port | owner |

### Using it

| Check | How | Who |
|---|---|---|
| Idle memory, processor and power against Windows | `--measure` on Transom; Task Manager and a power meter on Windows | both |
| Target games: start, frame rate | the compatibility list (`compatibility.md`) | both |
| Browser, video playback | Jalousie, a video site | owner |

Quirks and limits:

- **The dv6 can't test UEFI or Secure Boot.** It has a legacy BIOS only.
- **The Acer's Windows starts the BIOS way.** Switching its firmware to UEFI
  for the UEFI tests stops Windows starting until it is switched back
  (`roadmap.md`, *Midrange: Acer Aspire VN7-791*).

## The NVIDIA driver (R12)

NVIDIA's driver (580 branch, in the non-free firmware pack; `hardware.md`,
*The NVIDIA driver*) was built and tested in VMs only, which have no NVIDIA
card: the VMs prove that it builds, is signed, is chosen by the right rules
and falls back, but not that it drives a card. These checks are for the
first real machines: a desktop with an RTX 4060 (Ada AD107, 10DE:2882,
UEFI with Secure Boot: the open kernel modules), a desktop with an RTX
2070 (Turing TU106, 10DE:1F02, subsystem 1458:4011, in an AMD FX-8150 PC
with a legacy BIOS only: the open kernel modules, no Secure Boot), and the
Acer VN7's GTX 850M (Maxwell GM107, 10DE:1391, Optimus: the proprietary
modules, the only pre-Turing card).

Before starting, on each machine: write the live disc to a USB stick from
the build under test, have a second computer to SSH in from if the screen
stays dark (the hardware test disc, above), and note the card and its PCI
ID (`lspci -nn | grep -i nvidia`). Every result goes in `roadmap.md` under
the machine, with `transom gpus`, `nvidia-smi` and `transom log gpu-driver`
copied in, and the hardware report (`transom hardware-report`) kept.

If the desktop doesn't appear within a minute: Ctrl+Alt+F2 for a text
sign-in (or SSH in), `transom log gpu-driver`, `transom gpus`,
`/run/user/*/desktop.log` and `dmesg | grep -i -E 'nvidia|nvrm|drm'` say
why; the boot menu's *basic graphics* entry, or `transom.nvidia=off` added
to the boot entry, starts without the driver.

### Every machine

| Check | How | Expected |
|---|---|---|
| The driver is chosen and loaded | `transom gpus`; `transom log gpu-select`; `transom log gpu-driver` | *NVIDIA driver 580.196.11 in use (open kernel modules)* on the RTX 4060 and the RTX 2070, *(proprietary kernel modules)* on the GTX 850M; no *left out* lines |
| The kernel took the signed modules | `dmesg \| grep -i -E 'nvidia.*(verification\|signature\|taint)'`; `cat /sys/module/nvidia/taint` | no *module verification failed* for nvidia; the proprietary modules taint the kernel (P, O) as NVIDIA's always do |
| The card is NVIDIA's | `nvidia-smi` | the card, the driver version 580.196.11, its temperature and memory |
| The desktop draws on it | `transom gpus`, last line | *The desktop is drawn by: NVIDIA GeForce ...* (the desktop machines; on the VN7 it is the Intel GPU) |
| The console (text) on it | Ctrl+Alt+F2 | text at the screen's own resolution (nvidia-drm's console, fbdev=1) |
| Secure Boot (the RTX 4060 desktop and the VN7 in UEFI mode) | UEFI with Secure Boot on, Transom's key enrolled (MokManager); `transom secureboot`; then `transom gpus` | Secure Boot on, and the driver loads as above |
| XWayland programs (Windows games through Wine) draw on it | a Windows program in a bottle: `transom-bottle run ... ` with DXVK's HUD (`DXVK_HUD=devinfo`) | the HUD names the NVIDIA card |
| Vulkan | `vkcube` from a Flatpak (`org.freedesktop.Platform` has none; Steam's or a Vulkan test app) or DXVK's HUD | renders on NVIDIA |
| OpenGL | a Windows program using OpenGL (WineD3D), or `glxinfo -B` from a Flatpak | *OpenGL renderer: NVIDIA ...* |
| A DirectX 11 game (DXVK) | a target title (`compatibility.md`), Game Mode on | starts, frame rate noted against Windows |
| A DirectX 12 game (VKD3D-Proton) | a DirectX 12 title | starts; on the RTX 4060 also with ray tracing on (needs libnvidia-rtcore, in the pack) |
| Flatpak apps get NVIDIA's userspace | `flatpak list --runtime \| grep GL.nvidia` after installing an app | `org.freedesktop.Platform.GL.nvidia-580-196-11` downloaded by Flatpak to match the driver |
| Screen sharing (dmabuf) | share a window in Jalousie on meet.jit.si; another computer watches | the picture arrives, no garbage or black frames; `desktop.log` shows no capture errors |
| Screenshots | Print Screen, Windows+Shift+S | the right picture, the right colours |
| Sleep and wake | `transom sleep` (and the lid on the VN7); wake | the desktop comes back with its windows intact (video memory kept: `transom log power` shows no NVIDIA error), a game left running too |
| Hibernate and resume (installed system with swap) | `transom hibernate` | as above |
| Fallback | add `transom.nvidia.test=desktop-fails` to the boot entry once | the desktop starts on nouveau with the notice; `transom admin nvidia retry` isn't needed on the live disc (nothing is kept) |
| Forced off | `transom admin config set graphics nvidia off`, restart (installed) or `transom.nvidia=off` (live) | nouveau; `transom gpus` says why |

### The RTX 4060 desktop

| Check | How | Expected |
|---|---|---|
| 2560×1440 at 144 Hz over HDMI | Settings > Display: the mode list; choose 144 Hz | the mode is offered and kept; `transom displays` shows 143.9x/144 Hz; motion smooth (a moving window, testufo.com in Jalousie) |
| HDMI sound | the monitor's speakers in quick settings' sound list; play a sound | sound from the monitor (snd-hda-intel on the card's audio function 10DE:22BE); `transom hardware-report`, *Sound* |
| VRR | a game in full screen on a VRR (G-Sync Compatible) monitor | the monitor's OSD shows VRR active (it may be off: Transom's compositor sets VRR where the driver offers it) |
| Video decode | a Flatpak player (mpv, VLC) with hardware decoding (`--hwdec=nvdec`) | decodes on the card (`nvidia-smi` shows the decoder busy); Jalousie decodes in software (no VA-API in Transom yet): note the processor load at 1440p |
| A long game session | an hour of a target game | no driver errors in `dmesg`, no compositor restarts (`desktop.old.log`) |
| Idle power | `transom hardware-report --measure`; `nvidia-smi -q -d POWER` | the card idles in P8 at a few watts |

### The RTX 2070 desktop (legacy BIOS)

| Check | How | Expected |
|---|---|---|
| Starts the BIOS way | the live USB from the BIOS boot menu | GRUB's menu, then Transom; the text console before the driver loads is the VGA text screen, then nvidia-drm's console |
| Module loading without Secure Boot | `transom secureboot` (*not available: BIOS*); `transom gpus`; `dmesg \| grep -i -E 'nvidia.*(signature\|verification)'` | the open modules load; their signature is still checked against Transom's key (no *verification failed* line), though nothing enforces it |
| GSP firmware (Turing) | `dmesg \| grep -i gsp`; `ls /usr/lib/nonfree/firmware/nvidia/580.196.11/` | gsp_tu10x.bin loaded, no firmware error |
| 2560×1440 at 144 Hz over HDMI | Settings > Display; `transom displays` | the mode offered and kept at 144 Hz (HDMI 2.0 carries 1440p144 with 8-bit colour) |
| HDMI sound | the monitor in quick settings' sound list; play a sound | sound from the monitor through the card's audio function (10DE:10F9, snd-hda-intel) |
| The card's USB 3.1 controller (10DE:1ADA) | `lspci -k -s 01:00.2`; plug a stick into the card's USB-C port if it has one | xhci_hcd drives it, with either driver for the GPU; a stick works |
| The card's USB-C controller (10DE:1ADB) | `lspci -k -s 01:00.3`; `dmesg \| grep -i -E 'ucsi\|i2c-nvidia\|ccg'` | the kernel's own i2c-nvidia-gpu and ucsi_ccg take it, whichever GPU driver is loaded (neither nouveau nor NVIDIA's touches it); note any *ucsi_ccg ... failed* or long start-up delay (some Turing cards' controller firmware answers slowly): `transom hardware-report` lists it |
| No runtime D3 on a desktop | `cat /sys/bus/pci/devices/0000:01:00.0/power/control` | `on` (Transom switches idle cards off only on hybrid laptops) |
| nouveau on the same card | boot with `transom.nvidia=off` | nouveau (with its GSP firmware from linux-firmware) lights the 1440p screen; no 3D speed comparison needed, only that the fallback works on this card |
| Fallback | `transom.nvidia.test=desktop-fails` once | the desktop comes back on nouveau with the notice |
| Desktop, a DX11 and a DX12 game, Flatpak video decode, screen sharing, sleep | as for every machine | as above (sleep: S3 on an FX-8150 board; note whether the board wakes at all, with nouveau too) |

### A Maxwell or Pascal desktop card (if one turns up)

| Check | How | Expected |
|---|---|---|
| Proprietary modules | `transom gpus` | *(proprietary kernel modules)*; `cat /sys/module/nvidia/version` 580.196.11 |
| No GSP firmware needed | `dmesg \| grep -i gsp` | nothing (GSP is Turing and newer) |
| Desktop, XWayland, a DX11 game | as above | as above; DX12 is measured, not promised |
| Sleep and wake | as above | as above (the proprietary modules' save of video memory) |

### The Acer VN7 (GTX 850M, Optimus)

| Check | How | Expected |
|---|---|---|
| The desktop stays on Intel | `transom gpus` | desktop on the HD 4600 (i915); the GTX 850M *discrete (run-on discrete)*, driver nvidia |
| PRIME render offload | `transom run-on discrete vkcube` (or a game's app.ini `gpu = discrete`); the start menu's *Open on the discrete GPU* | renders on the GTX 850M (DXVK HUD); frames shown through the Intel GPU |
| Idle power | `--measure` with the driver loaded, and with `[graphics] nvidia = off` | Maxwell can't be switched off at idle (no runtime D3 before Turing): the difference is the cost of the driver, noted for the manual |
| Battery life | an hour of light use, each way | noted |
