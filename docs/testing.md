# Testing

## Automated: QEMU tests

`tools/tb test tests/vm` boots every test in `tests/vm/*.ini` in QEMU, inside
the test container (`transom-test`: the build container plus what only
tests need, `build/Dockerfile.test`; `tools/tb container` makes both). It
is kept apart because a recipe build sees everything in its container:
Samba's build linked libbsd once Arch's Samba (for the test domain
controller) was in the build container (R13). KVM is passed through from WSL2, so VMs run at close to
native speed. Each test prints PASS or FAIL. Results go to
`~/transom-work/tests/<test>/`:

| File | Contents |
|---|---|
| `serial.log` | everything the VM wrote to its serial console |
| `*.png` | screenshots taken by `screenshot` steps |
| `failed.png` | the screen when a step failed |
| `qemu.log` | QEMU's own messages |
| `qemu-args.txt` | the exact QEMU command line, for running the VM by hand |

Disk images are never changed by a test: each run writes to a throwaway
overlay. The overlay doesn't wait for the host's disk when the guest
flushes (QEMU's `cache=unsafe`), since it is deleted afterwards.

Data on a test disk that the host hasn't read recently comes from WSL's
virtual disk, which on the maintainer's PC reads at about 27 MB/s; a VM reading
in small pieces gets a fraction of that. Tests that copy gigabytes raise the
guest's read-ahead first (`/sys/block/vda/queue/read_ahead_kb`, from the
administrator shell). Even so, an 8 GB copy took 14 to 30 minutes, and once it
stopped partway without a message; the cause isn't found (it didn't happen
on the next run).

Reading the live disc's own files is slow too, even with the ISO in the
host's cache: the guest's kernel does the decompression (lz4) and the
dm-verity checks under nested virtualisation (WSL2 runs on Hyper-V), and
nearly all the time goes there. Reading Jalousie's 277 MB engine library
took 28 s with the PC otherwise quiet, and over five minutes while another
heavy job ran, with the kernel warning `BUG: soft lockup - CPU#1 stuck for
21s` (which `fail_on` catches; most likely the host not running the VM's
CPU, as it didn't recur once the PC was quiet). Desktop start-up varies the
same way, from 30 s to four minutes after boot. When tests time out at
random, check what else the PC is running before looking for a bug.

The emulated CPU is `qemu64` unless a test says otherwise. That is close to
the x86-64 v1 baseline, so a build that needs newer CPU instructions fails
here instead of on someone's old PC.

### Test format

```ini
[vm]
firmware = bios          ; bios | uefi | uefi-secureboot
memory = 1G
cpus = 2
cpu = qemu64             ; or host
cdrom = ${work}/out/transom.iso
disk = ${work}/out/disk.img         ; optional; tests write to an overlay (blank:16G: a new empty disk, kept in the test's folder)
disk_bus = virtio        ; virtio | sata (q35's AHCI, as VirtualBox)
usb = ${work}/out/transom-live.iso  ; optional: an image written to a USB stick, started first
usb_controller = xhci    ; xhci (USB 3) | ehci (USB 2 only, as the HP dv6)
kernel = ...             ; optional direct boot, with initrd = and append =
display = std            ; none | std | virtio | virtio2 (virtio with two outputs) | virtio-gl
network = none           ; none | user
forward = tcp:2222:22    ; with network = user: host port 2222 reaches guest port 22
nic_model = virtio-net-pci   ; with network = user: or e1000 (VirtualBox's card)
timeout = 60s            ; for each expect / poweroff step
fail_on = Kernel panic, BUG:, Oops:   ; serial text that fails the test at once
qemu_args = ...          ; anything extra for QEMU

[steps]
1 = expect Welcome to Transom    ; wait for text on the serial console
2 = send root\n                  ; write to the serial console (\n \r \t \e)
3 = type hello\n                 ; type on the emulated keyboard (US layout)
4 = key ctrl-alt-delete          ; press a key combination (QEMU key names)
5 = screenshot desktop           ; save desktop.png (screenshot NAME 1: virtio2's second output)
6 = wait 2s
7 = poweroff                      ; the VM must switch itself off in time
8 = run ssh -p 2222 robin@127.0.0.1 true   ; a command on the test host must succeed
9 = run_fails ...                 ; ... or must fail (output in host.log); ${out} is the result folder
15 = qmp system_powerdown         ; a QMP command, with JSON arguments after it if any (${out} and ${work} expand in them)
10 = pixel 400 300 #e04020        ; wait until that screen pixel has this colour
10 = pixel 400 300 !#e04020       ; ... until it has any other colour
11 = move 640 400                 ; move the pointer to a screen pixel
12 = click 640 400                ; also rclick (right button), mclick (middle), dclick (double)
13 = drag 100 100 600 300         ; press at the first point, release at the second (drag X1 Y1 X2 Y2 STEPS: in that many moves, 10 by default)
14 = scroll 640 400 3              ; wheel notches (negative is up)
```

With a screen (`display` other than `none`), the VM gets a virtio tablet,
so the pointer steps reach exact positions.

**Two screens.** virtio2's second output stays disconnected without a
QEMU window (the tests have none), so a test with two screens adds a
second display device: `qemu_args = -device bochs-display,id=video1`
(`hw-displays`, `display-main`, `screencast-screens`). The `pixel` and
`screenshot` steps see the first (virtio's, which Transom makes the main
screen); the second is read with `qmp screendump {"filename":
"${out}/NAME.ppm", "format": "ppm", "device": "video1"}` (or `"png"` for a
picture to look at) and checked with `run python3
${src}/tests/vm/ppm-pixel.py ${out}/NAME.ppm X Y #rrggbb` (`!#rrggbb` for
any other colour). (`screenshot NAME 1` reads virtio's second output, so
it shows QEMU's "Display output is not active".) Both devices' screens
are called `Virtual-N`, and which is which isn't fixed: tests find the
second screen as the one `transom-displays.ini` marks `main = no`.

(As in all Transom INI files, real comments go on their own lines.)

### Current tests

| Test | Checks |
|---|---|
| `smoke-bios`, `smoke-uefi` | The test runner itself: a hybrid ISO built by `make-smoke-iso.sh` from Arch's stock kernel and busybox boots under SeaBIOS and OVMF. |
| `live-bios`, `live-uefi` | The live ISO boots under each firmware. The root is `/dev/transom-system` (dm-verity), EROFS and read-only. A command typed on the console runs, and `poweroff` switches the VM off. |
| `live-usb-bios`, `live-usb-uefi` | The live ISO written raw to a USB stick starts: on a BIOS PC with USB 2 only (EHCI, as the HP dv6), and on a UEFI PC with USB 3 and Secure Boot on (Transom's key enrolled); transom-boot finds the stick. |
| `live-basic-graphics`, `live-basic-graphics-uefi` | The boot menu's *basic graphics* entry: `nomodeset`, the desktop drawn on the firmware's screen (simpledrm) under BIOS (GRUB sets a VESA mode) and UEFI. |
| `boot-crash`, `init-crash` | A crash in transom-boot (the initramfs) or transom-init, asked for with `transom.crashtest=boot` or `=init` on the kernel command line (the second through GRUB's entry editor): the message reaches the console through the kernel's log and the system stops with it on screen; the kernel doesn't panic. |
| `boot-memtest-bios`, `boot-memtest-uefi` | The boot menu's *Memory test (memtest86+)* starts memtest86+, on a BIOS PC and on a UEFI one with Secure Boot on (its signature checked). |
| `install-memtest` | An installed system's boot menu has the memory test (the slot's `menu.cfg`), and it starts memtest86+ from the slot (BIOS). |
| `quill-page-keys` | In a Quill window with a document control: a click in the page gives it the keyboard (typing goes in); a click in a text box takes it back; Enter with the pointer resting on the page presses the default button. |
| `display-modes` | Each screen's modes are published; a mode in displays.ini applies at once; one chosen on the Display page is put back after 15 seconds unless kept. |
| `display-main` | With two screens, naming the other one main moves the taskbar there at once. |
| `role-qsp` | Quill Server Pages: the ready-made blog works from another computer (setup, a post, a comment); quill-pages runs as `web`; sources, includes and App_Data aren't served; a page reaching outside its site and one running past `page_seconds` are stopped. |
| `drives-live-internal` | Under the live disc, a FAT volume on an internal (virtio) disk is mounted read-only: readable, writing refused, `transom drives` says so. (`drives` has the same volume as a USB stick, writable.) |
| `desktop-flyout-close` | Quick settings and the start menu close on a click on the bare desktop (the wallpaper is the shell's own surface, so the compositor doesn't see that click as outside the shell). |
| `desktop-log-cap` | The session's log kept small: `desktop.log` (in memory) padded past 4 MB is moved to `desktop.old.log` within five minutes and starts again with a line saying so; lines written after it come at its new end (no zeros where the old text was), and the compositor keeps running. |
| `settings-updates` | Settings' Updates page on an installed system (the installer's screens, then signed in at the desktop), with updates from the test updates disk and only noted: it says what runs and where updates come from, with Transom's own address beside it; Look for updates now finds the newer update; Install it now asks on the secure prompt and puts it in slot B, tried at the next restart. |
| `desktop-busy-pointer` | After Run starts a program that opens no window, the pointer is the busy one, and the arrow again 7 seconds later. |
| `desktop-titlebar` | Notepad dragged by its title bar and closed with its X while the compositor stays the same process (a press on a title bar panicked the compositor, ending every program); a program killed with SIGSEGV leaves the compositor and the shell running. |
| `desktop-screen-return` | R12 patch, bug 3: the VM's only screen going away and coming back, as an HDMI monitor does waking from standby. QEMU can't unplug its only display, so the kernel is told the connector is off and then to look again (an administrator writes `off`, then `detect`, to `/sys/class/drm/card*-Virtual-1/status`), which the compositor sees as an unplug and a replug, as it would a real monitor's. Back after 2 s (inside the compositor's 5 s grace): the same screen is kept, and the taskbar's start button and the wallpaper's glow are there (pixels). Back after 9 s: the screen was removed, the taskbar and wallpaper waited and went on the new screen (pixels again). The compositor's log says so for each; the shell never had to make them again (so there was never a second taskbar). Not covered: a real monitor's EDID and a connector coming back on another CRTC, which the VM's one virtual connector can't show. |
| `desktop-looks` | Changing `desktop.ini` as quick settings and File Explorer do: the Mint scheme and the clear taskbar show at once, then a picture (a small blue PNG) fills the screen as the background. |
| `settings-personal` | Settings' Personalise page (`transom-settings personalise`): clicking the Mint swatch writes the scheme and its accent to the person's `desktop.ini` at once, and the wallpaper's glow turns green. |
| `explorer-open` | File Explorer opens a folder on a double-click with the mouse (each click used to replace the whole list, so the second click of a double-click reached a new row). |
| `explorer-copy` | A copy has its own window and goes on after File Explorer's window is closed (Alt+F4): a folder of 200 files and a FIFO is copied beside itself, the FIFO holding it up until the test writes to it; then every file is there and the program has ended with its last window. While it runs, `transom power` says idle sleep is held off, and afterwards that it isn't. |
| `explorer-copy-problems` | A copy that ends with problems (40 unreadable files): its window lists them with OK in view, and closing it (Alt+F4, as the title bar's X) closes it, so the program ends with it. |
| `explorer-drag` | Dragging in File Explorer: a file onto a folder moves it (same drive), Ctrl+drag copies it (with the label beside the pointer mid-drag), a drag onto the USB stick in the navigation pane copies it, and one onto the Recycle Bin deletes it to the bin. The navigation pane's right-click menu opens a folder in a new window. |
| `drives-windows` | A Windows laptop's disks (a GPT disk: EFI, Microsoft reserved, a volume locked by BitLocker, the recovery partition, a maker's tool partition marked no-drive-letter, a data partition; an MBR disk: System Reserved, a 0x27 recovery partition, a data partition): only the two data partitions and the locked volume get letters; the locked one is listed as locked, `transom mount` on it says it is locked (and how to unlock it), and the log says so. |
| `drives-bitlocker` | BitLocker drives (R12): one of cryptsetup's BitLocker test volumes (`test-bitlocker.img`; its data was left out when packed, so the test first writes an NTFS volume holding hello.txt through it, unlocked by hand) is listed as locked; a wrong password (`transom unlock D`) is refused and it stays locked; File Explorer's This PC, opened, asks for the password and opens it read-only (hello.txt read, writing refused), listed as unlocked; the password is in no process's command line and not in authd's log; `transom eject` locks the internal drive again, and the 48-digit recovery key typed without dashes unlocks it. |
| `explorer-tenth` | File Explorer's tenth-update additions: a drive's Properties sheet with its used-space ring and key; Copy as path (Ctrl+Shift+C) pasted into Notepad as `"C:\Users\live\Documents\Copy test\a b.txt"`; Show folder sizes on the home folder lists the biggest folder first in the tree and draws it as the big tile in the map. |
| `explorer-tree` | The navigation tree follows the folder shown (R12): opened at ~/Documents/t1/t2 it opens Documents and t1; going to Pictures closes them again; Music, opened with its arrow, stays open (checked by the folder icons in the tree's rows). With File Explorer as before R12 it fails at the closing. |
| `explorer-drag-windows` | Wayland drag and drop (R12): two File Explorer windows side by side; a file dragged from one's list to the other's moves; one dragged from a File Explorer window onto `wl-dnd` (a Wayland test program on the test-gfx disk) reaches it as a file:// address and stays where it is; one dragged out of `wl-dnd` onto File Explorer's list goes into its folder, and `wl-dnd` hears it was moved. |
| `taskmgr-graphs` | Task Manager's Performance graphs reach the right edge of their boxes (they were kept square and centred). |
| `diag-focus` | `transom diag focus` names the window with the keyboard (Notepad, then an X11 test window with its X11 id) and XWayland's input focus. |
| `drives-ntfs-dirty` | An NTFS USB drive marked dirty (as a crash during a copy leaves it) is mounted read-only with `needs_check`: its file reads, writing fails, the log says why, and the desktop's notification and File Explorer's status bar say so. Repaired from Transom (`transom admin drive repair`, ntfsck), it is mounted again writable. |
| `explorer-drives` | A USB stick plugged in (QMP device_add) while File Explorer shows This PC appears in the navigation pane and the list without a refresh. |
| `desktop-sleep` | Sleep with the desktop running, twice, through the kernel's freezer test stage (the same VT switch as real sleep): the compositor is the same process afterwards. The VM's DRM driver doesn't show the HP dv6's failure (radeon's page flip after the switch); the dv6 was checked by hand. |
| `hw-report` | `transom hardware-report` as the live user asks for an administrator; approved, the report is made as root (disk health read, nothing left out), saved as the live user; QEMU's host bridge is marked as needing no driver and nothing is *MISSING*; `--as-me` makes it without asking and says what it left out. |
| `hwtest-ssh` | The hardware test disc: it says so; SSH is on with keys only; the developer's key signs in as root, runs `transom hardware-report` (disk health, network time, no wrong-clock warning) and an administrator action without a prompt; the time service looks up its time servers from its sandbox (with internet; noted and skipped without); the live account can't sign in over SSH. |
| `wifi-picker` | Quick settings' Wi-Fi page with simulated radios: the access point is listed as secured, the password is asked in the panel, and the live user joins it. |
| `wifi-enterprise` | Enterprise and hidden Wi-Fi from quick settings (R12), with hostapd on simulated radios (`test-wifi.img`, `tests/vm/make-wifi-disk.sh`): a WPA2-Enterprise network on hostapd's own EAP server is listed as Enterprise; a wrong password doesn't join and saves nothing; a server name to check with the test CA (trusted by nothing) is refused and saves nothing; TTLS with the right password joins (WPA2-Enterprise) and the settings are root's alone in /config/wifi, written by transom-authd without a password at the computer and with no password in its log; a hidden WPA2-Personal network joins by name and is saved as hidden. |
| `settings-wifi` | Settings' Wi-Fi page (R12) with the same access points: a hidden network added by name and password is joined by itself and listed (hidden, connected); Connect automatically off is iwd's AutoConnect no; Forget removes it; an enterprise network (PEAP) added the same way is joined (WPA2-Enterprise). |
| `live-data-disk` | A disk labelled `TRANSOM-DATA` is mounted at `/data`, readable and writable. |
| `live-tampered-boot` | An image whose superblock was changed after hashing is refused before anything in it runs, with a plain message. |
| `live-tampered-read` | An image changed halfway through still starts. Reading the whole verified device fails at the changed block, and the kernel reports `data block ... is corrupted`. |
| `init-basic` | `transom ps` finds no process of unknown origin. `transom startup` shows where each item is set. udevd is restarted after being killed, stops and starts on request, and loads drivers (`virtio_net`); `/dev/disk/by-label` exists. transom-init's log records the kill. |
| `init-config` | `/config/system.ini` on the data disk sets the host name and adds a service. `transom config show`, `startup` and `ps` give its file and line. Its memory limit is applied to its cgroup, and its log is rotated. |
| `auth-live` | Live disc: `live` is signed in at once. No `su`, `sudo` or setuid file exists. Writing `/config` directly fails; `transom admin config set` works after a confirmation. The administrator shell is root and shows in `transom ps`. authd's log records both. |
| `auth-accounts` | Accounts on a data disk: a wrong password refuses sign-in. A standard account's request is refused with its own password and with a wrong administrator password, then approved by the administrator. The password files can't be read. An account is added, and removing yourself is refused. authd's log records each step. The sign-in keyring (Jalousie J7): each account's vault key is made at its first sign-in; a password changed by its owner keeps it (the next sign-in opens it with the new password); one set by an administrator drops it. |
| `net-basic` | DHCP gives an address, route and DNS from QEMU's network. The network services run and are accounted for. Nothing is allowed in but mDNS (printer discovery). `ping` works for an ordinary user. |
| `net-ssh` | SSH switched on by the data disk's settings: the host signs in with a key through a port forward. A remote `transom reboot` is refused without a terminal. A second sshd on port 2200 can't be reached until `[firewall] allow` opens it. |
| `net-wifi` | Two simulated radios (`mac80211_hwsim`) added while iwd runs: one is an access point, the other connects to it with a password. All as the live user. |
| `gfx-basic` | The desktop session the live disc starts on QEMU's standard VGA (Mesa in software, seatd) shows a Wayland window, an X11 window (XWayland) and a Vulkan window (lavapipe, through XWayland) in the right colour (`pixel` steps), and `transom ps` finds nothing unknown. |
| `desktop-basic` | The live disc starts the desktop by itself: taskbar drawn, the Windows key opens the start menu, typing finds Notepad and Enter starts it, it takes the keyboard. Nothing is of unknown origin, and memory in use stays under 400 MB. |
| `desktop-prompt` | The secure prompt can't be drawn over: a program in the desktop session asks for a change while another covers the screen in green on the topmost layer and grabs the keyboard. The prompt shows over it, the keys typed never reach the cover, Enter approves, and authd logs that the desktop's prompt was used. |
| `desktop-signin` | With accounts, the screen shows the graphical sign-in; a wrong password is refused, the right one starts the user's desktop; Windows+L locks it and the password unlocks it; authd logs both. |
| `drives` | A FAT USB stick becomes D:, readable and writable by the user; its letter is kept in /config/drives.ini; `transom eject D` lets it go without a password; authd logs it. |
| `init-badconfig` | A misspelt section in `/config/system.ini` is reported at boot with file and line. Transom starts on its built-in settings, and `transom config check` explains why. |
| `firmware-pack` | Under UEFI, the non-free firmware pack is verified (dm-verity) and used, and `transom firmware` says so. |
| `firmware-open` | The boot menu's *without manufacturer drivers* entry: the pack isn't used, and firmware only the pack has is refused. |
| `nvidia-none` | The NVIDIA driver in the pack on a computer without an NVIDIA card: it is in the pack and the library cache, no card is found, nouveau isn't kept off, no NVIDIA module loads, the EGL and Vulkan files stay out, `transom gpus` says nothing about NVIDIA, the desktop draws as before. |
| `nvidia-signed` | With module signatures enforced (`/sys/module/module/parameters/sig_enforce`), the kernel takes each kind of signed NVIDIA module (it stops only for want of a card: "No such device") and refuses the same module with its signature cut off ("Key was rejected by service"). |
| `nvidia-load-fails`, `nvidia-desktop-fails` | The fallback to nouveau, with the test hook `transom.nvidia.test=` (added in GRUB) making the start see an RTX 4060: when the driver fails to load, and when the desktop fails to start on it (the sign-in program's watch); the desktop then starts, the notice shows, `transom gpus` says why. |
| `hw-sound` | An emulated sound card (Intel HD Audio) plays through PipeWire into a file the test checks for sound; the volume key changes the level; a virtual webcam (vivid) is the live user's. |
| `hw-power` | A battery (the kernel's `test_power`) is reported and a low one notified; the power button puts the VM to sleep (S3) and it wakes, with the time asleep counted; at a critical charge it switches off. UEFI: after S3 under SeaBIOS, QEMU ignores the switch-off. |
| `hw-devices` | A virtual game controller (uinput, as Steam Input makes) is a joystick and the live user's. Bluetooth waits for an adapter, starts when two virtual ones (btvirt, a test service on the data disk) appear, and one finds the other in a scan. |
| `hw-displays` | Two screens (virtio-gpu) and a second GPU: the data disk's `displays.ini` sets the second screen to 150%, `transom displays` and `transom gpus` report them, and `run-on discrete` gives the offload settings. |
| `hw-print` | A driverless network printer (`ippeveprinter`) is found over mDNS and printed to without being added: a text file arrives as a PDF. SANE's test scanner gives a picture. The firewall lets mDNS answers in. |
| `usb-printer` | Printers and scanners connected by USB (IPP over USB): nothing runs until one is plugged in; a simulated Kyocera M2040dn (OpenPrinting's mfp-virtual, over USB/IP; `tests/usb-printer/build.sh` makes it once) is found by itself as *Connected by USB*, prints a text file and scans a page, on a port of this computer alone; unplugged, the service ends and waits, and plugged in again it is back; then an HP M426fdn with HP's own USB interface. |
| `printers` | Settings' Printers page: a driverless printer found on the network (`ippeveprinter`) is added for good from its card (kept in /config/cups), made the default and paused, each on the secure prompt; a test page waits beside another document, which is cancelled from the queue without approval; resumed, the test page reaches the printer (a PDF with a page on it); removed, it is a found printer again; one added by its address (`127.0.0.1:8631`) as the default. |
| `printers-standard` | A standard account (test-accounts disk): CUPS refuses kid's own `lpadmin`; `transom admin printer add` wants an administrator (kid's password is refused, robin's works) and the printer is kept; kid holds and cancels their own job with no administrator, can't cancel someone else's (an administrator can); removing asks for one; authd's log has each request. |
| `scan` | Network scanning: a pretend eSCL scanner on the test host (`tests/files/escl-scanner.py`, glass and a three-page feeder), announced on the VM's mDNS, is listed by `scanimage -L` (sane-airscan); the firewall lets WS-Discovery answers in; the Scan app finds it, previews from the glass (the page's band and block by pixel colour), saves a PDF and a PNG from the glass and a three-page PDF from the feeder (the feeder offering fewer resolutions than the glass: with 200 dpi chosen on the glass, choosing the feeder reads its own choices, logged in `desktop.log`, and the scan asks for 300 dpi, the scanner refusing a resolution its source hasn't), then a scan the scanner refuses on purpose leaves scanimage's failure in `desktop.log`; each checked on the host (`tests/files/scan-check.py`: pages, not blank) and by Ghostscript in the VM; a TWAIN program in a bottle (`twaintest`, through Wine's sane.ds and the bottle's Avahi-only system bus) lists the scanner and scans a page from it. |
| `pdf` | Print to PDF: printed with `lp`, from Settings' test page and from Wine's Notepad in a bottle (`/p`, to the default printer), the Save window comes up in the session; Enter saves a PDF whose text Ghostscript reads back; Escape saves nothing and leaves nothing in the hand-over folder or CUPS's spool. |
| `pdf-users` | Print to PDF with two accounts (test-accounts disk): robin on the desktop; a document claiming to be kid's is refused; one that is kid's (kid not signed in) is cancelled with that reason, with no Save window for robin and nothing in robin's folders; robin's own is saved in robin's Documents, owned by robin. |
| `win-basic` | Windows programs in bottles: a folder with a program and an installer are installed for everyone with approval and run, 64- and 32-bit (WoW64), as `User`; a bottle is small (Wine's own files are links). Documents is the person's own; writes to the program's folder land in the person's layer. The settings and folders not given can't be read even by their Linux paths; taking away network access works. A window shows in its colour; `transom ps` names the bottle. Uninstalling works. The install prompt lists the program's folders and permissions. No Windows Script Host: a `.vbs` file opens in Notepad and `wscript`, `cscript` and `mshta` aren't there, while the VBScript and JScript engines load. |
| `win-keys` | A Windows program started from a terminal gets keys without a click: `_NET_ACTIVE_WINDOW` names its window (`transom diag focus`), not the root. |
| `win-graphics` | Direct3D 11 through DXVK (on Mesa's software Vulkan, adapter `llvmpipe`) renders its colour (read back from the back buffer); set to Wine's own Direct3D in `app.ini`, the same program draws its colour on screen. Symbols and emoji in its text come from the fallback fonts (each drawn, not the missing-character box), and `C:\windows\Fonts\segoeui.ttf` opens. On lavapipe, this program's final DXVK draw onto the window comes out black (its HUD shows; native Vulkan and Wine's own Direct3D on Vulkan don't, and a MonoGame game does show through DXVK there; the difference isn't found yet), so DXVK on screen is checked on real GPUs (step 15). |
| `win-media` | Video and sound in Windows programs: Media Foundation's source reader decodes an MP4 (H.264, AAC) and a WMV (WMV2, WMA), 64- and 32-bit, the first frame in the clip's colour; DirectShow plays both to the end. |
| `jalousie-basic` | Jalousie (browser step J1) opens a local page maximised, in its colour, through XWayland. Its page process runs in Chromium's sandbox without a setuid helper: seccomp on, and its own user, PID and network namespaces. The processes' memory and the installed size are printed, the baseline for J4 (`browser.md`). The engine library is read in first and its time printed, as the page's checks shouldn't depend on the disc's speed. |
| `jalousie-lean` | Jalousie stays lean (step J4): a page counting seconds in its title stops once frozen out of sight (after 5 s here) and goes on when shown; a page playing sound isn't frozen; ten ordinary tabs stay within 525 MB; with six 120 MB pages open, a 1.2 GB program in the shell (growing at 400 MB/s) runs to the end while Jalousie unloads background tabs, and an unloaded tab loads again when chosen; nothing is left running after the window closes. The VM has a sound card (as `hw-sound`). |
| `webview-basic` | The WebView2-compatible runtime (`browser.md`, step W1), with a WebView2 program in a bottle (`wv2test`, using Microsoft's own loader): the loader finds the runtime and is told Chromium's version; a page from the program's folder, given as a Windows file address, fills the program's window in its colour; its title comes back to the program; the engine runs inside the bottle. |
| `webview-pages` | The runtime's step W2, what Quill's `document` control uses (`wv2test pages`): a page given as text loads its style sheet from the program's folder mapped to `https://wv2.test/`; messages go both ways through `chrome.webview`; a script's value comes back as JSON; the zoom changes, from the program and from Ctrl+= in the page; the page's own navigation is put to the program, which cancels it; a download from the page lands in Downloads; a second page makes `CanGoBack` true (and the first doesn't); Ctrl+K pressed in the page is the program's (with Ctrl held as it sees it) and doesn't reach the page, while Ctrl+J does. |
| `webview-requests` | The runtime's step W3, what SASFlat Studio uses (`wv2test requests`): every request to `https://wv2.app/` is answered by the program from memory (the page, its style sheet, and a POST echoed back later through a deferral, which the page reports); the page's new window is given a second web view in a second window, which shows the page it asked for. |
| `webview-focus` | A WebView2 program's page when its window is clicked back (R12, `browser.md`), hosted as WinForms' WebView2 control hosts it (`wv2test winforms`: a transparent child window that paints nothing, in a white window): clicked in, Notepad in front, one click back to the right of Notepad, then again by Alt+Tab, and minimised and shown again from the taskbar; each time the page shows in its colour without a second click and the engine's debug log shows it drawn again after the click. Drawn in software, then with OpenGL (Mesa's software OpenGL through `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`: a GPU process and its child window, as with a graphics card). The M4700's white page needs Xwayland's window flips, which need a graphics card: the VM checks the engine's redraw, not the white page itself. |
| `jalousie-apps` | Jalousie's sites as apps (step J8): a page with a web app manifest on the host (`tests/web/site-server.py`) is installed from the menu under the manifest's name: its desktop file and icon are written and its site kept, and its own window opens with no tabs or address bar; a link to another site opens in the browser, whose window comes forward; with Notepad in front, a page Jalousie is asked for opens behind it (another program can't take the keyboard); its desktop file's command brings the window forward; started alone, only the app opens, and the browser asked for afterwards brings back the last session; a downloaded `.exe` offers to install in a bottle; uninstalled from the app's menu, its desktop file goes. |
| `jalousie-limit` | A cgroup per program and Jalousie's memory limit: the session's own processes are in its `main` leaf; Notepad started through Windows+R is in its own cgroup (`app-transom-notepad`), which `transom ps` names; Jalousie puts itself in `app-jalousie` with the default limit (1 GB in the 2 GB VM); with `memory_limit = 600M`, six 120 MB pages bring its own pressure and it unloads background tabs while the computer still has plenty of memory. |
| `jalousie-vault` | Jalousie's password vault (step J7) with authd's keyring: started from the console (outside the desktop), Jalousie gets no vault key and authd logs the refusal; started inside the desktop, a sign-in on a host test page (`tests/web/site-server.py`, `/signin`) brings the offer to save it, saved into an encrypted file with no password in the clear; a click in the name box lists the login and picking it fills both boxes (the page is sent with them); a sign-up page's new-password box gets a strong password in both boxes; the passwords page shows a password after the secure prompt (live account: Enter), copies without asking again within 5 minutes, imports a Chrome CSV and exports (asking again) to Downloads with mode 600. Under heavy load (all tests at once) its copy step can miss its click (roadmap backlog: a click right after the secure prompt); alone it passes. |
| `desktop-taskbar` | A running program's taskbar button (Notepad, started from Windows+R): in front, a click minimises it (its window leaves the screen), a second brings it back, a third minimises it again. |
| `desktop-attention` | A window that wants attention: Jalousie behind Notepad gets an address from a second `jalousie URL` in a new tab (asked for on `tests/web/site-server.py`) without coming forward (`transom diag focus` still names Notepad) and its taskbar button turns amber (its X11 urgency hint); clicking the button activates it and clears the mark; it comes back the next time; a Windows program (`wintest flash`, FlashWindowEx, which Wine sends as `_NET_WM_STATE_DEMANDS_ATTENTION`) behind Notepad is marked the same way and cleared when activated. |
| `flatpak` | Flatpak (step 10): a tiny runtime and app built into a local repository in the VM (`tests/flatpak/make-repo.sh`, served by `tests/web/site-server.py`); installed for oneself it runs in Flatpak's sandbox (it says hello and can't see Documents); installed for everyone through transom-authd (`transom admin flatpak`, live confirmation) it is in `/var/lib/flatpak` on the data disk, and Flathub is among the system's repositories; removed, it goes. |
| `portals` | Desktop portals (step 10): through xdg-desktop-portal (started by D-Bus) and Transom's backend, the appearance setting is dark (1); a stand-in game registering with the GameMode service (`com.feralinteractive.GameMode`, answered by transom-portal) turns Game Mode on through transom-authd (weights 25 and 10, authd's log), its status is "registered", and when it ends without unregistering Game Mode goes. |
| `role-web` | The Web role (step 12): switched on as the live account would (`[startup] web`, then the settings, firewall and service restarted, each confirmed), Caddy runs as `web` with only the port-binding capability (ambient `0x400`); a page put in `C:\Users\Public\Website` is served to the test host through a forwarded port; the firewall says why port 80 is open; Caddy's sandbox serves a link inside the site but not one to a file outside it. |
| `hardening` | Hardening (step 16): the kernel settings transom-init applies are in force (link and file protections, no kexec, hidden kernel addresses, no ICMP redirects, loose reverse-path filtering, no core files); securityfs shows lockdown "none"; no setuid or setgid program anywhere. chrony, dhcpcd, avahi and CUPS run under their system call filter. |
| `x11-stuck-key` | A key that closes the last X11 window (Ctrl+Shift+W in Jalousie) is let go in XWayland: Jalousie started again stays open and shows its page (it used to close at once, the key repeating into it). |
| `role-files` | The File sharing role, from the test host: Samba (root, sandboxed) and transom-wsd (its own account) run; the firewall opens three ports, home network only; a guest reads the Public folder but can't write; a sharing password equal to the Transom password is refused; with its own, robin's folder takes a file (owned by robin) and hides AppData and Settings; the Transom password and guests are refused; WS-Discovery answers a probe (sent from inside the VM: QEMU's user networking shadows the port forward once the service has sent multicast from its port) and gives the host its name and workgroup over HTTP, and a multicast probe reaches it (it joins the group once DHCP has given an address); sharing off refuses again; robin can't read the sharing passwords. |
| `role-media` | The Media role (needs the two pinned Jellyfin downloads in /work/media-package): installed from a folder (checksums checked), switched on; runs as `jellyfin`, program root's and state its own; two ports for the home network; answers the host as a Jellyfin server. Prints its memory. |
| `gameserver` | `[gameservers.echo]` (a stand-in server script) installed from a folder: it runs in its folder as `gameservers` with its arguments, saves there, can't read the settings, runs filtered, answers a console line; two ports open for the home network; `transom gameservers` lists it. |
| `role-freelancer` | The Freelancer role (needs the remake's server folder at /work/fl-package, made by its build-linux-server.cmd: it holds the maintainer's game data): installed from a folder, switched on with a name; runs as `freelancer`, its program root's and database its own; two UDP ports for the home network; answers the game's info request from the host; a console line sent with `transom admin service send` reaches it. |
| `install-bios`, `install-uefi` | Installing from the live disc onto a blank 16 GB disk (`transom admin install vda`): GPT layout, slot A checked against the signed manifest, GRUB for BIOS and UEFI; restarted (BIOS: the CD only for the first start; UEFI: the CD ejected), the installed system starts from slot A with its root verified and the data partition at /data. `install-bios` then switches the non-free firmware pack off (the next start has none) and on again. |
| `keys-after-shortcut` | After Windows+R (the Run box takes the keyboard at once), an R typed in Notepad arrives pressed and released, not repeating (the key log). |
| `region` | `[system] timezone = Australia/Sydney` and `keyboard = de:nodeadkeys` on the data disk: /etc/localtime points to Sydney's zone, the clock is in AEST/AEDT, and the compositor loads the German layout. |
| `hibernate` | An installed system's swap partition (TRANSOM-SWAP) is on and named for resuming; a file left in memory and the boot ID survive hibernating (the VM restarts after saving) and the next start, which restores the saved system. |
| `hibernate-luks` | An encrypted install (the installer's screens): the boot program asks once and opens the encrypted swap and the data (init doesn't ask again); a file in memory and the boot ID survive hibernating and the next start, after the one passphrase. |
| `secureboot` | A PC as sold (Microsoft's keys, Secure Boot on) with Transom's key already in MokList: the live disc starts through shim, the signed GRUB and kernel image; installed, the system starts the same way from slot A (found by root hash); with the firmware pack off, the slot's other signed image starts; that image changed by one byte is refused. |
| `secureboot-enroll` | Secure Boot off: `transom admin secureboot enroll`, then MokManager's blue screen (driven with the keyboard: Enroll MOK, Continue, Yes, password `transom`, Reboot); afterwards both keys are enrolled. |
| `win-filetypes` | A file type a Windows program registers (wintest's .wtx, in its bottle's registry, with open and edit verbs): opening a .wtx runs the default verb with the file's Windows path (`C:\users\User\Documents\...`), the edit verb as File Explorer's right-click runs it, and transom-open (a double-click) uses it too. |
| `photos` | Photos opens a picture opened as a double-click opens it (red on the left, blue on the right), Ctrl+R turns it right (red on top), and Save a copy writes "rb - edited.png", 100 x 200. |
| `photos-markup` | R16: Photos' Mark up opens the picture in the markup window (`--picture`); the Pen (7) draws; Save starts on the picture's own file and replaces it after asking; the saved PNG has the pen's red and is white elsewhere. |
| `jalousie-reader` | Jalousie's reader mode: a news page (`tests/web/article.html`) shows only its article (title, byline and date, paragraphs, headings, quote, list, image; the text checked in Jalousie's test log), none of its menu, ad, sharing links, related stories, comments, sidebar or footer; in and out by F9, the address bar's book, the menu and Esc; the view follows Transom's theme while open (dark, then light); printing while it shows prints the article; a page with no article gets the note and is left as it was; going to another page ends reader mode. Screenshots of each. |
| `jalousie-media` | Jalousie's camera and microphone (step J9), with the kernel's vivid test driver as the webcam (a real V4L2 device; QEMU has no webcam) and QEMU's HD Audio microphone (`hda-micro`, silent: the container's QEMU has no sound backend that records), pages from `tests/web/media-server.py` over https and http: Allow gives live tracks with device names (through libpulse, not ALSA); a reload asks again; Block gives NotAllowedError; Remember answers a reload unasked and is in `jalousie.ini`; a private window asks again and saves nothing; a camera page in a background tab isn't frozen, while a page without it is, in a tab a second `jalousie URL` opened and in one from Ctrl+T (no tab's DevTools listener lost); removing the answer on `jalousie://settings/` asks again; a remembered Block refuses unasked; an http page gets no camera and no question; getDisplayMedia is refused unasked; a frame from another site is asked as that site in its top page; two requests at once are asked one after the other; a PipeWire tone source reaches the page's WebAudio (not silent); Esc puts the question aside and the address bar's sign brings it back (light theme). Screenshots of each question. |
| `jalousie-call` | R16: a video call's picture (tests/web/call.html): the camera (vivid) through one RTCPeerConnection to a second in the same page, for each video codec Chromium offers (VP8, VP9, AV1; no H.264), each encoded, decoded and shown, not black; then the same call from a page that first wraps MediaStreamTrack's `stop` and `clone` and getDisplayMedia in strict mode, as call sites do (it threw before R16's fix: Jalousie's sharing lines had them locked); then `chrome://webrtc-internals` typed in the address bar opens (it was a search). |
| `jalousie-permissions` | R16: the Permissions API (`navigator.permissions.query`, tests/web/perm.html) says prompt before an answer, granted after Allow and after a reload with it remembered (Jalousie tells Chromium as content settings; `media-told` notes it), and prompt again once the answer is forgotten in jalousie.ini. Found on R15 when Meet and Teams showed no camera. |
| `jalousie-websites` | With Transom dark, a page with its own dark design shows light as designed; with websites = follow-theme it uses its dark design. |
| `win-menus` | A Windows program's menus work: Wine's Notepad in a bottle, Format, Word Wrap clicked; opened again, its tick has gone (menu items couldn't be clicked: the compositor gave the menu, an override-redirect window, the keyboard on the press). |
| `taskbar-reorder` | A pinned taskbar app dragged past the next one: the person's desktop.ini has the new order. |
| `x11-scale` | At 125% (the live account's displays.ini on the test-scale disk), the taskbar's right-click menu opens without the shell crashing, and an X11 window as wide as the screen gets a click near its right edge where it was made (XWayland's screen had stayed at the scaled-down size, so the pointer stopped at x 1023 and nothing to the right could be clicked: Jalousie's buttons on the Dell M4700). |
| `install-over` | Installing over a disk holding another system, whole, the BIOS way: the live session has its data partition mounted read-only as D:, and the installer lets go of it itself (the Dell M4700's install failed with "sda is in use"); the installed Transom starts from slot A. |
| `install-beside` | A 40 GB GPT disk with "Windows" (a GRUB of its own) and a data partition: installed beside them under UEFI, the firmware then starts Transom, the other partition and loader are untouched, GRUB's menu has a Windows entry and W starts it. |
| `installer-luks` | The installer with *Encrypt my files and settings* and a passphrase: restarted, Transom asks for the passphrase on the console, refuses a wrong one, opens the data partition with the right one, and robin signs in. |
| `installer-gui` | The installer's screens on the live desktop: through the steps (the only disk, Desktop), the computer named homepc and the account robin from "Robin Tester", Install with one approval; restarted, the installed system asks for sign-in, takes robin's password and is homepc, from slot A. |
| `update-ab` | Updates on an installed system, from a disk made by `tests/vm/make-update-disk.sh` (run after each image build): a manifest changed after signing is refused; a newer signed update goes to slot B, starts at the next restart and is marked good; the same update again is refused (not newer); a signed update that can't start goes to slot A, fails GRUB's three tries, and slot B comes back; `[updates] url` (a file:// folder) reports the newer serial, by `transom update check` and the start-up `update-check` service. |
| `update-notice` | With `[updates] install = notify`, the desktop says that an update is there, and a click on it installs it (here a folder that isn't one): the secure prompt asks, and the desktop says it wasn't installed. |
| `update-web` | An update from a web server that breaks every connection off after 200 MB, with the computer reset in the middle: it goes on from where it was, doesn't fetch the drivers the running system has, and starts. |
| `update-esp` | Refreshing the EFI partition (R12) under Secure Boot, with updates that bring a GRUB of their own (`tbuild update --new-loader`, on `test-updates-esp.img` from `make-update-disk.sh`): one that can't start (its signed kernel images carry a wrong root hash) fails GRUB's three tries and leaves the partition as installed; a good one starts through the old loader, is marked good, then its shim, GRUB, MokManager and certificate go into EFI/BOOT with the old ones in EFI/BOOT/previous (each checked against both slots' copies, no `.new` file left); the next start goes through the new GRUB with Secure Boot on and drops the old copies. |
| `remote-headless` | The remote desktop's compositor (`transom-compositor --remote 1280x800`) runs a session drawn in memory; `transom-rdp probe` reads whole frames (many colours, the taskbar), and its key and pointer input open and close the start menu. |
| `attack-surface` | A default system with the desktop and network up: only CUPS (loopback), Avahi's mDNS and the DHCP client listen; no setuid or setgid programs; no world-writable folder without the sticky bit. |
| `remote-desktop` | The remote desktop switched on (test accounts): an IronRDP client on the host (`transom-rdpshot`) signs in over TLS as robin and gets their desktop at 1280x800 (the wallpaper's colour where it should be); opens a terminal and types, Shift too, with title bars drawn and nothing failing in the session's log; a wrong password, and kid while robin's session runs, get the sign-in screen; without a password robin signs in there at 1366x768; connecting again at 1600x900 refits the session and ends the connection still open; signing out from the start menu ends the session. |
| `settings-sections` | Settings' Services page: *Add a service* (hello) and its command; Server roles: *Add a game server* (echo2) at the top, its command; one Apply writes both sections. |
| `settings-accounts` | The Settings app's Accounts page: an administrator added from its form (password twice) with one approval is in accounts.ini (`transom accounts`). |
| `settings-password` | R16: Settings > Accounts, Change password on your own row (current, new twice): authd logs the change; the lock screen refuses the old password and takes the new one. |
| `settings-app` | The Settings app: the computer name (a text box), answering ping (a switch) and the power button's action (a list), on three pages, applied together with one approval; all three are in /config/system.ini and `transom config show`. |
| `software-app` | The Software app: with the flatpak test's local repository added for everyone and its list fetched (`transom admin flatpak refresh`), a search finds the app; Install asks on the secure prompt and installs it for everyone; the Installed page's Remove asks and removes it; Updates opens. |
| `server-headless` | The Server profile (settings on the data disk: no desktop, its services off, the Web role on): no compositor, seat service, sound or desktop programs run; text sign-in works; the site is served to the host. Prints the memory in use (about 250 MB). |
| `game-mode` | Game Mode (step 10): `transom game-mode` from the serial console (outside the desktop) is refused; Wintest's bottle marked `game = yes`, started in the desktop (Windows+R), turns it on: `system` and `servers` CPU weights 25 and 10, the bottle's 10000, authd's and the power service's logs say so; when its window closes, Game Mode is off and the weights are back (100 and 50). |
| `bottle-links` | A Windows program's web link (`wintest link`, ShellExecute) opens in Jalousie outside the bottle (step J8), through the bottle's `xdg-open` and the desktop shell's links socket; the bottle's `xdg-open` refuses a file address; Transom's own `xdg-open` opens a second page in the same Jalousie. |
| `security-firstrun` | R12 (`security.md`): the first-run check. Test programs signed with a test root the test disk trusts run normally; an unsigned copy runs in trial mode (no Documents, its own folder writable) until the person trusts it; a tampered one is "changed since it was signed"; one on a fake known-bad list is refused until an administrator allows it (then trial mode); an unsigned program installed for everyone is installed in trial mode (the prompt says so) and an administrator trusts it. |
| `security-tripwire` | R12: a program in a bottle making and deleting 200 new files doesn't trip the ransomware tripwire; tripwire.exe (a harmless stand-in, working only in a marked folder) rewriting and renaming existing files in Documents is frozen after 30, the question appears, nothing more changes; Stop it ends it; run again, Always allow lets it finish. |
| `security-backup` | R12: File history. A FAT test USB stick is erased as the backup drive (no drive letter after); two backups with a file changed between; its versions listed (and the Previous versions window) and the older restored; the stick pulled out mid-copy (its disk deleted in the guest): the backup says so; plugged in again, the next finishes. The Security page. |
| `security-backup-luks` | R12: the test stick erased as an encrypted backup drive (the passphrase typed twice; the prompt says it will be erased); a backup made with nothing typed; the drive is LUKS2, the passphrase opens it, the computer's key is root's only. |
| `jalousie-dangerous` | R12: a listed site (a name under one in `/config/security/lists/dangerous-sites.txt`) gets Jalousie's warning page and nothing reaches the server; Continue anyway goes on; another listed name, Go back leaves it unloaded. |
| `jalousie-failed-load` | A page that can't be loaded shows its own address over the error page, in the same tab and a new one, and Back shows the page before with its address. |
| `jalousie-quiet` | Jalousie is open for two minutes at a page with a form while the VM's network is recorded: nothing but the time servers is looked up or connected to (`tools/contacts.py` reads the recording) |
| `jalousie-recovers` | Jalousie's page processes all end at once, as when memory runs out: the page, the toolbar, the menus and the keyboard come back by themselves; only pages are marked for the kernel to end first. |
| `jalousie-sound-restart` | PipeWire is killed while a page uses the microphone: the desktop starts it again, Jalousie notices, and the page loaded again has the microphone. Also the two-second limit on real-time threads. |
| `bottle-audio` | Sound in bottles without PipeWire's own socket: a Windows program plays a tone (winmm through Wine's PulseAudio driver; QEMU's HD Audio output, recorded to a file, checked for it) and records from the default microphone (a PipeWire loopback source: QEMU here records nothing); a Linux program the Windows program starts inside the bottle (`tests/vm/bottle-audio/probe.sh`) finds no PipeWire socket (nor its manager socket) and can't reach PipeWire, while the PulseAudio-compatible socket works, its sources don't include the webcam (vivid, a Video/Source node), and loading a module is refused; outside (`check.sh`), its client that named its own access "unrestricted" has the access "bottle", the webcam's node is hidden from it (no permissions, `pw-cli get-permissions`), its default is read-and-call, and two recordings asking for the webcam by id and by serial weren't linked to it. With a screen share running outside the bottle (R12: screencast-probe, the picker answered with Tab, Enter), its node isn't among the bottle's sources either, has no permissions for the bottle's client, and its only link is to the sharing app's own stream (two more recordings asked for it by id and by serial). |
| `bottle-audio-upgrade` | R12 patch: bottles made before R12 had no sound. An installed bottle and a portable program are made old-style (`winepulse.drv` taken out of the prefix's `system32` and `syswow64`, the installed one's as root and the portable base's; Transom's `.transom-wine` stamps removed; Wine's recorded sound devices swapped for one stale device as its ALSA driver left them, through `reg.exe` in the bottle). Started as before the fix (`TRANSOM_BOTTLE_NO_REFRESH=1`, which only skips the refresh), `wintest tone` fails as on the laptop (`TONE-FAIL open 2`); started normally, Wine's start-up brings the bottle up to date in the person's layer and the tone plays (`TONE-OK`, timed); the new driver is a link to the system's copy once the bottle has ended, the layer is stamped, Documents is unchanged, and the next start doesn't refresh again; Wine Mono is found (a .NET Framework program, Mono's `al.exe`, runs). The portable program the same way; then a new portable program refreshes the shared base first (linked and stamped) and its own new layer isn't refreshed. Tests wait between runs until no bottle runs (`idle`): a program started while a bottle lingers joins it, and only a bottle's start refreshes. |
| `bottle-theme` | R12 patch: Transom's theme in bottles. `wintest theme` prints what a program that follows Windows' theme reads (Personalize's `AppsUseLightTheme` and `SystemUsesLightTheme`, DWM's `AccentColor`, `ColorizationColor` and `ColorizationAfterglow`, Explorer\Accent's `AccentColorMenu`, `StartColorMenu` and the 32 bytes of `AccentPalette`): with no settings, dark and Sienna; after desktop.ini is changed to light and Mint (as quick settings write it), the next start of an installed bottle and of a portable program's has those values, palette and all; a program joining a bottle that is running (a window open in it) gets the theme of the bottle's start (the documented limit), and the next start has the change. |
| `screencast` | Screen sharing (R12, `screen-sharing.md`) with `transom-desktop screencast-probe`, which asks the ScreenCast portal as Chromium does and reads the stream through the PipeWire connection the portal hands it, printing each second its frame count and the middle, top and bottom pixels: xdg-desktop-portal offers ScreenCast, Screenshot and Camera with Transom's backend; the picker comes up, Esc refuses; Tab, Enter shares Screen 1: frames arrive the right way up with the colour of the window in the middle, the yellow border and the taskbar's sign show; the app's connection (`pw-cli gp`) has the default none and three objects granted, its node among them; no frames while nothing changes, 5 to 30 a second while a Vulkan window presents (the driver stream delivers at the producer's pace); the lock screen and the secure prompt turn the stream black and it comes back; the taskbar's Stop ends the stream for the app and the sign and border go; a new share asks again; the Screenshot portal, non-interactive, shows the snip view with no Access question, its Full screen gives the app a file the right way up and Esc refuses; PickColor gives the colour clicked. |
| `screencast-window` | Sharing one window (R12 phase 2): Notepad offered on the picker (windows only, `--types 2`) and shared; the stream is its outline, title bar and all (900x632, its text area in the middle), with the border round it and the taskbar's sign; maximised with Windows+Up the stream follows (1280x752) and frames keep coming, and the border is at the screen's edges; restored with Windows+Down it follows back; closed with Alt+F4 the share ends: the portal closes the app's session, the stream's node goes, the sign and the border go. |
| `screencast-screens` | Two screens (virtio and a bochs display, the second read by `qmp screendump` and `ppm-pixel.py`) and the picker in the light theme (R12 phase 2): the picker's panel light (screenshot), both screens offered; Tab, Tab, Enter shares Screen 2: its own size and the wallpaper in the middle, never the window on Screen 1, and no frames while only Screen 1 changes (a Vulkan window presenting there); the border inside Screen 2's edge and nothing of it on Screen 1, not even where the screens meet; Screen 2's mode changed in `displays.ini` mid-share and the stream follows (1024x768); the taskbar's Stop ends it and the border goes. |
| `screenshot` | The screenshot tool (R12): Print Screen makes one PNG named "Screenshot YYYY-MM-DD HHMMSS.png" in Pictures\Screenshots, the screen's size and the right way up, the same PNG on the clipboard (`clip-png`, a wlr-data-control reader on the test disk), the pointer left out; Windows+Shift+S then Esc or a right click saves nothing; a drag saves the rectangle (file and clipboard) with none of the snip view's dimming; Window takes the window alone; the bar's pointer switch is kept in `~/Settings/screenshot.ini` and puts the pointer in the next picture; Wait 3 s and Wait 5 s take the picture that long after or more, the countdown showing meanwhile and not in the picture; the markup window: Rectangle with Undo and Redo checked on screen, Black out, Blur, Highlighter, Arrow and Text, Save over the snip (the dialog asking first) and Copy: in the saved file and on the clipboard the blacked-out area is black with no pixel of the original left (`png-check region ... has=0`), the blurred one has at most one colour per 16-pixel block. |
| `jalousie-share` | Jalousie's screen sharing (R12) with a secure local page (`tests/web/share.html` from `media-server.py`): Jalousie's lines are in the page (its getDisplayMedia isn't the browser's own); a click lets the request through to Transom's picker (CEF's Alloy style uses Chromium's PipeWire capturer and the ScreenCast portal); Esc there ends the page's track and the chip goes; Tab, Enter shares Screen 1 and the page's frames are real (their middle pixel is the page's colour, then that of a window put over it); no camera sign for the share; the Sharing chip's Stop ends the page's track and the share in the compositor; a second share stopped from the taskbar's sign ends the page's track and the chip goes. Jalousie gets the desktop's `XDG_SESSION_TYPE` and session bus address, which the serial console's shell hasn't. |
| `flatpak-share` | A Flatpak app and screen sharing (R12): an app built in the VM from Transom's own programs (`tests/flatpak/make-share-repo.sh`: transom-desktop's screencast-probe, pw-cli), installed for oneself in a folder in memory; with a host program sharing, the app has no PipeWire socket by default, and given one (`--filesystem=xdg-run/pipewire-0`) it lists sound devices but neither the share nor the webcam (vivid), and asking for the share's node by serial gets it no frames (the same from outside does) with WirePlumber's log saying why; the app shares through the portal: the picker names it from its desktop file, its frames have the colour in the middle, and the connection the portal handed it has the default none, three objects granted and not the host's share; the Screenshot portal shows the snip view with its name and hands it the picture through the document store; the Camera portal's question (transom-portal's Access window): Esc denies, the portal keeps it (the next request is refused unasked), and after `flatpak permission-reset` it asks again and Allow (Tab, Tab, Space) grants; then the app opens the camera's PipeWire connection (the Camera portal's OpenPipeWireRemote), which sees one node, the webcam (vivid, a real V4L2 device whose node WirePlumber's V4L2 monitor made, as for a USB webcam), not the host's share still running nor any sound device, and reads frames from it (at least 10 in 8 s, its colour bars, not black). |
| `jalousie-cookies` | Jalousie's cookies and consent boxes (step J6): small sites on the host (`tests/web/site-server.py`, every host name mapped to it): a site's cookie stays while a tab shows it and goes with its last tab; a site kept from the site panel keeps it, also after Jalousie starts again; a framed site's cookie is refused; sending a sign-in form brings the offer to keep the site; a consent box in OneTrust's markup is answered "reject all" and gone; with `forget_sites = when-browser-closes`, a site whose last tab closed keeps its cookie until Jalousie closes, and then loses it while the kept site keeps its. |
| `jalousie-new-tab-keys` | Keys after clicks inside Jalousie when it draws with OpenGL (Mesa's software OpenGL through `--ignore-gpu-blocklist --use-gl=angle --use-angle=gl`, standing in for a graphics card: Chromium's GPU process then draws through a child window of its own over the browser's window): a search from the address bar (suggestions shown), a result opened in a new tab by middle-click, Ctrl+click (Ctrl down a moment before the click and up a moment after: "Several input devices" below), the menu's Open link in new tab, target=_blank and window.open(), back to the search by clicking its tab or Ctrl+Tab, and once with no new tab; each time a search typed into the page's box and an address into the address bar must reach `tests/web/site-server.py`, and `transom diag focus` must name the active window as XWayland's input focus (the compositor once gave the X focus to the GPU process's window on a click). |
| `jalousie-typing` | Keys typed at once after Ctrl+T or Ctrl+L all reach the address box (Jalousie holds them until the box has the keyboard): 20 addresses typed straight after Ctrl+T, 5 after Ctrl+L, then 40 more after Ctrl+T with six busy loops on the VM's two processors; each names its own host on `tests/web/site-server.py`, which must see every one asked for (a lost first letter makes it a search). Prints how often keys were held (it depends on timing). |
| `jalousie-find` | Keys typed at once after Ctrl+F all reach the find box (Jalousie holds them until the box has the keyboard, `find-ready`): 20 rounds, then 40 with six busy loops on the VM's two processors, each typing kestrel or plover (alternately) on a page (`/find` of `tests/web/site-server.py`) where the word's endings are found more often than the word, so a lost first letter, or keys that didn't reach the box (it keeps the last word), give another count than the one Jalousie reports for the whole word. |
| `jalousie-shield` | Jalousie's shield (step J5): a news site on the host (`tests/web/shield-server.py`, every host name mapped to it) loads an ad script and an analytics script from the real hosts EasyList and EasyPrivacy name, and has a box with a class the lists hide everywhere: neither script reaches the server, the box is hidden, the page's own script runs, and every request carries `Sec-GPC: 1`; a link's tracking parameters are taken off; turned off for the site with the shield's panel, the ads come back (and the setting is kept), and on again they go. |
| `jalousie-sessions` | Jalousie's sessions (step J3): a test site on the host (`tests/web/cookie-server.py`, reached at 10.0.2.2) gives a cookie, which its page then sends, while an address-bar search sends none; a bookmark and the bookmarks bar; the address bar's suggestion from the history; the History page and the new tab page's tiles; a private window's page has none of the person's cookies and isn't in the history; closed and started again, the tabs are back and only the chosen one has loaded. |
| `jalousie-window` | Jalousie's window (step J2): tabs by mouse (click, middle-click to close, drag to reorder) and keyboard (Ctrl+1 ..., Ctrl+Tab, new, close, reopen); the tab list searched from the address bar; the menu by keyboard; light and dark, by Jalousie's setting and by Transom's own; find on page; a download, opened from the downloads panel (in Notepad, through `transom-open`); a link opening a tab; the PDF viewer; spell check's suggestions; a page's file chooser (Transom's Open dialog, through `transom-pick`); an alert; print preview; a page's own pop-up window; `jalousie URL` while it runs; many tabs; restore, maximise, minimise and back from the taskbar; full screen; nothing left running after the last window. Screenshots of each, in both themes. |
| `explorer-zip` | R14: a zip opens as a folder in File Explorer with the first-time tip; right-click offers Extract all, whose dialog shows the destination folder; the file-changing buttons are greyed inside it. |
| `media-player` | R14: Media Player plays a video (with the subtitle file beside it) and a song (cover, title); with no sound device in the VM it plays on silently and says so. |
| `phone-mtp` | R14: QEMU's MTP device (a folder shown as a phone) is listed as a drive waiting to be opened, opens (`transom mount`) through android-file-transfer, its files read, and goes away when unplugged. |
| `vpn-wireguard` | R14: a WireGuard server in a network namespace of the VM's own; an administrator adds the VPN from its .conf (`transom admin vpn add`, approved), the live account connects it, the peer answers through the tunnel, its DNS server is used, and disconnected the DNS goes again; authd's log names who connected. |
| `win-rawmouse` | R14 (STO's clicks): a Windows program reading the mouse through Raw Input, with the cursor clipped to its window at its first click, sees relative movement (a virtio mouse) and its clicks land where the pointer is, by Raw Input and by the window message. |
| `access-keys`, `access-contrast`, `access-reader` | R14 accessibility: see `docs/accessibility.md`, Tests. |
| `win-cursor` | R14 (C&C Remastered): a Windows program's own colour cursor shows (and a plain X11 program's, to tell Wine from XWayland), a hidden one stays hidden, and a borderless pop-up window gets the keyboard without a click when no X11 window had it, and by a click when another X11 window had it (Ubisoft Connect's password box over Steam). |
| `x11-cursor-later` | R14 patch 5 (C&C Remastered on the Dell M4700: no cursor in the game, then its cursor once the game closed): an X11 window changes its cursor from blue to red while the pointer stays on it, and the screen shows the red one. XWayland sends a new cursor picture only after the frame callback for the last, which the compositor never sent |
| `win-game` | After R14 (Anno 2070, C&C Remastered on the Dell M4700): a full-screen Windows game window that Wine made full screen before showing it covers the taskbar; Wine's InputOnly clip window (the cursor confined) neither hides the game's cursor nor takes its keyboard; a never-activated helper window (WS_EX_NOACTIVATE) over it neither shows nor deactivates it; keys reach it without a click. |
| `win-game-start` | R14 patch 2 (EVE Online, Anno 2070 on the Dell M4700): a full-screen game that minimises itself when deactivated, started eight times while File Explorer has the keyboard, never minimises (smithay named the root window active for a moment at each focus change, and Wine, reading it then, deactivated the game: about one start in six). |
| `win-game-iconic` | R14 patch 3 (C&C Remastered on the Dell M4700): a Windows program's window shown minimised from the start (Wine asks for IconicState) starts on the taskbar; restored by the program (Wine withdraws it, waits for WM_STATE to go, and shows it again) or from its taskbar button (the minimised full-screen window must not take that click), it is in front and full screen over the taskbar (shown at once instead, it stayed minimised to Wine, under the taskbar and without its cursor). |
| `win-game-away` | After R14 (EVE Online on the Dell M4700): over a full-screen game that confines the cursor, the Windows key shows the start menu; away from it (Alt+Tab to Notepad, the game still behind), the relative mouse leaves the game and a click on the start button opens the start menu (clicks went to the game under the window and taskbar in front, and the taskbar's click raised it); a game that minimises itself when deactivated (as Direct3D does) is deactivated by Alt+Tab to a Wayland window, restored by Wine when Alt+Tab brings it back (WM_STATE, the keyboard given once Wine has restored it), confines the cursor again, draws, and minimises again when left. Run four times in a row after the fix. |
| `win-clickpos` | R14: in a framed Windows window, clicks before and after the program clips the cursor to its client area, and after relative movement, land where the pointer is. |
| `x11-warp` | R14 (ETS2's native build): at 125%, a full-screen X11 game that hides the cursor and warps it at each click; XWayland's lock position hint is converted from its scale, so the next click lands by the pointer, not 1.25 times as far from the corner. Then a quick move while locked: the pointer moves by the mouse's own motion (200 is 250 real pixels at 125%; 417 with acceleration, while raw input said 200, and ETS2's quick moves overshot). |
| `x11-warp-elsewhere` | R14 patch 3 (ETS2 on the Dell M4700): at 125%, an X11 game that grabs and warps the pointer while its 1x1 window isn't under it, then goes full screen. XWayland locks the other X11 window under the pointer (the lock never becomes active), moves its own pointer by the relative motion and at each click puts it where the desktop's pointer is; a quick move of 200 puts a click 250 real pixels on, the mouse's own motion (415 with the desktop's pointer accelerated). |
| `x11-warp-centre` | R14 patch 5 (ETS2 on the Dell M4700): at 125%, a game started as in `x11-warp-elsewhere` that puts the pointer back in the middle of the screen after each move and moves its own cursor by how far it went. Five moves of 40 move its cursor 230 to 270, and a click after them comes from the middle of the screen (CLICK-AT-CENTRE): the compositor no longer tells XWayland its own pointer's place at a click while XWayland holds a lock and the pointer is on the same window |
| `tray-eject` | R15: while a USB stick is open the tray shows an eject icon; its menu ejects the drive (as `transom eject`, logged by authd), and a notification says it can be removed. |
| `calculator` | R15: Calculator from the keyboard: Standard works left to right (2+3*4= is 20), a division by zero is said, numbers are grouped; Scientific (Alt+2) follows precedence and brackets (14, 20); the mode is kept in desktop.ini. |
| `clipboard` | R15: clipboard history is off until turned on, then keeps each copy (read through wlr-data-control); Windows+V's list puts an older item back and the compositor sends Ctrl+V; the emoji panel (Windows+.) finds "thumbs up", pastes it, puts the clipboard back and remembers it as recent. |
| `night-light` | R15: night light follows desktop.ini: on (50%: 4600 K), set hours (100%: 2700 K), off; the compositor logs each change (QEMU's VGA has no gamma ramps). |
| `touch` | R15: QEMU's multitouch screen as the mouse for an X11 window: a tap is button 1, a long press button 3, a finger moved drags with button 1, two fingers scroll (buttons 4 and 5); R16: two fingers spreading and closing send Ctrl with buttons 4 and 5 (pinch to zoom, `touchpinch`). |
| `widgets` | R16: the desktop's Add widgets gallery adds a clock and a sticky note (widgets.ini); typing in the note is saved to its file in Documents; a dragged widget keeps its place; Settings make its background see-through; a system monitor and a weather widget are added; Remove takes the clock off. |
| `widgets-sonos` | R16: the Sonos widget finds a stand-in speaker (tests/web/sonos-standin.py) announced by mDNS in the VM, shows its track and cover, and its Next and Pause reach the speaker. |
| `widgets-look` | R16: from a widgets.ini written for the test, a half see-through sticky note shows the wallpaper through it beside a solid one, notes keep their place when the shell starts, and a small clock shows the hands alone (Minimal) and the date in full. |
| `speakers` | R16: Speakers finds two stand-in Sonos rooms (tests/web/sonos-standin.py with ROOMS 2) by mDNS, shows what one plays, its queue, Favourites and library; its controls, queue actions, grouping and volumes reach the speakers. |
| `clock-alarms` | R16: the shell rings clock.ini's timers and alarms (a box with Dismiss; on the lock screen with Snooze and Dismiss); a once-only alarm is switched off after; of three for the same minute the second waits for the first, and one switched off meanwhile doesn't ring; alarms that passed while signed out are told in one notification; the next alarm arms the clock's wake alarm before sleep (freezer test stage) and it is cleared after; the Clock app opens on its pages. |
| `click-while-refreshing` | A click counts though its list is read again before the button is let go (held longer than the lists wait): a printer's Pause, File Explorer's taskbar button while another window closes, a process in Task Manager. |
| `recovery` | R15: installed with a first administrator, the install shows a recovery key; a problem report includes the system's logs; a new key is made; Forgot password (authd's `recover`) refuses a wrong key and sets a new password with the right one; start over from the command restarts, removes everything and signs in the new account; the boot menu's start over asks twice and leaves no accounts. |
| `update-auto` | R15: `install = notify` only notes an update; `install = auto` has authd install it unattended into slot B, ready for the tray, and it starts at the next restart. |
| `region-formats` | R15: the eight English locales are on the image; `[system] region` refuses others; South Africa's date is 2026/12/04. |
| `anticheat` | R15: games in a Steam library with Easy Anti-Cheat and with Riot Vanguard's driver are each said once, and noted. |
| `desktop-toast-again` | R14: a notification after one has hidden (the shell crashed), and one whose text changes after a repeat (the old text stayed). |

Tests in `tests/vm/manual` aren't in the default run, because they need
files that aren't in the repository:

| Test | Checks |
|---|---|
| `manual/freelancer` | The maintainer's Freelancer remake (its Windows build, 8 GB) installs from a folder; its launcher starts three times straight after installing without crashing; the game reaches its menu with music. How to make its disk is at the top of the file. |
| `manual/webview-apps` | The WebView2-compatible runtime's step W4, with the maintainer's Quill and SASFlat Studio installed in bottles: Quill's `document` control shows a script's HTML, a link reaches the script, which reads the page's text back, Ctrl+= zooms and the script sees it, and the print preview opens; SASFlat Studio comes up whole, runs its program with the log and results back, saves the results in Downloads and opens its results window. How to make its disk is at the top of the file. |
| `manual/webview-stepbench` | StepBench (the maintainer's .NET 10 WinForms program with Microsoft's WinForms WebView2 control) in a bottle, started by `wv2test gl-run` so its engine draws with OpenGL: clicked in, Notepad in front, one click back on StepBench, its page (the blue bar at the top) must show. How to make its disk is at the top of the file. |

The live and init tests need `tools/tb image live` and then `tools/tb exec
bash /src/tests/vm/make-test-images.sh` (the data disks, the FAT "stick",
the Wi-Fi tests' disk with hostapd from the `transom-wifitests` build
package (`tools/tb build transom-wifitests` first), the BitLocker test
volume from cryptsetup's source, and the tampered ISOs). Jalousie's test pages are in `tests/web` (see its
README); that script puts them on the `test-web` disk (1 GB, sparse:
Flatpak's store wants 500 MB free).

### Unit tests

Some checks run without a VM, with `cargo test`. `tools/unit-tests.sh` runs
them all (the workspace's with `tools/tb tools`, then these two):

```sh
tools/tb dev transom-compositor env CARGO_TARGET_DIR=/work/target-comp \
  cargo test --offline --manifest-path src/transom-compositor/Cargo.toml --lib
tools/tb dev transom-desktop env CARGO_TARGET_DIR=/work/target-check \
  cargo test --offline --manifest-path src/transom-desktop/Cargo.toml
```

The compositor's test drives the secure prompt and the lock screen with
keys (Enter approves, typing reaches the password box); the desktop's
cover text file encodings, find in Notepad, file sorting and sizes, the
calendar, notification markup and desktop-file Exec lines.

### Signing with a YubiKey

`tools/yubikey-test` checks release signing (`updates.md`, Release keys on
YubiKeys) from end to end without a YubiKey, in about ten seconds: tbuild
makes two keys known and has them sign a program and a manifest, the signing
window's own script answers in Windows PowerShell, and behind it is a pretend
YubiKey (`tests/files/fake-yubikey.cs`) that is given a wrong PIN, misses a
touch and forgets its PIN once. What it can't show is how a real YubiKey and
Windows' smart card service behave: that was tried by hand on 2026-12-27,
which found the service stopping when the last key comes out. tbuild's own tests cover refusals: another
key's signature, a manifest too long, a software copy left behind.

### Trying the desktop programs without rebuilding

`tools/tb dev transom-desktop cargo build --release -p transom-desktop
--target-dir /work/target-dev` (and the same for `transom-compositor` into
`/work/target-comp`) compiles against Transom's libraries in a minute or
two. `tools/devdisk` puts the results on `out/dev.img`, a data disk; a test
then runs them from `/data/dev` (for example with
`TRANSOM_SHELL=/data/dev/transom-shell`). The secure prompt only trusts
the installed compositor, so it needs a real image build.

**Writing `expect` steps:** the serial console echoes every command sent, so
the expected text must not appear in the command itself, or the echo
matches. Build it so only the output contains it: `echo NO-UDEV''D`, or
`awk '{print "STATE-"$2}'` followed by `expect STATE-running`. `grep` on
the console colours what it matches, which puts escape codes inside the
text: pipe it through `cat` (or `tail`) when the expected text includes
the pattern.

### The test domain controller (R13)

The domain tests (`tests/vm/domain-*.ini`) start a Samba Active Directory
domain controller in their own test container (`tests/ad/start-dc.sh`:
the domain corp.test with test users and a share), from a `run` step, and
wait for its `DC-READY`. The VM reaches it through QEMU's user network:
its DNS (`[network] dns = 10.0.2.2` on the `test-domain` disk) is
answered by QEMU's user network from the container's resolver, which
`start-dc.sh` sets to the DC (127.0.0.1; the libslirp of the 2026-12-09
snapshot no longer passes port 53 at 10.0.2.2 to the container), and the
DC itself by the container's address, which its DNS records name. A test stops it with
`pkill` to try offline sign-in, and starts it again with
`start-dc.sh restart` (the same domain).

**The build container's base image**: `tools/tb container` rebuilds from
`archlinux:base-devel`, which Docker pulls fresh; on 2026-12-09 the
current one couldn't be brought back to the pinned snapshot (2026/10/17:
`openssl` and the newer `openssl-3` package own the same files), so a
full rebuild fails until the snapshot is moved on or the base image is
pinned by digest. The test image was made on top of the existing build
image instead. Keep `transom-build` until then: moving the snapshot,
pinning the base image by digest and checking for updates on a schedule
are planned for R14 (`roadmap.md`, R14).

## Soak runs

The tests above each check one thing and stop. A soak run keeps an
installed server busy for hours and fails if something keeps growing, the
way a leak shows only after days of uptime:

```
tools/soak.sh HOURS APPLIANCE_DIR     24-72 hours before a release
```

It runs the StepHub appliance (`images.md`; the folder with its `.vhdx`), an
installed Transom server, through a throwaway overlay: it chooses the password
of its first start, and switches the web role on as well where the image has
it. While it runs:

- **From the build container**, `tests/files/stephub-load.py` makes
  StepHub's first administrator and then runs programs (data steps, PROC
  MEANS, PROC SQL, PROC PYTHON in its sandbox), library and table reads and
  sign-ins and sign-outs; a loop asks the web role for pages.
- **In the VM**, a sampler prints a `SOAK` line on the serial console about
  a hundred times a run (never more than once a minute): memory available,
  anonymous and shared memory, the kernel's caches, the RAM folders (`/run`,
  `/tmp`, `/var`, `/dev/shm`), zombies, and memory and open files per
  program name. The web role is restarted every hour, so the service
  manager's restarts are exercised too.

`tools/soak-report.py ~/transom-work/tests/soak-server` then leaves out
the first quarter (caches filling) and fits a line to every measure. A
measure grows when the line rises more than its allowance over the run
(programs 8 MB or 10%, open files 10 or 20%, RAM folders 4 MB, system
totals 16 MB or 10%; memory available may fall 50 MB or 5%) **and** the
last quarter is above the second. Growth in Transom's own programs
(`transom-*`, and `init`) or the system totals fails the run (`SOAK-FAILED`); growth in
others (StepHub, Caddy) is a warning to look into. When a system total
grows, the report names the programs whose growth makes up most of it.
At the end of the run the VM lists the kernel's biggest caches (`SLAB`
lines) and drops its reclaimable caches for one more sample
(`SOAK-DROPPED`): a kernel cache total or memory available that comes
back then is reported as `cache`, not growth (StepHub's new files at
every write fill the kernel's cache of file names, which it frees when
memory is needed).
A load with too many errors fails the run too, and so does one that slows
down: the report shows the requests an hour in the second and last
quarters, and a last quarter at less than half the speed fails (`SLOWER`).

- **Short runs only find fast leaks**: an hour shows a leak of a few MB an
  hour at best; slow ones need the 24-72 hour run.
- **The desktop soak** (tenth update): `tools/desktop-soak.sh [HOURS]`
  keeps the live desktop busy in the VM, with the Windows test programs'
  disk: Task Manager open (it redraws every second), a Vulkan window
  presenting all the time through XWayland, as a game does, and every two
  minutes a Windows program drawing with Direct3D 11 in a bottle for 20 s
  (Wine and DXVK) and Notepad and File Explorer opening and closing. The
  same samples and end-of-run cache drop (from an administrator shell),
  read by `tools/soak-report.py --no-load ~/transom-work/tests/soak-desktop`.
  Graphics are drawn in software in the VM (llvmpipe), so a driver's own
  leak (the dv6's Radeon, NVIDIA) shows only on real hardware: run the same
  load there over SSH. Sleep and wake aren't part of it yet: the run first
  sets `[power] screen_off_after` and `sleep_after` to `never` (nobody
  touches the VM, so it would turn its screens off after 10 minutes and go
  to sleep after 30, as a real computer does; the first runs went silent
  that way). Long load runs on real hardware need the same, or an input
  now and then.
- **The capture soak** (R12, `screen-sharing.md`): `tools/desktop-soak.sh
  HOURS capture` is the desktop soak with the whole screen shared all
  along (screencast-probe through the portal and the picker). At the end
  the stream must still be running (`CAST-ALIVE`) and its frames still
  coming (`CAST-FLOWING`: the probe's count grew between its last two
  lines; `CAST-STALLS` counts the samples where it didn't), and growth in
  PipeWire, WirePlumber or xdg-desktop-portal fails the run like growth in
  Transom's own programs (`soak-report.py --strict NAMES`). For long runs
  beside other work, `SOAK_ISO` and `SOAK_DISK` (paths under
  `~/transom-work`) give the run its own copies of the disc and the
  Windows programs' disk, so an image built meanwhile can't change them
  under the VM, and `SOAK_NAME` its own name (`debug/NAME.ini`,
  `tests/NAME/`):

  ```
  cp ~/transom-work/out/transom-live.iso ~/transom-work/out/test-win.img ~/transom-work/mine/
  SOAK_ISO=mine/transom-live.iso SOAK_DISK=mine/test-win.img SOAK_NAME=soak-capture \
    tools/desktop-soak.sh 24 capture
  ```

## Heap profiling the compositor

When a soak shows the compositor growing and reading the code doesn't
find why, `tools/allocprof` names the call stacks holding the memory (it
found the tenth update's second leak, 2026-11-30). Narrow the load first
with short runs that leave one part out (20 minutes each shows 1 MB a
minute plainly); then:

1. **A symbol build of the compositor**, identical in code to the image's
   apart from the symbols (built in the recipe's own folder after
   `tools/tb build transom-compositor`, with the recipe's environment;
   `tools/tb dev` alone gives different crate paths):

   ```
   B=/work/build/transom-compositor
   tools/tb dev transom-compositor env -C $B/src/transom-compositor \
     HOME=$B/home CARGO_HOME=$B/home/.cargo LC_ALL=C.UTF-8 TZ=UTC \
     SOURCE_DATE_EPOCH=<midnight UTC of the snapshot date> \
     CFLAGS=... CXXFLAGS=... LDFLAGS=...   # recipes/defaults.ini [flags]
     RUSTFLAGS="-C force-frame-pointers=yes --remap-path-prefix=$B/src/transom-compositor=/transom" \
     CARGO_PROFILE_RELEASE_STRIP=false \
     cargo build --release --locked -p transom-compositor --target-dir $B/obj-sym
   ```

2. **The disk**: `tools/tb exec bash /src/tools/allocprof/make-disk.sh`
   (`allocprof.so`, `wrap.sh` and the symbol build, in
   `~/transom-work/debug/allocprof/prof-disk.img`).
3. **The test**: `tools/allocprof/example-test.ini` (copy it to
   `~/transom-work/debug/` and set its load). From an administrator
   shell it mounts the disk, binds `wrap.sh` over
   `/usr/bin/transom-compositor` (`/etc` is read-only on the live disc,
   so `ld.so.preload` can't be used) and stops the compositor; the live
   account signs in again and its compositor starts with the profiler.
   Every 2 minutes `/tmp/allocprof.txt` gets a snapshot: the 80 call
   stacks holding the most live bytes. The test prints them at the end.
4. **Read it**: `tools/allocprof/symbolize.py SERIAL_LOG [FIRST LAST]`
   lists the stacks that grew between two snapshots, named from the
   symbol build and the libraries' unstripped builds in
   `~/transom-work/build/*/obj`.

The profiler walks frame pointers (every recipe builds with them), tracks
every allocation of the compositor and nothing in other programs, and
slows the compositor somewhat. Live bytes growing slower than the
program's size points at fragmentation; the profile of the fixed build
stayed within 2 KB over 14 minutes.

## Hands-on: VirtualBox

1. **Create the VM.** Type "Linux", version "Other Linux (64-bit)", 1 GB of
   memory or more, no disk needed.
2. **Attach the ISO.** Under Storage, attach
   `D:\apps\transom\out\transom-live.iso` to the optical drive.
3. **Choose the firmware.** System → "Enable EFI" off boots the BIOS path; on
   boots UEFI.
4. **Optional: a data disk.** Add a disk formatted ext4 with the label
   `TRANSOM-DATA`, and the live system mounts it at `/data`.

For now (step 2) the screen shows an administrator shell with no sign-in.

## Real hardware

- **Old spare PC** (specs to come): the target audience. Used from step 8 for
  drivers and step 15 for performance.
- **Spare drive:** full installs and dual-boot. Never C: or D:.

## By hand: accessibility (R14)

The VM tests can't hear speech or time key presses as a hand does. On real
hardware, with speakers, at each release:

- **Bounce keys** (Settings, Accessibility, 500 ms): a key tapped twice
  quickly types once; **slow keys** (500 ms): a tap types nothing, a key
  held half a second types.
- **The screen reader at the sign-in screen**: Windows+Ctrl+Enter there,
  Orca speaks the user list and the password box; signing in carries it
  on into the desktop.
- **Orca in Transom's programs**: Tab through Settings and File Explorer
  and hear each control's name; the taskbar and start menu by keyboard.
- **Pointer size** extra-large in a Windows program (Xwayland's cursor).

## Tests sensitive to a busy host

`jalousie-lean`'s memory hog (1.2 GB, fast, in a 2 GB VM) needs Jalousie to
unload tabs in time; with five VMs at once on a host that is busy as
well, the hog is sometimes killed for memory first. It passes alone; it
measures how quickly Jalousie reacts, so it isn't made gentler.

Others have failed once or twice in a full run and passed alone, all
waits on something slow to start with five VMs and the maintainer's own work
on the host: `jalousie-shield` and `jalousie-cookies` (a page's requests
reaching the host's log in time), `jalousie-vault`, `role-media`
(Jellyfin, a .NET program, answering within 150 s; it takes about 10 s
alone), and the
installer and hibernation tests' pixel waits. A failure of these in a full
run is rerun alone before it counts. `jalousie-new-tab-keys` used to fail
now and then at its second Ctrl+Tab (2 of 5 runs, Jalousie from before R12
too): the test's own race, explained and fixed in R12 phase 2 (below,
"Several input devices"). `update-ab` once lost its update disk
because the drive service took over 10 s to start after a reboot; its
steps now wait for the disk, as they should have.

## Several input devices

The VM's keyboard and its tablet (the pointer) are separate virtio
devices, and events sent to both close together can reach the desktop in
either order (the guest reads each device's queue on its own; on a busy
host the VM runs in bursts, and what was queued meanwhile is handed over
together). A test that holds a key while it clicks must leave a moment
between them, as a hand does, and on a busy host make sure the VM has run
in between: after the key goes down, `wait 300ms`, a round trip through
the serial console (`send echo X''Y\n`, `expect XY`) and `wait 300ms`
again; the same before the key comes up. `jalousie-new-tab-keys` sent
Ctrl down, the button down and up and Ctrl up as four QMP commands back
to back; now and then the click came first, as a plain click, and opened
the result in the same tab instead of a new one, so the only tab left was
the result and the second Ctrl+Tab stayed on it (the "flake", 2026-12-04,
about 2 runs in 5). Found from the failed run's last screenshot (one tab,
the result, its Back button lit) and reproduced every time by sending the
button before Ctrl. 300 ms gaps alone still lost the race once during a
full regression run (load average 16); with the round trips the Ctrl+click
passed in all 6 runs that reached it (R12 phase 2). (Steps that move the pointer between
the key and the click, as `explorer-drag` and `explorer-multi` do, leave
some time too, but no round trip.)

On a host that busy, `jalousie-new-tab-keys` can also fail where a search
or an address typed into Jalousie must reach the test host's server
within 20 s (steps 21, 26 and 117 in 5 of 14 runs in R12 phase 2, all
beside a full regression run or Rust builds; in two of them the VM's own
shell then took minutes to answer); rerun alone it passed. A copy of the
test that only reported late requests instead of failing found none in 3
runs.

## Diagnosing keys

`transom diag focus` (tenth update; in the desktop's Terminal, or from
SSH with the session's `DISPLAY` and `XDG_RUNTIME_DIR`) shows where the
keyboard goes, three ways that should agree: the compositor's keyboard
focus (the window, its X11 window and process; the compositor writes it to
`$XDG_RUNTIME_DIR/transom-focus.ini` at each change), XWayland's input
focus, and the active window (`_NET_ACTIVE_WINDOW`). A Windows program
focused in the first but not the other two gets no keys. Run it while
keys aren't arriving, before clicking anything. XWayland's input focus on
an unnamed window inside the focused one, of another X client (its id
has another base, such as 0xe00007 under 0x800003), is a window another
process of the program or an embedded program made there; the program
gets no keys unless that window asks for them (the R11 fix for Jalousie
with a graphics card, roadmap).

With `/run/transom-keylog` present (root makes it: `touch` and `chmod 666`),
the compositor and every Transom app write each key event and when it
came there: `compositor key KeyCode(27) Released` and `app key 19
released`, so a key that a program never saw let go shows. Delete the
file to stop. The compositor's lines end `(event time T, handled H)`:
the kernel's time stamp of the key and when the compositor handled it,
both on the monotonic clock in milliseconds. A release whose event time
is soon after its press but which was handled long after it (more than
the 500 ms repeat delay) was held up in the compositor, and the program
repeats the key: key repeat is the program's own (XWayland's for X11
programs), running until it hears of the release (R12 engine work,
roadmap). Event times far apart mean the keyboard (or the test harness)
sent the release late. `tests/vm/manual/keys-under-load.ini` types into
Jalousie with busy programs in the session and prints a summary of the
log (late releases and the longest lag).

**Typing in parallel runs**: in five or six parallel streams the
`jalousie-*` tests now and then get a letter repeated (`paaaaaage`) or a
popup takes the first keys. The VMs are starved by the host and draw on
the processor; the compositor then handles some releases more than half
a second late and XWayland repeats the key (R12 engine work, roadmap: tvm
sends each release within about 100 ms even then). Rerun such a failure
alone before it counts.

