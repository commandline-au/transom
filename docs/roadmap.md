# Transom: roadmap

Steps run in order. Each one is tested (automated tests in QEMU unless the
step says otherwise) and committed when it's finished. A step is reopened only
if a later step finds a constraint that affects it; when that happens it is
noted here with the date.

| # | Step | Done when |
|---|---|---|
| 1 | **Build system.** Arch build container, recipe format (`recipes/*.ini`, tracking Arch PKGBUILD versions/patches), source cache with checksums, build runner, QEMU test runner (serial console, QMP screenshots, key/mouse input). | A recipe builds and is checksummed reproducibly; the test runner boots a stock test kernel in QEMU under BIOS and UEFI and asserts on serial output. |
| 2 | **Bootable base.** Kernel (our config: ntsync, EEVDF, x86-64 v1, BIOS+UEFI), our Rust initramfs, base userland, image builder, EROFS + dm-verity system image, live ISO (one hybrid image for BIOS and UEFI), optional data disk. | Boots the ISO in QEMU (BIOS and UEFI) to a console from a read-only, verified image; tampering with the image is detected. |
| 3 | **transom-init and config.** PID 1, `system.ini`, service supervision, cgroups, plain-text logs, udevd, `transom` CLI (`config show`, `startup`, `ps` with origin). | Every running process is accounted for by `transom ps`; services start and stop from the INI; logs are readable. |
| 4 | **Accounts and authorisation.** Local accounts, console login, transom-authd, no sudo/su, auth log. | System changes fail without authorisation and succeed with it; every attempt is logged. |
| 5 | **Network and remote.** dhcpcd, iwd (with the D-Bus system bus), DNS, time sync, nftables default-deny, OpenSSH role. | Network up from the INI; incoming traffic blocked unless allowed; SSH works once enabled. |
| 6 | **Graphics and compositor.** Mesa + Vulkan, seatd, the Rust compositor (smithay) with XWayland, direct scan-out path. | A Wayland and an X11 client display in QEMU (virtio-gpu); screenshot tests pass. |
| 7 | **Desktop shell.** Taskbar, start menu with search, tray, notifications, snap/Alt-Tab, light/dark, secure prompt. Core apps: File Explorer, Terminal, Notepad, Task Manager. Drive letters. | The desktop is usable in QEMU; secure prompt can't be drawn over; idle RAM under 400 MB. |
| 8 | **Hardware services.** PipeWire, input devices, Bluetooth, controllers, CUPS, SANE, webcams, laptop power, multi-monitor/VRR, hybrid graphics (PRIME offload, design 4.4), the non-free firmware pack. | All pass in QEMU where emulatable; the rest go on the real-hardware checklist. |
| 9 | **Windows apps.** Wine (Proton patches) + DXVK + VKD3D-Proton, WoW64, transom-bottle with sandbox and `app.ini`, setup.exe install flow. Our WinForms apps, Privateer and Freelancer (its Windows build) in bottles. (WebView2 programs wait for the WebView2-compatible runtime, 2026-10-26 change.) | Our apps run; sandbox permissions are enforced. |
| 10 | **Gaming.** Flatpak (authd for system installs), Software app, Steam, Heroic, Game Mode, gamescope/FSR upscaling. Title compatibility list. | Steam/Heroic install and launch games in a VM; performance runs wait for real hardware (step 15). |
| 11 | **Settings app** (Rust + Slint; owner, 2026-11-19). Covers every INI section through authd. | Every setting can be changed in the UI, and the result matches the INI. |
| 12 | **Server roles.** Caddy, Jellyfin, Samba + wsdd, Freelancer server, game-server framework, resource limits, RDP for one interactive user. Server-only (headless) profile. | Each role serves clients from another VM/host; Game Mode throttles servers; headless boots without the compositor. |
| 13 | **Installer.** Disk layout (ESP/BIOS-boot, system A/B, data), GRUB install, partitioning, LUKS, Desktop/Server/Both, non-free firmware pack, Secure Boot key enrolment, NTFS/exFAT, keyboard/time zone. | Unattended and interactive installs pass in QEMU (BIOS, UEFI, encrypted). |
| 14 | **Updates.** Signed images, A/B switch, GRUB boot counting and rollback, update server, notify-only checks. | A bad update rolls back by itself; a good one sticks; unsigned images are refused. |
| 15 | **Real hardware and tuning.** Both test laptops (worst case and midrange) + spare drive; driver gaps, performance against Windows on the target titles, idle footprint, and on the midrange laptop the trade-off between features and overhead. | Hardware checklist is complete for both laptops; target titles are measured and recorded; the overhead budget is set from the midrange results. |
| 16 | **Hardening review.** Kernel lockdown, sysctls, seccomp/Landlock audit, service accounts, attack-surface review. | Review findings are fixed or documented. |
| 17 | **Sonos.** Official S2 app in a bottle, or our native controller as fallback; Samba library share. | Control rooms and play the local library. |
| 18 | **Manual and release.** `docs/index.html` user manual (quirks and limits included), licences list, ISO release on the website, source on the git host. | First public release candidate. |

## Changes to the plan

- **2026-10-18, step 2:** The A/B disk layout and GRUB install move to step 13
  (installer). Writing a bootable disk needs either a running Transom or a
  privileged build container with loop devices. Producing it with the real
  installer inside a test VM checks the path users will actually take. Step 2
  boots the live ISO instead: the same read-only, verified system image, found
  inside the ISO.
- **2026-10-18, step 5:** The D-Bus system bus moves from step 8 to step 5,
  because iwd (Wi-Fi) needs it.
- **2026-10-18, step 8:** The non-free firmware pack is built in step 8
  (hardware services), not step 13. The live ISO carries it, with a
  *without non-free firmware* boot entry (design 4.3), so the dv6 can try a
  live session with an accelerated GPU before the installer exists. Copying
  the pack to disk stays in step 13.

- **2026-10-24, step 7:** The toolkit was chosen in step 7, not step 6
  (Slint, design 6). Drive letters needed a service of their own
  (`transom-volumes`) and a sixth top-level folder, `/volumes` (design
  2.4). The graphical sign-in screen and the lock screen, not listed in the
  step, came with it: without them, accounts would sign in on a text
  console. The cursor theme (Adwaita) and fontconfig with Transom's fonts
  (Selawik, Cascadia) arrived here rather than in step 8.

- **2026-10-25, step 8:** (The NVIDIA plan here was replaced on
  2026-12-04: one branch, 580, in R12; "R12 NVIDIA driver".) The NVIDIA
  driver moves from the firmware pack in step 8 to step 15. It can't be tested without an NVIDIA GPU, and both
  branches (current and the 580 legacy branch the VN7 needs) would add
  about 700 MB to the ISO; step 15 builds and tests it on the VN7. Until
  then NVIDIA GPUs use nouveau. Network scanners (eSCL/AirScan) wait for
  curl and the CA certificates, which steps 9 and 10 need anyway; USB
  scanners work. Display, printer and Bluetooth settings pages belong to
  the Settings app (step 11); step 8 gives them `displays.ini`, CUPS and a
  Bluetooth page in quick settings. User accounts are no longer in the
  `audio`, `video`, `input` and `optical` groups: those devices go to
  whoever is at the computer (device access, `hardware.md`), and `input`
  let any program read the keyboard. Printer drivers (Gutenprint, HPLIP)
  and IPP-over-USB (ipp-usb) move to step 15's driver gaps: driverless
  network printing covers most printers since about 2013, and which
  drivers are worth their size depends on the printers actually met.

- **2026-10-25, step 9:** Step 9 is committed in four parts: Wine and
  bottles; video and sound formats (GStreamer, FFmpeg); the web view
  (WebKitGTK); then our apps in bottles and Freelancer native. Wine is
  Valve's Proton branch (proton-wine 11.0-2e, Proton's patches in it), built
  WoW64 only, so no 32-bit Linux libraries are needed. Wine's Wayland driver
  is left out, as in Proton: programs show through XWayland. Wine Mono is on
  the disc; Wine Gecko waits (design 5.1). The ISO grows from 932 MB to
  about 1240 MB. Step 6 reopened: XWayland no longer opens an abstract
  socket, which bottles may not reach (design 5.1, the sandbox).

- **2026-10-26, web engine and strategy:** the maintainer set Transom's aim as
  running people's own Windows programs unchanged (design rule 9). Step 9
  part 3 (WebKitGTK) is dropped: Transom's browser and system web view both
  use Blink (design 5.5), from a separate browser project, which also
  provides a WebView2-compatible runtime. SASFlat Studio and Quill's
  `document` control wait for that runtime; step 9 finishes without them.
  Also decided: Windows Script Host and `mshta` are left out of bottles,
  with Quill as the scripting host; bottles stay one program each by
  default, with shared bottles and brokered services across bottles added
  (design 5.1). A developer workspace on Transom (design 11) joins the
  plan; its step is placed at the next roadmap review. Transom pauses here
  while the maintainer works on other projects; an Office replacement (a
  document model for Quill) is out of scope for these decisions.

- **2026-10-27, Freelancer:** the Freelancer remake runs on Transom as its
  Windows build in a bottle, not a native Linux build: the maintainer wants one
  build of a program for both systems, which is what Transom is for (design
  rule 9), even at some cost in speed. A native build would also have
  needed libraries Transom doesn't ship (OpenAL, HarfBuzz, GTK, ICU). The
  dedicated server's form (bottle or native) is decided in step 12.
  With it, step 9 is finished: our WinForms apps, Privateer and Freelancer
  run in bottles; SASFlat Studio and Quill's `document` control wait for
  the WebView2-compatible runtime (the browser project, docs/browser.md).

- **2026-10-28, the browser:** the maintainer named Transom's browser Jalousie
  and agreed its design and build steps (docs/browser.md). It is its own
  project (`D:\apps\Jalousie`), built for Transom first; Transom gains the
  libraries, keyring, memory limits and signed update pack it needs within
  those steps. The WebView2-compatible runtime comes after Jalousie's
  fourth step, so SASFlat Studio and Quill's `document` control run sooner.

- **2026-10-29, Jalousie J1:** one page in one window with Chromium's
  sandbox on, and the libraries it needs (docs/browser.md). The live disc
  grows by about 200 MB until J8 moves the browser to its signed pack.

- **2026-10-29, Jalousie J2:** the window (docs/browser.md): tabs in the
  title bar's row, the toolbar, Transom's theme, the new tab page,
  downloads, the PDF viewer, print preview, spell check and a page's file
  chooser. Transom gained `transom-open`, `transom-pick` and minimising for
  X11 windows that draw their own title bar.

- **2026-10-30, Jalousie J3:** sessions (docs/browser.md): the last
  session's tabs at start, loading only the chosen one; history and
  bookmarks, with the address bar's suggestions; search engines and
  keywords; searches sent without cookies; the private window.

- **2026-10-30, Jalousie J4:** lean (docs/browser.md): background tabs
  frozen after five minutes and unloaded under memory pressure, the
  browser's pages first to go when memory runs out, nothing fetched ahead
  of time. The planned memory limit of its own (a cgroup) waits for the
  session cgroup change in the backlog.

- **2026-11-13, the WebView2-compatible runtime (W1-W3):** WebView2
  programs in bottles find Transom's runtime where Microsoft's would be and
  get Chromium pages in their windows, with what Quill's `document` control
  and SASFlat Studio use (docs/browser.md); both programs start and show
  their pages in bottles. The engine runs in the bottle's sandbox only (the
  maintainer's choice: bottles refuse the user namespaces Chromium's sandbox
  needs). Bottles now refuse disallowed 32-bit and x32 system calls with an
  error instead of ending the program (docs/bottles.md).

- **2026-11-14, the WebView2-compatible runtime done (W4):** Quill's
  `document` control and SASFlat Studio work in bottles, checked by the
  manual test `manual/webview-apps` (links reach Quill's script, zoom,
  print preview; SASFlat Studio runs programs, saves results and opens its
  results window). Pages' downloads go to Downloads, the zoom keys and
  Ctrl+wheel work, `CanGoBack` follows the history; the quirks left are in
  docs/browser.md.

- **2026-11-14, Jalousie J5:** the shield (docs/browser.md): ads and
  trackers blocked inside the browser with Brave's engine and uBlock
  Origin's default lists (EasyList, EasyPrivacy and its own), their places
  hidden, a per-site switch; tracking parameters taken off addresses;
  Global Privacy Control; WebRTC keeps local addresses to itself. Its test
  found Chromium asking Google's servers for the time, now switched off.

- **2026-11-14, Jalousie J6:** cookies and consent boxes (docs/browser.md):
  every site forgotten when its last tab closes unless kept (the site
  panel, or the offer after signing in), third-party cookies refused,
  consent boxes answered "reject all" unseen by DuckDuckGo's autoconsent.

- **2026-11-14, Jalousie J8:** Jalousie is part of Transom
  (docs/browser.md): Windows programs' web links open in it (the bottle's
  `xdg-open` hands them to the desktop shell, web addresses only), it is
  `xdg-open` for Linux programs, sites install as apps with their own
  window and start-menu entry, and a downloaded Windows program offers to
  install in a bottle. The start menu and taskbar now read newly installed
  apps without a new sign-in, and what the desktop shell starts gets the
  X11 display (`DISPLAY`): the shell starts before XWayland is ready, so
  X11 programs it started (Jalousie, Windows programs) found no display
  before. The browser's signed update pack moves to
  step 14, which brings signed updates. J7 (the password vault) waited for
  the maintainer (authd and the secure prompt).

- **2026-11-14, Jalousie:** sites can be forgotten when the browser closes
  instead of when their last tab does (`forget_sites =
  when-browser-closes` in `jalousie.ini`, as agreed in the design).
  Merged 2026-11-18, once `jalousie-lean`'s failures were shown to be
  main's own (below).

- **2026-11-14, X11 programs bring their own windows forward:** Smithay
  0.7, under the compositor, ignores `_NET_ACTIVE_WINDOW` (Wine sends it
  for `SetForegroundWindow`, Chromium for its windows); the compositor now
  listens for it on a second XWayland connection and honours it when the
  window with the keyboard belongs to the same process (asked of the X
  server, XRes), so a program can't take the keyboard from another
  (docs/desktop.md).

- **2026-11-18, Jalousie J7:** the password vault (docs/browser.md), with
  the maintainer's choices of the day: Jalousie saves a sign-in when asked,
  fills a saved one only when it is picked from the list under a login
  box, suggests strong passwords, and imports and exports CSV; showing,
  copying or exporting a password asks the secure prompt (once for 5
  minutes; exporting always). Its key comes from authd's new sign-in
  keyring (docs/accounts.md): wrapped with the Transom password in
  `passwords.ini`, held while the person's desktop runs, given only to
  Jalousie, and dropped when an administrator resets a forgotten password.
  Main's 19 regression tests now run in parallel on the new PC, in about
  5 minutes.

- **2026-11-18, the thrashing guard:** `jalousie-lean` failed about half
  the time on main and on the branch alike: when a program took the last
  of the memory, the computer froze (reclaiming and re-reading from disc
  without end) instead of ending something, and the 1.2 GB program never
  finished. transom-init now turns on the kernel's own guard
  (`/sys/kernel/mm/lru_gen/min_ttl_ms = 1000`): when the memory used in
  the last second can't be kept, the kernel ends the most willing process
  (Jalousie's background tab processes first) instead.
- **2026-11-18, the secure prompt's heading:** authd may give it; the
  vault's prompts say "Confirm it's you" (nothing on the system changes),
  others still "Do you want to allow this change?".

- **2026-11-18, Jalousie gives memory back sooner** (the maintainer's choice,
  for games and media): it reacts to lighter memory pressure, unloads
  every background tab at once when less than a tenth of the memory is
  left, and keeps unloading every half second while less than a fifth is
  (docs/browser.md, J4). Found by `jalousie-lean` on the new PC, where its
  test program took 1.2 GB of a 2 GB machine in one second: faster than
  the kernel reports pressure at all, so no browser can give memory back
  in time, and the kernel ended the program about half the time. The test
  program now grows at 400 MB/s, about a game loading from an SSD.

- **2026-11-18, a cgroup per program, and Jalousie's memory limit:** a
  person's session processes now sit in `session-NAME/main`, so the
  session can give cgroups inside it controllers: each program the desktop
  starts gets `app-PROGRAM` (named by `transom ps` and Task Manager), and
  Jalousie runs in its own with a memory limit (`memory_limit`, by default
  40% and at least 1 GB), unloading tabs as it nears it (docs/browser.md,
  J4). This was J4's last undone part, and is the ground Game Mode
  (step 10) needs for a game's own cgroup.

- **2026-11-18, clicks after a window closes:** when a window appeared,
  closed or was minimised under a pointer that didn't move, the window
  then under it never heard of the pointer, and clicks went nowhere until
  the mouse moved. The compositor now tells the pointer what is under it
  whenever the windows change. The tests' workaround (moving the pointer
  first) is gone.

- **2026-11-18, Game Mode (step 10, begun):** a bottled program marked as
  a game (`game = yes` in `app.ini`) turns Game Mode on while it runs, from
  the desktop of the person at the computer (transom-authd, no password):
  background services and server roles are throttled, the game's bottle
  gets the top CPU weight, background services keep to two cores on
  computers with six or more, and transom-powerd runs flat out; it ends
  with the last game. `transom game-mode` turns it on by hand
  (docs/system-ini.md, [gamemode]).

- **2026-11-18, taskbar buttons of running programs:** clicking one did
  nothing (backlog since 2026-10-29). The desktop's toolkit never noted
  the seat there when a program starts (only seats added later), and the
  taskbar's requests to raise or minimise a window must name it, so they
  were never sent. It is noted at the start now, with the clipboard's data
  device for it, which was missing for the same reason (copying from one
  of Transom's own programs to another may not have worked either).

- **2026-11-18, Flatpak (step 10):** Flatpak 1.18 with ostree, bubblewrap
  and xdg-dbus-proxy, and the libraries they need (21 new recipes: GnuPG
  for signature checks, curl, libarchive, AppStream ...), each trimmed to
  what Flatpak uses. Installing for everyone goes through transom-authd
  (`transom admin flatpak ...`; no polkit), for oneself needs nothing;
  Flathub comes set up; installs for everyone are kept on the data disk;
  the start menu shows Flatpak apps, each in a cgroup named by its ID
  (docs/flatpak.md).
- **2026-11-19, desktop portals (step 10):** xdg-desktop-portal with
  Transom's own backend, transom-portal (in the desktop's program): files
  are chosen in Transom's own dialog, apps follow light or dark, and games
  asking the usual GameMode service (`gamemoderun`, Steam's and Heroic's
  Game Mode, through the portal from Flatpak) turn Transom's Game Mode on
  (docs/flatpak.md). Still to come in step 10: the Software app, gamescope,
  Steam and Heroic on real hardware.

- **2026-11-19, gamescope (step 10):** Valve's gamescope 3.17 (with its
  submodules at the release's commits, and eight libraries it needed:
  libXtst, libXres, libXmu, libXt, libSM, libICE, libdecor, LuaJIT,
  xcb-util-wm). A bottle with `upscale = fsr` or `nis` runs its program
  inside gamescope at `render`, scaled up to the screen (docs/bottles.md).
  It can't run in the test VM (software Vulkan can't share images), so
  it waits for real hardware (step 15); GPUs without Vulkan, such as the
  worst-case laptop's, can't use it at all.

- **2026-11-19, step 10 so far:** Flatpak, desktop portals, Game Mode and
  gamescope are in, and the compatibility list is started
  (docs/compatibility.md). Left: the Software app (Rust and Slint, as the
  maintainer decided 2026-11-19), and
  Steam and Heroic, which need the internet and an account, so they are
  tried on the laptops (step 15).

- **2026-11-19, the accessibility bus:** at-spi2-core's bus launcher
  stopped at once ("Cannot get the default GSettingsSchemaSource"): Transom
  had no compiled GSettings schemas. gsettings-desktop-schemas is added and
  tbuild compiles the schemas when it builds an image, as Arch's package
  hook does. Screen readers can now find the bus.

- **2026-11-19, the Web role (step 12, begun):** Caddy 2.11 serves a folder
  (by default `C:\Users\Public\Website`), over HTTPS with a certificate
  of its own for a domain, plain HTTP otherwise; it runs as the account
  `web` in the servers group, keeping only the right to use ports below
  1024 (a new service setting, `capabilities`), and the firewall opens its
  ports while it is on (docs/roles.md). File sharing, media and game
  servers come next.

- **2026-11-19, hardening review (step 16, first pass):** transom-init now
  sets the kernel's protections that systemd's defaults set on other
  systems (links and files in shared folders, no kexec, hidden kernel
  addresses, no ICMP redirects, loose reverse-path filtering, no core
  files) and mounts securityfs; services' accounts, sandboxes and what is
  reachable from outside were reviewed (docs/hardening.md). Kernel
  lockdown waits on the maintainer (it switches off hibernation). Services can
  now be sandboxed (`readable`, `writable`: Landlock); the Web role is.

- **2026-11-19, a key left held in XWayland:** a key that closed the last
  X11 window (Ctrl+Shift+W in Jalousie) stayed down in XWayland and
  repeated into the next X11 window, which closed itself (backlog since
  2026-11-14). The window's surface went before XWayland heard that the
  keyboard had left it; the compositor now takes the keyboard off the last
  X11 window as it is unmapped, while its surface is still there, and gives
  it to the next window. While other X11 windows remain (a program's
  popups, such as Jalousie's autofill list), the keyboard stays with
  XWayland as before: moving it then left keys held in Chromium
  (`jalousie-vault`). Test: `x11-stuck-key`.

- **2026-11-19, the Server profile (step 12):** the settings the installer
  will write for a server (no desktop, its services off, roles on) boot
  with no compositor or desktop programs, keep text sign-in, and serve the
  Web role; about 250 MB in use (docs/roles.md). Test: `server-headless`.

- **2026-11-19, the maintainer's decisions:** Transom's own apps (Settings,
  Installer, Software) are Rust and Slint, and no .NET runtime ships in
  the system (Jellyfin and the Freelancer server are self-contained); file
  sharing is a read-only guest share plus opt-in per-person shares with
  their own sharing passwords; the Freelancer server runs natively as a
  role, home network only; kernel lockdown stays off (hibernation kept);
  updates are signed with a development key until the release, then with
  the maintainer's key and a spare kept apart, both trusted by every install.

- **2026-11-19, the File sharing role (step 12):** Samba 4.25 (a
  standalone file server only: no AD, LDAP, printing or Python), the Public
  folder read-only for guests and each person's folder with their own
  sharing password (`transom sharing on`; NT hashes, never of the Transom
  password), home network only (a new firewall flag for private and
  link-local addresses), sandboxed; and transom-wsd, our own WS-Discovery
  responder in Rust (wsdd2's upstream is gone, wsdd needs Python), so
  Windows' Network view shows the computer. Services gained `part_of`.
  Found on the way: init switched a service without capabilities to its
  account before joining its cgroup, so such a service couldn't start (none
  had been). Test: `role-files`.

- **2026-11-19, the Freelancer role (step 12):** the Freelancer remake's
  own server, its Linux build (self-contained .NET, made by the remake's
  build-linux-server.cmd with the maintainer's game data), installed from a
  folder (`transom admin freelancer install`), run natively as its own
  account, sandboxed, home network only, its settings in
  `[roles.freelancer]`. Its gameplay fingerprint matches the Windows game's.
  Services gained `input` (console input through a pipe; `transom admin
  service send`), the start of the game-server framework. Two fixes in the
  remake on the way: a fingerprint cache it may not write no longer ends
  the server, and console commands are logged with their answers. Test:
  `role-freelancer`.

- **2026-11-19, installing (step 13, its backend) and updates (step 14):**
  `transom admin install DISK` installs from the live disc: GPT (BIOS
  boot, EFI, TRANSOM-SYSTEM with slots A and B, TRANSOM-DATA), each file
  checked against the image's signed manifest, GRUB 2.16 for BIOS and UEFI
  (new recipes grub, e2fsprogs, dosfstools). Updates: signed manifests
  (Ed25519; development key and spare, release keys at step 18), installed
  from a folder or https:// into the spare slot (no downgrades); GRUB tries
  an update three times and falls back; Transom marks a slot good once it
  has started; `[updates]` looks at start-up when due and the desktop says
  so (never installs). Design 2.3 changed: one system partition holds both
  slots. docs/updates.md. Tests: `install-bios`, `install-uefi`,
  `update-ab`. Left for step 13: the installer's screens, LUKS, keeping
  other systems, Secure Boot keys; for step 14: an update server
  (static files on the maintainer's website, at the release).

- **2026-11-19, the Software app (step 10):** Rust and Slint, in
  transom-desktop: *Get apps* searches the repositories' AppStream lists
  itself (a repository whose list couldn't be fetched is skipped, where
  `flatpak search` failed outright) and installs for everyone; *Installed*
  lists Flatpak apps and Windows programs with Remove; *Updates* updates one
  or all; *Install a Windows program…*. New authd actions: flatpak refresh
  and update. Test: `software-app`. Step 10 now waits only on Steam and
  Heroic on real hardware (step 15).

- **2026-11-19, the Settings app (step 11):** Rust and Slint, in
  transom-desktop, drawn from a description of every setting in
  transom-config (`settings.rs`: label, help, kind, page), with a test that
  fails if a setting of system.ini isn't described; changes are applied
  together through the new `transom admin config change` (one approval,
  checked by authd as Transom will read it). Test: `settings-app`. Left:
  services' own settings (edited in system.ini), adding network interfaces
  from the app, and accounts (still `transom admin account`).

- **2026-11-19, the Media role (step 12):** Jellyfin 12.4, its own Linux
  build with its own .NET, and its ffmpeg, downloaded when asked for
  (`transom admin media install`, pinned SHA-256s; or from a folder) onto
  the data disk, unpacked with bsdtar (libarchive now builds it), run as
  its own account, sandboxed, home network only, without ICU (.NET's
  invariant mode). Test: `role-media`. Step 12 now has left: RDP and a
  general game-server framework (the Freelancer server's console pipe is
  its start).

- **2026-11-19, step 18 started: the manual and the licences list.**
  `tbuild manual` makes docs/index.html from the user-facing documents
  (15 chapters, each with its quirks and limits; follows light and dark);
  `tbuild licences live` makes docs/licences.md from the recipes (191
  packages in the image, plus what roles download when asked for). Two
  AGPL packages (Ghostscript, jbig2dec, for printing): the release must
  offer their source, as it will for everything. Left for step 18: the
  maintainer's website and git host, and the release itself.

- **2026-11-19, the installer's screens (step 13):** Install Transom (Rust
  and Slint, in the live disc's start menu only): the disk, Desktop /
  Server / Both, the computer's name and the first administrator, then one
  approval; authd writes the new system's system.ini (the Server profile
  for a server) and accounts onto its data partition. Test:
  `installer-gui`. Left for step 13: LUKS, keeping other systems,
  keyboard and time zone, Secure Boot keys, the non-free firmware choice.

- **2026-11-19, a typed R repeated after Windows+R:** the compositor
  swallows a shortcut's key release (so programs don't see half a
  shortcut), but when the shortcut opened a window that takes the keyboard
  at once (the Run box), that release went down another path and the key
  stayed on the list for good: every later R's release was swallowed, and
  programs repeated R until the next key ("Testerrrrr"). It was the
  `jalousie-vault` copy step's "rrr" under load (backlog since this
  morning). Now that path takes it off too, and the list holds key codes,
  not symbols (Shift may change in between). Key repeat is also half a
  second at 30 a second now, as Windows (it was 0.2 s). Found with a key
  log, on when /run/transom-keylog exists (testing.md). Tests:
  `keys-after-shortcut`, `installer-gui`, `jalousie-vault`.

- **2026-11-19, encrypted data (step 13):** the installer encrypts the
  data partition when asked (LUKS2, its own passphrase; recipes
  cryptsetup, device-mapper, json-c), and transom-init asks for the
  passphrase on the console when it mounts the data disk (no initramfs
  work: the system partition is the public, verified image). Test:
  `installer-luks`. Found on the way: the installer doesn't set up swap,
  so hibernation (which the maintainer keeps) still falls back to sleep;
  swap, and resume in transom-boot (unlocking first when encrypted), are
  left for step 13.

- **2026-11-19, hibernation (step 13):** the installer makes a swap
  partition (TRANSOM-SWAP, the memory's size up to 16 GiB) on unencrypted
  installs; transom-init switches it on; transom-boot names it to the
  kernel before anything is mounted, so a hibernated system comes back at
  the next start. Test: `hibernate` (a file in memory and the boot ID
  survive). Encrypted installs still sleep instead (encrypted swap with
  resume is left for step 13).

- **2026-11-19, time zone and keyboard layout (steps 11 and 13):**
  `[system] timezone` and `keyboard` (new recipe tzdata 2026f): /etc/localtime
  follows the zone from the next start, the compositor loads the layout
  (an unknown one falls back to us); both are in Settings and in a new
  Region step of the installer. Logs stay in UTC on purpose. Test:
  `region`.

- **2026-11-19, Settings: Accounts, and a way in from quick settings:**
  an Accounts page (add with a password, remove, make administrator or
  standard; each through authd, passwords over its socket), and *All
  settings* in the desktop's quick settings. Also: init-basic followed the
  defaults' line numbers. Test: `settings-accounts`.

- **2026-11-19, the network services sandboxed (step 16):** dhcpcd (its
  leases, run folder, the DNS file, /proc/sys/net) and iwd (its saved
  networks); every service facing the network is sandboxed now. Tests:
  `net-basic`, `net-ssh` and the role tests.

- **2026-11-19, system call filters for services (step 16):** `seccomp =
  strict` (refused with EPERM: mounts, kernels and modules, BPF, ptrace,
  io_uring, swap, reboot, raw I/O ...; 32-bit calls fail), on for every
  network-facing service but Wi-Fi and SSH. Step 16's first review is
  complete; what is left is real hardware (step 15) and keeping it up as
  features come. Test: `hardening`.

- **2026-11-19, game servers (step 12):** `[gameservers.NAME]` (exec,
  ports, folder, enabled, memory_max) becomes the service gs-NAME: the
  gameservers account, sandboxed to its folder, seccomp, console pipe,
  home-network ports, in the servers group; `transom admin gameserver
  install NAME FOLDER`, `transom gameservers`. Step 12 now lacks only RDP.
  Test: `gameserver`.

- **2026-11-19, encrypted systems hibernate too (step 13):** their swap
  partition is encrypted with the data's passphrase; transom-boot asks
  once (running the verified system image's own cryptsetup in a throwaway
  mount namespace, chrooted), opens the swap (resuming a saved system)
  and the data, and transom-init uses what is open. Also: `tools/tb image`
  refuses Transom packages built before their sources changed (the
  compositor and Settings had silently ignored system.ini, built before
  `seccomp` existed). Test: `hibernate-luks`.

- **2026-11-19, the non-free firmware choice (step 13):** the installer
  asks (on by default); installed systems' boot entries come in both forms
  (`nonfree` in GRUB's environment), the menu has *Transom without non-free
  firmware*, and `transom admin firmware on|off` changes it. Test:
  `install-bios` (off, then on again). Step 13 now lacks keeping other
  systems and Secure Boot keys.

- **2026-11-19, installing beside another system (step 13):** on a GPT
  disk with an EFI system partition, `transom admin install DISK --beside`
  (or the installer's *Keep what is on this disk*) puts Transom's
  partitions in the largest free stretch, GRUB in EFI/transom with its own
  firmware boot entry (written to the UEFI variables by authd itself) and
  a GRUB entry for each system on the EFI partition (Windows: W). init
  mounts efivarfs. tvm `boot = cdrom-first`. Test: `install-beside`. Step
  13 now lacks only Secure Boot keys.

- **2026-11-19, Secure Boot (step 13):** UEFI starts go Microsoft-signed
  shim (Fedora's 16.1, recipe shim-signed) → Transom-signed GRUB (all
  modules built in, SBAT grub,6) → a signed kernel image per entry (ukify:
  kernel + transom-boot + command line with the root hash; with and
  without the firmware pack) → dm-verity. transom-boot finds its slot by
  the root hash (a signed command line can't name it). Development and
  spare keys (`tbuild keygen secureboot-dev`); `transom secureboot`,
  `transom admin secureboot enroll` (MokNew/MokAuth); tvm
  `firmware = uefi-secureboot` with Microsoft's keys and `mok =`. Test:
  `secureboot`. Step 13 is complete.

- **2026-11-19, Settings: services, game servers, adding (step 11):** a
  Services page (one service at a time, each of its 22 settings described,
  the essential ones left out), game servers on Server roles, and *Add an
  interface / game server / service* (rows to fill in, written at Apply).
  The schema test now checks every service, game server and interface key
  is described. Test: `settings-sections`. Step 11 is complete (removing a
  section stays in system.ini).

- **2026-11-20, the remote desktop (step 12):** `transom-compositor --remote
  WxH` (headless.rs) runs a session drawn in software (Pixman) into a
  shared frame, with a control socket for changed rectangles and input;
  `transom-rdp serve` (IronRDP, TLS) checks the name and password with
  authd, starts the person's session with `transom-login --remote` in
  `/run/user/UID/remote`, sends changed areas as bitmaps and turns scan
  codes and pointer events into input. One person at a time; sessions
  outlive connections. Service and startup item remote-desktop, port 3389
  for the home network. Tests: `remote-headless`, `remote-desktop` (an
  IronRDP client on the host, `transom-rdpshot`). Step 12 is complete;
  left for later: NLA, sound, clipboard, resizing, Windows' own client
  tried by the maintainer.

- **2026-11-20, attack-surface test (step 16):** `attack-surface` checks a
  default desktop system: only CUPS (loopback), mDNS and the DHCP client
  listen, no setuid/setgid programs, no world-writable folder without the
  sticky bit.

- **2026-11-20, ready for real hardware (step 15 begins):**
  - **USB sticks:** the ISO written raw to a stick starts on a BIOS PC
    with USB 2 only and on a UEFI PC with Secure Boot (tvm `usb =`).
    Old BIOSes need an active partition, so the ISO's protective MBR is
    now marked active, as Ubuntu's is, and so is the installed disk's
    when installing from a BIOS start (the HP quirk).
  - **Basic graphics:** the entry now works on BIOS PCs (GRUB sets a
    VESA mode) and is on installed systems' menus too (signed
    `transom-basic.efi`).
  - **What draws the desktop:** the compositor records its renderer, and
    `transom gpus` says whether the desktop is drawn in software.
  - **Hardware report:** `transom hardware-report [--measure]` writes it
    down; pciutils and usbutils are on the disc.
  - **The hardware test disc** (`image/hwtest.ini`, recipe
    transom-hwtest, `docs/hardware-testing.md`): SSH on, and the
    developer's key signs in as root. `tools/hwtest-ssh` finds the PC on
    the home network.
  - **Settings layers:** defaults can now take drop-ins
    (`system.ini.d`).
  - **Wi-Fi:** wireless-regdb ships, so the kernel no longer keeps to the
    world rules. Quick settings has the Wi-Fi picker `network.md` had
    promised and nobody built: list, join with a password, leave, forget.
  - **Touchpads:** tapping clicks.
  - **The live disc's start menu** pins Install Transom first.
  - **Manual:** a figures feature, and a new first chapter, *Starting and
    installing* (`install-guide.md`), with pictures taken at 1366×768. The
    installer fits that screen.
  - Tests: `live-usb-bios`, `live-usb-uefi`, `live-basic-graphics`,
    `live-basic-graphics-uefi`, `hwtest-ssh`, `wifi-picker`, and
    `install-bios`, which now checks the active flag.
- **2026-11-20, first start on the HP dv6 (step 15):**
  - **The first start stopped at once** (*Attempted to kill init!
    exitcode=0x00006500*): the dv6's firmware describes a serial port with
    nothing behind it (`ttyS0`, type unknown), the command line made it the
    main console, and transom-boot's first status line failed to write and
    crashed it. transom-boot and transom-init now use the screen when the
    main console can't be written to, and a crash in either leaves its
    message on screen instead of ending process 1 (`hardware.md`, *If
    Transom stops while starting*; tests `boot-crash`, `init-crash`).
  - **The live disc mounted the PC's own disk writable** (the dv6's HP
    recovery and tools partitions). Internal disks are now read-only under
    the live disc; USB sticks stay writable (`desktop.md`, *Drive
    letters*; test `drives-live-internal`, and `drives` now uses a USB
    stick).
  - **Menus couldn't be closed by clicking beside them** on a bare desktop:
    the wallpaper is the shell's own surface, so the compositor didn't count
    the click as outside. The wallpaper now closes them itself (test
    `desktop-flyout-close`).
  - First results are under the dv6 below.
- **2026-11-20, hands-on tests on the HP dv6 (step 15):**
  - **The compositor ended after every wake from sleep**: radeon (a legacy,
    non-atomic KMS driver) refuses the first page flip after the VT switch
    sleep makes, and only an atomic driver's TestFailed reset the state.
    A failed page flip now resets it too (at most 10 times in a row), and
    the whole screen is drawn again. The half-done VT hand-over this left
    behind made the next sleep wait for ever. Test `desktop-sleep` (the VM
    passes either way; the dv6 was checked by hand).
  - **Bluetooth pairing's Yes couldn't be pressed**: the pairing agent and
    the panel shared one D-Bus connection, and the agent's wait for the
    answer held it. The agent now has its own.
  - **File Explorer didn't open folders on a double-click**: every click
    replaced the whole list. Selection now changes only the rows that
    change (test `explorer-open`).
  - **The microphone hissed and clipped**: internal microphones' boost is
    limited to +10 dB in the pipewire recipe (`hardware.md`, Sound).
  - **The installer failed with "Read-only file system"** once internal
    disks became read-only under the live disc: the new system partition
    (TRANSOM-SYSTEM) became a drive mid-install. Every TRANSOM- or TRANSOM_
    volume is now Transom's own and never a drive (found by
    `installer-luks` and `hibernate-luks` before it reached a stick).
  - A desktop's log now survives the next desktop (`desktop.old.log`), and
    `tools/hwtest-ssh` no longer warns about the live disc's new host key
    at every start.
- **2026-11-20, discovery after a late network:** `role-files` kept failing
  in full runs and passing alone. Two things were behind it. transom-wsd
  joined the WS-Discovery group once, at start: before DHCP that fails, and
  then Windows' Network view (which asks by multicast) never found the
  computer. It now joins on each network as it appears and says Hello there
  (`roles.md`). And the test probed from the host through QEMU's port
  forward, which stops working once the service sends multicast from its
  port (QEMU's user networking then shadows the forward with an outgoing
  flow): it passed only when the join had failed. The probe is now sent
  from inside the VM, unicast and multicast, and the host still fetches the
  name and workgroup over HTTP through the firewall.
- **2026-11-20, first start on the Dell Precision M4700 (step 15):** it
  started from the stick the BIOS way at the first try, every PCI device
  has a driver, and the maintainer copied about 20 GB of music from its internal
  disk to a USB drive in File Explorer while the report ran. Found:
  - **Network time never set the clock** on any PC. The time service's
    sandbox let it read `/etc`, but `/etc/resolv.conf` is a link to
    `/run/transom/resolv.conf`, and Landlock checks the file a link leads
    to, so chrony couldn't look up `pool.ntp.org`. The M4700's clock had
    gone back to 2018-11-30 (its firmware's date: the clock battery is
    probably flat) and stayed there. A sandboxed service that may read
    `/etc` may now read what its links lead to (`hardening.md`); the
    `hwtest-ssh` test checks the time servers are looked up, and failed on
    the old disc. The VMs' clocks are right from the start, so nothing
    noticed before.
  - The hardware report now warns when the clock is earlier than Transom's
    own files and says whether network time has set it.
  - Results are under the M4700 below.
- **2026-11-20, the maintainer's first use of File Explorer for real work** (on
  the M4700, copying files off before an install; and the backlog):
  - **A copy has its own window**: counting (files and size found so far),
    then percent, speed, time left and the file being copied, with Cancel.
    It goes on when File Explorer's window is closed (the program lives
    until its last window closes) and several can run at once. Before, a
    180 GB copy counted silently, then showed only a small bar in the
    status bar, and stopped if the window was closed. One file that can't
    be copied no longer stops the rest of its folder, files keep their
    modified dates, and a cancelled copy leaves no half file
    (`explorer-copy`; unit tests in `ops.rs`).
  - **A drive plugged in appears at once** in the navigation pane and This
    PC: File Explorer watches transom-volumes' list (`explorer-drives`).
  - **Properties opens at once**, counting a folder's size and files while
    it shows (before, a big folder took long enough that the click seemed
    lost).
  - **The busy pointer** (the arrow with a turning circle) after starting a
    program from the start menu, taskbar, search or Run, until its window
    appears or 7 seconds pass: the shell tells the compositor
    (`transom_shell_v1.launching`; `desktop-busy-pointer`).
  - **The navigation pane is a tree** (backlog): arrows open a folder's
    folders in place, and it opens itself down to the folder shown.
  - **A memory test on the boot menu** (backlog): memtest86+ 9.00, signed
    for Secure Boot like the kernel images (`boot-memtest-bios`,
    `boot-memtest-uefi`).
  - **Touchpad settings** (backlog): *Tap to click*, *Reverse scrolling*
    and *Pad off with mouse* (the maintainer doesn't like touchpads) in quick
    settings, per person.
- **2026-11-21, the desktop reset on the M4700** (the maintainer, late on the
  20th: a copy was lost twice). The compositor panicked: a press on a
  title bar it draws asked for the window's size while the title bar's
  state was borrowed ("RefCell already borrowed", `ssd.rs`), and with the
  compositor every program in the session ended. Any press on the title
  bar of a window that wasn't maximised did it (closing Jalousie with its
  X, dragging a window). Whether a window has a title bar is now kept
  apart from that state, so nothing asks for the borrowed state again
  (`desktop-titlebar`: drags Notepad by its title bar and closes it with
  its X; it failed on the night's stick). And the compositor now outlives
  a fault in handling one event: it logs it and carries on, ending the
  session only if faults keep coming (more than 5 in 10 seconds). A
  program that crashes takes only itself down (`desktop-titlebar` kills
  Notepad with SIGSEGV).
- **2026-11-21, the maintainer's wish list**: the pointer starts in the middle of
  the screen (it was in the top left corner; `tvm` parks it there before
  a test's first pixel check unless the test placed it); colour schemes
  (*Sienna*, Transom's own, *Raspberry*, *Mint*, *Navy*: the accent and the
  wallpaper's glow), a clear taskbar, and a picture or a folder of
  pictures (a slideshow) as the background, from File Explorer's
  right-click menu (`desktop-looks`). Brightness on screens whose driver
  doesn't know the panel's level shows as 100%, not 0% (the M4700's
  amdgpu). Settings has a **Personalise** page for all of these (colours,
  dark mode, taskbar, background picture or slideshow, touchpad; test
  `settings-personal`); `transom-settings PAGE` now opens at the page
  given (it read the wrong argument). Still wanted: more schemes
  (**Lemon and Indigo added 2026-11-21**, the maintainer's; one line each in
  `transom-config/src/schemes.rs` plus a swatch, and a check that a yellow
  accent stays readable on light backgrounds), picture fitting options.
- **2026-11-21, the USB drive "not recognised" on the M4700**: the maintainer's
  USB drive was in use when the M4700 crashed during a copy (a kernel
  panic: Transom's blue panic screen, cause unknown, as a live disc keeps
  no log across a restart), so its NTFS volume was left marked dirty. The
  kernel's ntfs3 driver refuses to write to a dirty volume, and
  transom-volumes only logged the failure, so the drive never appeared.
  It is now mounted read-only, marked `needs_check` in drives.ini, with a
  notification and a note in File Explorer's status bar saying to let
  Windows check it (`drives-ntfs-dirty`). And File Explorer's name clash
  choices now merge folders (Skip and Replace had skipped or deleted a
  whole folder), with *Skip identical files* leaving only files of the
  same size and date, so a copy cut off part-way can be finished. Still
  open: the crash itself (a way to keep the panic message on a live disc,
  and memtest86+ on the M4700).
- **2026-11-21, File Explorer copies keep the computer awake; dragging**
  (the maintainer, copying off the M4700: it slept 30 minutes into a copy
  nobody touched). The power service has a `stay-awake` request: while a
  program holds it, being idle doesn't put the computer to sleep (the
  screen still turns off; the lid and buttons still work); File Explorer
  holds it for each copy or move (`explorer-copy` checks it). And File
  Explorer has drag and drop within its window, with Windows' rules (move
  within a drive, copy to another, Ctrl copies, Shift moves), onto
  folders, drives in the navigation pane and the Recycle Bin
  (`explorer-drag`). Still to do: dragging between windows and programs
  (Wayland drag and drop, which transom-ui's windows can't start yet).
- **2026-11-21, icons in the scheme's colour** (the maintainer: the start
  button, File Explorer and Terminal stayed orange in Mint). Transom's own
  icons are recoloured from their SVGs for the accent (Sienna's oranges
  swapped for the accent and shades of it, `scheme_icons.rs`), in the
  taskbar, start menu, File Explorer and the file dialogs; the compositor
  reads the scheme too (one table, `transom-config/src/schemes.rs`), so
  Alt+Tab's highlight and its prompts' buttons follow (`desktop-looks`).
- **2026-11-21, a USB drive plugged in at start-up could be missed.**
  The regression run caught it under load (the `drives` and
  `explorer-drag` sticks sometimes had no letter): transom-volumes looked
  for drives before it listened for new ones, so a drive appearing in
  between was never mounted, nor was one still spinning up when it looked
  (it sends no event once ready). It now listens first and looks again 2,
  5 and 15 seconds after it starts. `drives`'s first check matched its own
  command line, so it never failed; it counts now.
- **Fixed 2026-11-21 (found at the M4700's first install, `install-over`):** the
  installer refuses a disk whose partitions the live disc has mounted
  read-only as drives (since 104c928 it mounts the PC's own disks), so
  installing over Windows failed with "sda is in use". The install tests
  only used blank disks. Worked around by ejecting the drives first
  (`transom eject D` ...). Fix: the installer lets go of the live
  session's /volumes mounts on the chosen disk itself (a data disk in use
  is still refused), with a test installing over a disk with an NTFS
  partition.
- **Fixed 2026-11-21 (`explorer-copy-problems`), the maintainer's: File
  Explorer's finished-copy window.** When a copy ends with problems, the list appears in the same
  window but the window keeps its size: the list and the OK button show
  only once the window is resized (it then snaps to fit). And the title
  bar's X doesn't close it once the copy has finished. To do: lay the
  finished state out again (the window grows to fit the list, or the list
  scrolls in a fixed size, with OK always visible), and make the X close
  it (it only cancels a copy in progress now).
- **2026-11-21, the M4700 installed; the first update.** Installed over
  Windows on its 256 GB SSD (unencrypted, the maintainer's choice), BIOS boot;
  it starts quickly to the sign-in. Its 1 TB data SSD (NTFS) was marked
  dirty by ntfs3 the first time the installed system opened it for
  writing (errors in it), so it came up read-only (the new safety net);
  the maintainer had copied it off and it was reformatted as ext4 ("Data",
  group users). The first update gathers: the installer letting go of the
  live drives, the finished-copy window, Lemon and Indigo, transom-boot
  mounting the installed system's partition as ext4 only (no FAT probe in
  the log), transom-volumes clearing its last run's mounts when restarted
  (a restart hid every drive), and image serials from the last commit's
  time (every build had the snapshot's serial, so no update could be
  newer). And the secure prompt asking for your own password sent an
  empty name with it, so authd refused every password ("the prompt was
  for robin, not "): found installing Quill on the first installed desktop;
  the live session only confirms and the account tests used the
  terminal's prompt (`desktop-signin` now approves a change with robin's
  password). And at 125% (the M4700's scale; every test ran at 100%),
  nothing in the right-hand fifth of the screen could be clicked in an X11
  program: XWayland read the screens' size before the compositor set its
  scale, so its screen stayed 1536 pixels wide on the 1920 panel and the
  pointer stopped at that edge (Jalousie's window and menu buttons). The
  sizes are sent to XWayland again whenever its scale is set (`x11-scale`,
  a new 125% test disk). The taskbar's right-click menu crashed the shell
  at 125% (it measured the screen in physical pixels, placing the menu
  below it with a negative height; `x11-scale` right-clicks it). And
  /etc/machine-id (and resolv.conf), links into /run, were missing inside
  bottles, whose /run is their own: a portable program never started
  (`win-basic` reads both inside a bottle). Jalousie's taskbar icon takes
  the scheme's accent.
- **Second update, done: Photos, a picture viewer of Transom's own (agreed
  with the maintainer, 2026-11-21; `photos`).** Not yet: rotating a JPEG
  without re-compressing it. Double-clicking a picture opens it (as Windows'
  Photos): next and previous in the folder, zoom and fit, full screen,
  delete, *Set as desktop background*; PNG, JPEG (its orientation tag
  honoured), GIF (animated ones play), BMP and WebP. Light editing only:
  rotate and flip (JPEGs without re-compressing where possible), crop
  (free, 1:1, 4:3, 16:9), resize (pixels or per cent, proportions kept),
  save as a copy by default, convert between those formats (JPEG quality
  chosen). Not an image editor: layers, painting, filters and retouching
  are left to Flatpak apps (Pinta, the closest to Paint.NET; Krita; GIMP),
  as videos are left to VLC, mpv or Celluloid. HEIC isn't read (patents).
- **Second update, done: check and repair drives without Windows (agreed
  with the maintainer, 2026-11-21; `drives-ntfs-dirty` repairs its drive).** An NTFS drive marked dirty needed Windows'
  chkdsk, and on the M4700 there was no Windows left. ntfsprogs-plus's
  `ntfsck` (a fork of ntfs-3g's tools by the newer NTFS driver's
  maintainer; checks and repairs, scanning the whole volume; packaged by
  Debian) does it, except replaying the journal: a volume Windows left
  half-closed (fast start-up, hibernation) is still for Windows. File
  Explorer: a drive's *Check and repair…* (secure prompt; the drive is let
  go of, checked look-only first with what was found shown, repaired on
  approval, mounted writable again), also from the "needs checking"
  notification (*Check now*); the same for FAT (`fsck.fat`), exFAT
  (`fsck.exfat`, exfatprogs) and ext4 (`e2fsck`). Never on an open drive.
- **Second update, done: Windows programs' file types (found 2026-11-21
  with Quill on the M4700; `win-filetypes`).** A bottled program that registers its file types
  (Quill: `.qll`, ProgID Quill.Script, verbs Run, Edit with qupid, Check
  for errors) writes them to its bottle's registry, which Transom never
  reads: double-clicking a .qll did nothing and File Explorer had no
  Edit with qupid. transom-bottle reads the bottle's `Software\Classes`
  (HKCU per person, HKLM for everyone) after installing and after each run
  (Wine flushes its registry on exit), and lists each extension's
  program and verbs; File Explorer and transom-open open a file with its
  default verb in the bottle (the path given as the bottle sees it) and
  show the other verbs on right-click under the program's name. With it,
  File Explorer's *Open with…* for any file.
- **For the update path itself (found 2026-11-21; settled: the text
  console, documented in `updates.md`):** the first update
  fixed the secure prompt that installing an update asks through, so it
  could only be installed over SSH (as root) on the test image. A way
  round a broken prompt for later releases: a recovery entry in GRUB's
  menu that installs an update from a drive, or a text-mode prompt.
- **Second update, found on the M4700 after the first (2026-11-21):**
  Quill's document control failed in every script ("Specified cast is not
  valid"): the WebView2 runtime answered up to ICoreWebView2_3, and .NET's
  CoreWebView2.Profile asks for ICoreWebView2_13; the runtime now answers
  _4 to _13 with a profile (its colour scheme applied to the page;
  `webview-pages` asks for it). Menus of Windows programs couldn't be
  clicked (NoteTab, Wine's Notepad): the compositor gave the keyboard to
  the menu (override-redirect) on the press, so the program closed it
  before the release; pop-ups take no focus now (`win-menus`). An ejected
  USB stick came back when another drive was ejected: Eject deleted only
  the disk, and the USB device was found again; it switches the USB
  device off now (`drives` checks it is gone). Pinned taskbar apps can be
  dragged to reorder; C: has an arrow (Users, Programs, Config); the
  slideshow's folder is chosen with the dialog's folder mode (it asked for
  a picture); a bottle's other windowed programs get start-menu entries
  (qupid); `transom admin update install` takes drive-letter paths.
- **Done in the second update (`jalousie-websites`):**
  Jalousie's own accent (its new-tab logo and highlights stay orange; it
  would read the scheme from desktop.ini); and websites' colours: Jalousie
  tells pages the person prefers dark when Transom is dark, and sites with
  a half-done dark mode come out hard to read. The maintainer prefers pages as
  their sites design them: a setting *Websites: as designed (light) /
  follow Transom's dark mode*, as designed by default, needing the pages'
  colour scheme set apart from Jalousie's own (Chromium sets both
  together).
- **Third update, done (2026-11-23):** `file://` update sources; a text
  sign-in on Ctrl+Alt+F2 (`console-tty2`); a second program joins a
  running bottle (qupid beside Quill; the start lock and the namespace
  join were both broken), Quill's WebView2 engine ends with its program;
  File Explorer drags a whole selection and its tree follows the folder
  (`explorer-multi`).
- **Fourth update, done (2026-11-23):** bottles start in 1.6 s, not 16
  (SDL's and wineusb's look through every USB device); a click reaches what
  is under a still pointer (`click-still-pointer`); pinning to Start from
  search and All apps (`start-pin`); the Morello scheme.
- **Fifth update (2026-11-23/24, the maintainer's requests that evening):**
  C: checked at start-up and Check and repair at next restart, every drive
  closed at shutdown (`data-check`); Properties for C: in the tree;
  Windows programs run where they are, without installing, each in a light
  bottle of its own (`win-portable`); Uninstall from the start menu, refused
  while the program runs (`win-filetypes`); picture thumbnails and a `.qll`
  icon (`explorer-thumbs`); X11 windows' own icons in their title bars;
  **Quill for Transom** in the image (quill.md: native, Avalonia, NativeAOT,
  from Quill's repository; `quill`), with `.qll` Transom's and the
  migration from Windows Quill. Next: qupid's native version (the maintainer's
  order: Quill first, qupid next), then Windows Quill can be uninstalled.
- **Remote desktop follow-ups** (2026-11-20, `remote.md`): a sign-in
  screen inside the remote desktop (the greeter, drawn headless) for
  clients that connect without a saved password, which Windows' Remote
  Desktop Connection does unless told to save it; sound and clipboard
  (IronRDP has both); resizing with the client's window; a clean picture
  once RemoteFX's lossy one stops changing. Needs the maintainer: trying
  Windows' own client against a Transom PC.

- **Sixth update (2026-11-24, the maintainer's testing that day):** **qupid
  for Transom**, native (quill.md; `qupid`), with Windows qupid's settings
  brought over, Edit with qupid and `.sl3` databases opening in it; Quill
  for Transom's zoom bar (remembered), editable grids, and Enter beside a
  document control; keys and clicks reaching games whose window lost the
  keyboard to a short-lived Wine window (Starsworn; manual/starsworn-input,
  desktop.md Windows); portable programs' first start no longer dying with
  its Terminal, and errors said; the freedesktop file-type database
  (shared-mime-info: LibreOffice's documents open; `open-types`); tray
  icons of closed programs gone; the tray shows Ethernet when both are
  connected; and the security and stability review's safe fixes
  (security-review.md, with the list left for the maintainer).
- **Seventh update (2026-11-25, overnight):** clicks no longer lost after
  a program's tooltip shows (qupid's Run button; Windows programs'
  toolbar buttons needing several clicks: the compositor made the tooltip
  the active window; `qupid-button`); qupid's AI connections (Windows
  qupid's MCP server; `qupid-ai`); a program started just as the last one in its
  bottle ended is no longer killed with the bottle; the desktop's
  right-click menu (Display settings, Personalise, Open in Terminal);
  Settings > Display (screens dragged into place, scale, main display;
  applied at once; `desktop-menu`); folder pickers for Flatpak apps
  (Steam's library on D:; `doc-portal`); a Drives box for Flatpak apps in
  Software; and the maintainer's five security decisions (security-review.md:
  a removed account's programs end, Linux USB drives wait to be opened
  the first time, the data disk only on the system's disk, the vault key
  and secure prompt by how programs were started, a 1 GB thumbnail
  limit; `auth-accounts`, `drives-linux`).
- **Eighth update (2026-11-25, under way):** keys go to the focused window
  wherever the pointer rests, and a click in an embedded page (a Quill
  document page, a WebView2 program's page) gives that page the keyboard
  (Transom's XWayland patch again, with the compositor's click check;
  `quill`, `quill-page-keys`, `webview-pages`); Quill's background tasks
  end with their master on Linux too (Quill ecddeef); Settings > Display
  offers each screen's modes (resolution, refresh rate), applied at once
  and put back after 15 s unless kept, and a new main display applies at
  once (the taskbar and the desktop's own surfaces move; `display-modes`,
  `display-main`); the compositor no longer stops at start-up when the
  primary GPU can't draw (QEMU's virtio-vga without 3D: it draws with the
  display's own node); the start menu's pinned tiles are centred, and
  each tile's icon (and Explorer's large icons) sits over its name;
  **Quill Server Pages** (qsp.md; Quill 53013ea, 9fedc79, e061ad8):
  `.qsp` pages run by quill-pages behind Caddy, with request, response,
  session, server and members, each site's App_Data/site.sl3, and the
  ready-made blog and board (`transom web new-site`; `role-qsp`). tbuild
  counts a package stale when its recipe changed after it was built (an
  image took Quill's previous build).
- **Eighth update, more (2026-11-25):** the memory test on an installed
  system's boot menu (each slot brings its own entries, `menu.cfg`; an
  older menu is written again once by the update, keeping its other
  systems; `install-memtest`); a pointer speed for mice and touchpads
  (Personalise); the desktop follows a changed `[power]` setting
  without signing in again (`sleep_after = never` set over SSH on the
  maintainer's HP still let it sleep).
- **Left for later** (2026-11-25): Quill Server Pages on the internet
  (form tokens, sign-in limits, secure cookies) and file uploads;
  hidden and enterprise Wi-Fi networks (iwd's own access point can't be
  hidden, so they need a real network to test); refreshing the EFI
  partition's shim and GRUB on updates (a bad file there stops both slots:
  it needs its own careful design); Steam's menus closing at once (not
  seen since the sixth update; the maintainer to check).
- **Ninth update, to do** (the maintainer, 2026-11-26): the lock screen after
  waking from sleep and the administrator password prompt show the
  default accent (Sienna), not the colour the person chose in
  Personalise; they should follow it like the rest of the desktop. The
  maintainer hasn't tried Quill Server Pages yet (eighth update).
  **Power settings don't take effect** (the maintainer, 2026-11-26): on the
  M4700 the lid set to *Do nothing* in Settings still put it to sleep, and
  the HP set never to sleep still slept. Found so far: `transom-powerd`
  reads `[power]` once when it starts (`main.rs`, `Config::load`), and
  nothing restarts it or tells it to read again after a change, so the lid
  and power button follow the settings of the last start. The lid also has
  three settings (on battery, plugged in, with a screen): a laptop on its
  charger uses *plugged in*. To do: powerd reads `[power]` again on each
  change (or Settings restarts it), Settings makes the three lid choices
  clear, and every power setting gets a test that changes it on a running
  system (lid, power button, sleep after, screen off) and checks it is
  obeyed. The HP still runs the live disc of 24 Nov, older than the eighth
  update's fix for `sleep_after` while signed in: check again on an
  installed eighth update.
  **The compositor leaks** (the maintainer saw memory climb; sampled over
  SSH on 2026-11-26, `~/transom-work/probes/mem-sample.sh`): on both the
  HP and the M4700 `transom-compositor` grows steadily (HP 219 -> 239 MB
  in 2.5 h, about 8 MB an hour, with Task Manager open and redrawing every
  second; M4700 about 4.6 MB an hour) while every other program stays flat.
  To find with a desktop soak (a window redrawing often, for hours) and fix
  in the ninth update. The sampler's full run (26-28 Nov, still the eighth
  update, machines mostly left alone): flat. HP 42 h, compositor 66 -> 68
  MB, memory available 5,417 -> 5,409 MB; M4700 45 h after a restart,
  compositor 82 MB throughout, available 31,194 -> 31,180 MB; no other
  program, kernel cache, open-file count or zombie grew on either. So the
  leak needs redrawing (as with Task Manager open), not time alone. To do
  after the ninth update is installed: sample again with Task Manager open
  for a few hours to confirm its fix on real hardware. **Confirmed fixed**
  (2026-11-28 14:05 to 2026-11-29 08:50, ninth update, Task Manager open
  on its Performance tab): HP compositor 55 -> 86 MB as Task Manager
  opened, then exactly 85,608 kB for all 37 samples over 18 h; M4700
  96,100 -> 96,480 kB in the first hour, then flat for 18 h.
  **Keys stopped reaching Starsworn** (the maintainer, 2026-11-26, on the
  M4700 with the eighth update, serial 1795569886, after 22 hours up):
  no keyboard commands or typing reached the game, though the eighth
  update's fix (keys to the focused window, `x11focus.rs`) worked before.
  The session log shows nothing new around it (only the usual X11
  ReparentWindow errors) apart from libinput's "event processing lagging"
  notes (up to 1.2 s, around waking). No tool on the system shows X11 focus
  (no xprop), so it couldn't be looked at while it happened. To do: a
  `transom diag focus` command (the compositor's keyboard focus, the X11
  input focus and the active window), so the next time can be caught
  with the game still open; reproduce in a desktop soak with a Wine game
  over many hours (it may share a cause with the compositor's growth).
  **Found the same day** (live, over SSH, with small X tools in
  `~/transom-work/debug/xfocus`): it isn't the long session (it happens in
  a fresh sign-in too). The keys reach XWayland and the X focus starts on
  the game, whose window is "globally active" (input hint false,
  WM_TAKE_FOCUS: Wine activates its window only when the window manager
  offers focus that way). The first click inside the game runs the eighth
  update's `x11focus::click`: `embedded_under_pointer` takes Wine's own
  rendering window (its OpenGL/Vulkan client window, made over Wine's
  second X connection, so another client's resource base) for an embedded
  window of another program and moves the X focus onto it. Wine's main
  window loses focus, Wine stops being the active window and drops every
  key; setting the X focus back doesn't help (Wine waits for
  WM_TAKE_FOCUS). Fix: count a window as embedded only when its client is
  another process (X-Resource client ids, x11rb `res`), and a test that
  clicks inside a Wine game and checks keys still arrive. Until then:
  keyboard only, no click inside the game.
  **No session bus after signing out and in again** (the same day, on
  the M4700): LibreOffice (Flatpak) didn't start, from a file or the start
  menu. The session's dbus-daemon wasn't running: `start_session_bus`
  (compositor, `shell/manage.rs`) skips starting it when the socket
  (`/run/user/UID/bus`) exists, and the previous session's dbus-daemon,
  stopped at sign-out, left its socket behind; so everything needing the
  bus (Flatpak's document portal, settings portal, PipeWire's portal
  module, notifications) found "Connection refused". A restart clears it
  (`/run` is in memory). Fix: start the bus unless something answers on
  the socket (remove a dead one), and remove it at sign-out; a test that
  signs out, signs in and opens a Flatpak app.
  **A USB controller that fails to start** (the HP, 2026-11-26 evening):
  after a restart its front USB 3.0 controller (TI TUSB73x0, 02:00.0)
  didn't start ("xHCI HW did not halt", "Host halt failed, -110", probe
  failed), so the keyboard and mouse on its front ports were dead; a reset
  over SSH (`echo 1 > /sys/bus/pci/devices/0000:02:00.0/reset`, remove,
  rescan) brought it back with the receiver. A restart keeps the chip
  powered; a full power-off resets it. To do: at boot, a USB controller
  whose driver failed with -110 is reset and probed again (a few tries),
  logged, so nobody is left without a keyboard.
  **Alt+Tab over a full-screen X game** (the same day): choosing File
  Explorer moved the keyboard to it but didn't show it: the full-screen
  game stayed on top.
- **Ninth update, done** (2026-11-26/27, each with a test): the compositor's
  leak: Slint's `show()` keeps a strong reference to a view until `hide()`,
  which the compositor's `Ui` never called, so every lock screen (a
  full-screen buffer: the HP's 8104 KB steps), secure prompt, Alt+Tab
  switcher and closed window's title bar stayed in memory (`Ui` hides on
  drop; unit test checks a closed view is freed); also one lock-screen
  clock timer per showing. Starsworn's keys: a child window of the same
  process (X-Resource client PIDs) isn't an embedded program
  (`win-graphics`: click inside a Wine Direct3D window, then a key arrives).
  The session bus: started unless something answers on the socket (a dead
  one is removed), and the socket removed at sign-out (`session-bus`).
  Power settings: powerd reads `[power]` again when system.ini changes
  (`hw-power`: the power button set to do nothing on a running system);
  the three lid settings' descriptions say which applies when. Alt+Tab
  over a full-screen window: the full-screen window is drawn alone only
  while it is the top window (`jalousie-window`). The lock screen's glow
  and picture ring and the secure prompt's title band follow the accent.
  A USB controller left without a driver at start is reset and probed
  again (`usb-recover`, `init-basic`).
  **Seen while testing it, to look at:** a Wine window started from a
  terminal gets keys only after a click (the test window in the VM, with
  three seconds' wait); the X focus probably isn't offered to it at map
  (WM_TAKE_FOCUS). Programs started from the desktop weren't affected on
  the M4700. **Looked at the same night** (WINEDEBUG=+event in the VM):
  Wine accepts the first offer (WM_TAKE_FOCUS at map, foreground = the
  window, then FocusIn), so the offer isn't lost; afterwards Wine's
  foreground becomes its desktop window (0x10020) and keys go nowhere,
  and offering the focus again 0.4 and 1.5 s after the map didn't bring
  them back (tried and reverted). Next: find what takes Wine's foreground
  after the map (the compositor's configure that centres the window? the
  Direct3D child window?), with +event,+win in the trace.
- **Tenth update, to do** (the maintainer, 2026-11-28; with Jalousie's reader
  mode, done 2026-11-26, `browser.md`). Both in File Explorer, our own
  design (an old Windows disk-usage tool was shown only as an example of
  the kind of information):
  - **A tidier Properties sheet with a space ring.** Today it is lines of
    text. It becomes an icon, label/value rows and, for a drive, a ring
    chart of used and free space with the figures beside it (Slint paths:
    arcs), in the scheme's accent. Folder and file sheets get the same
    layout. Test: a screenshot check of a drive's sheet in the VM.
  - **Show folder sizes**, on the right-click menu of a drive, a folder
    and a folder's empty space; not in Properties, since a scan can take
    a long time. It opens its own window that scans in the background,
    biggest first, results filling in as it goes, with Cancel and Rescan.
    Two views of the same scan: a **tree** (size, a bar for the share of
    the folder above, files, last changed; folders open in place) and a
    **map** (each folder and file a rectangle sized by its share, nested
    and coloured by folder or type; click to go down, back to go up). Right
    click on an entry: open in File Explorer, Properties, send to the
    Recycle Bin. Counts right: a file with several names (hard links)
    once, shortcuts (symlinks) not followed, the scan stays on its drive,
    *size* and *size on disk* (allocated blocks, so sparse files show what
    they really take), and folders it may not read are marked rather than
    left out silently. Tests: unit tests of the counting (hard links,
    symlink loops, sparse files, unreadable folders) and a VM test that
    opens the window from the menu and checks the biggest folder comes
    first in both views.
  - **Keys reach a Windows program without a click first** (the
    maintainer, 2026-11-28; seen while testing the ninth update, above):
    find what takes Wine's foreground after the map and fix it, with a VM
    test that types into a freshly started bottle program with no click.
  - **`transom diag focus`**: which window has the compositor's keyboard
    focus, the X11 input focus and the active window, so a "keys stopped"
    moment (Starsworn after 22 hours, above) can be looked at while it
    happens.
  - **A click right after the secure prompt closes** (below): with the
    focus work above.
  - **A desktop soak**: hours of a window redrawing often (Task Manager)
    and a Wine game, sampled like the server soak, as a repeatable check
    of the ninth update's compositor fix (confirmed by hand on the HP and
    M4700, above); in the VM, and on the dv6 (free for tests
    over SSH since 2026-11-28, on the ninth update, set never to sleep).
  - ~~The server's unreclaimable kernel memory~~: not needed. The second
    24 h soak (2026-11-28/29) ended with SUnreclaim 128 MB, and 34 MB
    after dropping the kernel's caches (below its 57 MB start); the big
    caches were dentries (1.1 GB) and `kmalloc-rcl-96` (0.3 GB), both
    reclaimable. StepHub was flat (0 errors in 140,916 requests, speed
    steady); the run's only "grows" line was 37 MB of program memory,
    mostly StepHub's server, 197 -> 210 MB over 19 h (a Step matter, on
    its backlog).
  - ~~The memory test on an installed system's boot menu~~: already done
    in the eighth update (`install-memtest`); the backlog entry was stale.
  - **A Touchpad page in Settings**: pointer speed and two-finger tap,
    with tapping and reversed scrolling (quick settings has those two).
  - **Copy as path** (the maintainer, 2026-11-28): on the right-click menu
    of drives, folders and files (and Ctrl+Shift+C), as in Windows: the
    full Windows-style path, in double quotes, goes to the clipboard (one
    line each when several are chosen), ready to paste into Notepad, a
    terminal or a chat. Test: the VM copies a file's path and pastes it.
  - **Task Manager's graphs fill their boxes** (the maintainer,
    2026-11-28, on the HP and M4700): on the Performance tab each graph
    sits in the middle of its box with undrawn strips at the left and
    right. Likely cause: the line and fill are drawn on a 100 x 100 grid
    (`viewbox-width`/`viewbox-height: 100`), which is scaled evenly to the
    box's height and centred, so a box wider than it is tall leaves gaps.
    Fix: stretch the grid to the box (or draw in the box's own units).
    Test: a screenshot check that the graph reaches both edges at a wide
    and a narrow window size.
- **Tenth update, progress** (2026-11-29, each with a test; the list
  above stays as it was asked for):
  - **Built 2026-11-30, serial 1796012103**, on the USB stick's staging
    folder with the hwtest ISO (the ninth kept as `.previous`); installed
    nowhere yet. Its compositor is byte for byte the one the 3 h soak and
    the full regression ran (rebuilt after the last source change and
    compared).
  - Done: Task Manager's graphs (Slint's `Path` keeps its grid square
    unless `fit: fill`; `taskmgr-graphs`); the Properties sheet with icon,
    rows and a drive's space ring, Copy as path, Show folder sizes with
    tree and map (`explorer-tenth`; the counting has unit tests: hard
    links, link loops, sparse files, unreadable folders); partitions
    Windows gives no letter get none, BitLocker volumes listed as locked,
    and blkid's escaped labels (`System\ Reserved`, any label with a
    space) read right (`drives-windows`); the hardware report asks for an
    administrator and marks devices that need no driver (`hw-report`);
    `transom diag focus` (`diag-focus`); a Mouse and touchpad page in
    Settings with *Tap with two fingers to right-click* (a VM has no
    touchpad: checked by screenshot); `tools/desktop-soak.sh` (written,
    not run yet).
  - **Keys reach a Windows program without a click**, and **the click
    right after the secure prompt** (`win-keys`; `jalousie-vault` without
    its workaround): one cause, found with `transom diag focus`. Smithay's
    window manager writes the root's `_NET_ACTIVE_WINDOW` at every focus
    change with the window the focus event came on, always the root; Wine
    follows that property, took its desktop window (the root) as the
    foreground and dropped every key until a click activated its window
    again. The compositor now watches the property over its own X
    connection and puts back the program's window holding the X focus
    (the window with WM_STATE, not smithay's frame). Already fixed in
    smithay's master (2026-10-06: `a6a3fa4192` "xwm: align
    _NET_ACTIVE_WINDOW clear with xserver behavior", with `f94618d91a`,
    `1fcc4850af`, `deede70912`), but in no release yet (the newest is
    0.7.0, which Transom uses): drop the watcher (`x11focus.rs`,
    `watch_active`) when moving to a release that has it, keeping
    `win-keys`. Replaced on 2026-12-12 (R14 patch 3): the watcher left a
    moment with the root named, and a full-screen game just shown was
    deactivated and minimised itself (EVE Online, Anno 2070). Smithay no
    longer writes the property at X focus events (TRANSOM-PATCHES.md) and
    the compositor names the window its keyboard is on
    (`x11focus::name_active`); upstream's change replaces that patch when
    moving to a release with it, keeping `win-keys` and
    `win-game-start`.
  - **WM_STATE as Wine expects it** (2026-12-13, R14 patch 4; C&C
    Remastered under the taskbar without its cursor). Smithay never
    removed `WM_STATE` when a program unmapped its window, so Wine,
    waiting for it, never showed that window again; and a window mapped
    asking for IconicState was shown, so Wine kept it minimised for good.
    Both are fixed (TRANSOM-PATCHES.md; `shell/x11.rs`, a window shown
    minimised starts on the taskbar). Check when moving to a smithay
    release that upstream does the same, keeping `win-game-iconic`.
  - **The cursor picture's frame callback; no jump at a click under
    XWayland's lock** (2026-12-14, R14 patch 5; C&C Remastered without its
    cursor, ETS2's clicks off its cursor). The compositor drew a program's
    cursor picture but never sent that surface its frame callback, and
    XWayland waits for it before sending the next picture: the first one
    after the pointer came onto a window stayed. And at each click the
    compositor gave the pointer's place again, to keep the focus right;
    under XWayland's warp emulation that moved XWayland's pointer to the
    desktop's, a jump a game that re-centres the pointer took for a move.
    Both fixed (`state.rs` post_repaint, `input_handler.rs`
    on_pointer_button; `x11-cursor-later`, `x11-warp-centre`).
  - **The desktop soak found a compositor leak: X11 windows** (2026-11-29).
    The first runs went silent after 30 minutes: the idle VM slept, as
    designed (`sleep_after`); the soak now sets the screens never to go
    off and the VM never to sleep. The first full 3 h run then passed
    everything but the compositor, 113 -> 288 MB in a straight line
    (about 1 MB a minute, no plateau). Runs leaving one load out: flat
    with no windows opening and closing (Vulkan and Task Manager
    redrawing all the time), growing without the Vulkan window; then
    20-minute runs of fast churn: Wayland windows flat (varying), X11
    windows 122 -> 213 MB (about 650 KB a window), a Wine program
    122 -> 184 MB, all on the compositor's heap. Cause: smithay 0.7.0's
    xwayland shell kept every X11 window's `wl_surface` in its
    `by_serial` map for good, and with it the multi-GPU renderer's
    cached textures of that surface. Both fixed in smithay's master but
    in no release: `src/third-party/smithay` is 0.7.0 with those and five
    more leak fixes from master (clipboard devices of exited programs,
    DRM timeline syncobjs, error paths in the GL renderer, caches on a
    second GPU), through `[patch.crates-io]`;
    `src/third-party/smithay/TRANSOM-PATCHES.md` lists them and when to
    drop the copy. After: X11 churn 114 -> 117 MB, Wine flat. The
    server soaks never showed it: a server has no compositor.
  - **A second leak, in that very fix** (2026-11-30). The next 3 h run
    still grew 0.8 MB a minute. Runs beside a presenting Vulkan window:
    Alt+Tab between it and Task Manager 3 MB a minute, the Vulkan window
    merely covered 0.4 MB a minute, Wayland windows alone flat. A heap
    profiler loaded into the session compositor in the VM (an
    `LD_PRELOAD` library walking frame pointers, with a symbol build of
    the compositor) named it: upstream's 253c1545 adds a destruction hook
    in a branch that runs at every commit of a paired X11 surface (the
    pending serial is never cleared), so each frame left one more hook.
    Smithay's master has the same code. Fixed in the copy (the hook once
    per surface; TRANSOM-PATCHES.md); the compositor's own X connection
    also reads off the X errors that piled up in its queue. After:
    Alt+Tab 117 -> 118 MB, covered flat to the kilobyte, Wayland churn
    beside it varying 125-128 MB. Reported upstream: smithay issue
    #2310 (2026-11-30).
  - **The full 3 h desktop soak on this build passed** (2026-11-30, 100
    samples): the compositor's median 121.9, 122.6 and 123.4 MB in the
    three hours, its lowest 118.2 MB in both the second and the third,
    118 MB at the end; its open files 68 throughout; no zombies; memory
    available 2434 MB at the start, 2368 MB at the end (kernel caches).
    The full regression on the same image: 129 of 131 at once, the other
    two passing when run alone (`jalousie-cookies` once in six alone; see
    below).
  - Left: the same load on the dv6 (Radeon) over SSH.
- **2026-12-01, Jalousie J9: the camera and microphone** (the maintainer's
  go-ahead; `browser.md`, J9). Video calls ran without either: Jalousie
  answered no permission request, and CEF refused. Now a page's
  getUserMedia brings Jalousie's own question (Allow, Block, "Remember for
  this site"), only for secure pages, one per tab, worked by keyboard;
  remembered answers per origin in `jalousie.ini`, listed on a new settings
  page (`jalousie://settings/`) where they can be removed; private windows
  save nothing and use no remembered Allow. Screen sharing
  (getDisplayMedia) stays refused, unasked (CEF's Alloy style would hand a
  page a screen track with no picker). Chromium's devices: the camera
  needed nothing (V4L2; its capture service has no sandbox on Linux), but
  Transom lacked libpulse, so Chromium recorded through ALSA with no
  microphone names: new `libpulse` recipe (the client library, no
  daemon), a run dependency of `jalousie`. Test: `jalousie-media` (QEMU's
  HD Audio microphone, silent; a PipeWire tone source for real samples;
  the kernel's vivid driver as the webcam).
  - **For the next update** (not built; the maintainer tests on real
    hardware): the new `jalousie` (J9) and `libpulse` packages. To check
    there: a USB webcam (and a laptop's built-in UVC camera) in a call
    site's preview (meet.jit.si works without an account), the built-in
    and a USB or headset microphone with the site's level meter moving,
    the device names in the site's settings, switching microphones in the
    site, and a call with a background tab using the camera for some
    minutes. The dv6 and the M4700 have built-in webcams and microphones.
- **2026-12-01/02, eleventh update (R11) work: printing and scanning**
  (the maintainer's four items, then Print to PDF; `hardware.md`, Printing
  and Scanning). Not built into an update yet; VM images only.
  - **No dead launchers.** CUPS's "Manage Printing" (`htmlview
    http://localhost:631/`: neither the program nor the web interface is in
    Transom) is dropped in the cups recipe. A sweep of every desktop entry
    the image installs found one more: Wine's own (`wine start /unix`,
    hidden, but the default for .exe files to anything asking freedesktop's
    associations, which would run a program outside any bottle), dropped in
    the wine recipe. The rest start programs that are there (Xwayland's is
    hidden, at-spi's autostart entry is GNOME-only and Transom runs no
    autostart). `tbuild image` refuses an entry whose program (Exec,
    TryExec) isn't in the image, or that opens CUPS's web interface or runs
    Wine outside a bottle (unit test); `desktop-menu` checks the start
    menu's entries in the VM.
  - **Network scanners**: new recipe sane-airscan 0.99.38 (eSCL and WSD;
    Arch's hash; GPL-2.0-or-later WITH SANE-exception AND MIT), Transom's
    airscan.conf, scanners added by hand in `/config/sane/airscan.d`. The
    firewall lets WS-Discovery answers in from the home network while
    discovery is on (udp from port 3702). Found on the way: nft refuses a
    whole rules file when a comment passes 128 bytes, which the first
    wording of that rule did (the firewall stayed unloaded); comments are
    now cut to fit, with a unit test.
  - **Scan** (`transom-scan`, in transom-desktop): scanner, glass or
    feeder, colour or greyscale, resolution, preview, scan; PDF (a feeder's
    pages in one), JPEG or PNG into Documents or Pictures. Scanning is
    SANE's scanimage; the PDF is written by Scan (JPEG pages).
  - **TWAIN in bottles**: Wine is built with sane.ds. Bottles get USB
    scanners SANE matched and, with the network, a system bus carrying only
    Avahi (xdg-dbus-proxy, behind a relay that signs programs in as the
    person: they are root in the bottle's user namespace, and the bus
    refused uid 0).
  - **Settings > Printers**: found and added printers, state, default,
    location and address; add (found, or by address), remove, default,
    pause and resume through transom-authd (`printer-*` requests; `transom
    admin printer ...`; `transom printers`); test page and the person's own
    jobs without approval.
  - **Print to PDF** (the maintainer's fifth item): a permanent CUPS queue
    (`Print_to_PDF`, put back at every start), a root-only backend
    (`transom-pdf`) that hands the finished PDF to the printing person's
    desktop through `/run/cups/pdf/<uid>` (theirs alone), the shell asking
    where to save with Transom's Save window; the queue's own policy takes
    the job's owner from the socket (PeerCred), so a job can't claim to be
    someone else's; programs in bottles (root in their sandbox, which
    CUPS's library offers) reach CUPS through a relay that names the
    person. CUPS keeps no documents after printing (`PreserveJobFiles
    No`).
  - Tests (VM images of 2026-12-01): `printers`, `printers-standard`,
    `scan`, `pdf`, `pdf-users`, `desktop-menu` pass, with hw-print,
    settings-app, settings-sections, settings-accounts, settings-personal,
    start-pin, photos, win-basic, win-keys, win-portable, win-graphics,
    win-media, win-filetypes, win-menus, webview-basic, bottle-links,
    attack-surface and net-basic. Deliberate faults each caught: a dead
    launcher planted in the start menu (`desktop-menu`), tbuild's check
    switched off (its unit test), a feeder losing a page (`scan`), CUPS's
    policy loosened so a standard account may add printers
    (`printers-standard`), Print to PDF's PeerCred policy removed so a job
    can claim another account (`pdf-users`).
  - **For R11** (new or changed packages): sane-airscan (new), cups
    (release 3), wine (release 2), transom-init, transom-desktop,
    transom-compositor and transom-boot (rebuilt with the sources),
    transom-wintests (test programs only, not in the image); rebuilt by
    the build as their dependencies changed: libxinerama, sdl3,
    sdl2-compat, gst-plugins-good, gst-plugins-bad, gst-plugins-ugly,
    ttf-noto-emoji. `image/live.ini` adds sane-airscan.
- **2026-12-02, R11 (serial 1796181300) on the maintainer's M4700**
  (installed over SSH after the memory sampler; R10 kept as the fallback
  slot). Checked there: Jalousie's keys after a click and a new tab (the
  compositor fix), printing to the Canon (Printers page, test page),
  scanning (glass and feeder), Print to PDF, the camera and microphone on
  meet.jit.si. Not tried yet: a Windows TWAIN program, the printer's error
  states (paper out, cover open). Found:
  - **A PDF opened from File Explorer opens in Jalousie out of sight**: the
    running Jalousie takes it in a new tab, but its window stays behind,
    so a double-click looks like nothing happened. The maintainer prefers
    not to have the window jump forward (opening several, then going to
    Jalousie, suits them), but wants to know. For R12 (the maintainer's
    choice): the taskbar button shows it wants attention, as Windows does
    for a window that isn't brought forward; no notification.
  - **Scan: "Invalid argument" the first time the source was switched**
    from the glass to the feeder; the same scan worked the second time.
    Not explained yet. Scan reads the scanner's choices once (`scanimage
    -A` with the default source, the glass), and the Canon's feeder offers
    other choices than its glass (its eSCL capabilities: the glass goes to
    1200 dpi, the feeder to 600), so reading the choices again for the
    chosen source is the first suspect; the device may also have been
    busy. Scan writes no log: it should log scanimage's command and error
    (in desktop.log) so the next one can be read. For R12.
- **2026-12-03, the 72-hour StepHub appliance soak passed** (`tools/soak.sh
  72`, the appliance built from Step's Parts 1-4, started 30 Nov 22:30):
  416,059 load requests with no error (data 213,973, SQL 124,818,
  sessions 35,663, Python 41,605) and 1,239,203 web requests; StepHub flat
  (server 211 MB, worker 185 MB at the end) and no slower (5,711 requests
  an hour in the second quarter, 5,824 in the last). The kernel's
  unreclaimable slab, the open question from the 24-hour soaks, rose from
  27 MB to about 128 MB over the first 36 hours and then stayed at 128-132
  MB for the other 36; dropping the kernel's caches at the end took it to
  34 MB, so it hangs off the dentry and inode caches (freed with them), not
  a leak. The M4700's 66 to 86 MB over two days of use (the memory sampler
  of 30 Nov - 2 Dec) fits the same pattern.
- **R12's scope** (the maintainer, 2026-12-02): no hurry; it waits for the
  soaks and R11's use, and takes as many engine fixes as it can beside its
  features (screen sharing, the screenshot tool, the two findings above).
- **Twelfth update (R12), planned: screen sharing and a screenshot tool**
  (the maintainer's choice, 2026-12-01; design in `screen-sharing.md`,
  written on the `r12-screen-sharing` branches of transom and Jalousie
  and merged into main with phase 1 on 2026-12-04).
  - **Screen sharing**: the compositor captures (its own
    ext-image-copy-capture server, until a smithay release has one);
    transom-portal streams through PipeWire (ScreenCast). Transom's own
    picker for every share, nothing remembered; a yellow taskbar sign with
    Stop, and a yellow border round what is shared; the lock screen,
    sign-in screen and secure prompt never captured. Jalousie lets a
    secure page's getDisplayMedia through to the portal and asks nothing
    of its own.
  - **Screenshots**: Print Screen and Windows+Shift+S; markup (arrows,
    boxes, highlighter, text) with undo; blur or black-out that replaces
    the pixels (checked in the saved PNG and the clipboard); a 3 or 5 s
    delay whose countdown isn't captured; Copy and Save from the markup
    window, Save to Pictures\Screenshots as "Screenshot YYYY-MM-DD
    HHMMSS.png"; pointer included or not (not, by default).
  - **Before it ships**: bottles must stop getting PipeWire's main socket
    (done, bf37e00); check that CEF's Alloy style really uses the PipeWire
    capturer (done: it does); VM tests run (done, phase 1, 2026-12-04:
    "R12 screen sharing and the screenshot tool, phase 1" below); a 3 h
    then 24 h capture soak (phase 2: the 3 h passed 2026-12-04, the 24 h
    passed 2026-12-05; "R12 screen sharing, phase 2" below); real hardware (the
    M4700, two screens, a real call).
  - Screen recording comes later, on the same capture path.
  - **NVIDIA's driver in the non-free firmware pack** (added 2026-12-04,
    branch `r12-nvidia`; "R12 NVIDIA driver" below): the 580 branch for
    every NVIDIA card from the GTX 750, built, signed, chosen by PCI ID with
    nouveau as the fallback, VM-tested; ready for the RTX 4060 desktop, an
    older Maxwell/Pascal desktop card and the VN7 (`hardware-testing.md`).
- **Jalousie: a tab opened by another `jalousie URL` isn't frozen out of
  sight** (found 2026-12-01 while writing `jalousie-media`; the shipped
  tenth-update Jalousie does the same). FIXED 2026-12-02 (for R11). A tab
  that came from the command line of a second `jalousie` (the path links
  from other programs take) and was then put out of sight never got its
  "is it playing?" check, so it was never frozen. Cause: every tab added
  to a window already open (Ctrl+T and links opening a tab too, not only
  a second `jalousie`) had its page's browser made as its view joined the
  window, synchronously, before the tab was in the window's list; the
  new page's DevTools listener, kept on the tab, found no tab and was
  dropped, so the check's answer was never heard. Tabs of the first start
  are made before their window, so theirs was kept. Now the tab is in the
  list before its view is made (Jalousie's `add_tab`); with
  `JALOUSIE_TEST` a lost listener is logged. Tests: `jalousie-media`
  (a tab from a second `jalousie URL` and one from Ctrl+T are frozen, no
  listener lost); with the fix reverted the same checks failed (the
  lost listener logged, the tab never frozen).
- **Jalousie: the first keys after Ctrl+T can miss the address box**
  (2026-11-30). FIXED 2026-12-02 (for R11). `jalousie-cookies` failed now
  and then: an address typed straight after Ctrl+T never reached the site
  and Brave Search opened instead. Cause: Ctrl+T moved the keyboard to
  the toolbar's page at once, but its address box was focused only when
  that page ran `J.focusAddress()`, sent separately; keys that reached
  the page first went to its body and were lost (a first "h" gone makes
  `ttp://...`, a search). Now Jalousie holds every key typed in that
  window from the moment it asks for the address bar (Ctrl+T, Ctrl+L,
  Alt+D, F6, a new window) until the page says the box has the keyboard
  (`address-ready`), then gives them to it in order (each held key's
  character and release are sent too, as Chromium drops them for a key
  that was handled); at most 2 s if the page doesn't answer (documented
  in browser.md). New test `jalousie-typing`: 20 addresses typed at once
  after Ctrl+T, 5 after Ctrl+L, 40 more under load, each checked on the
  host's site server; with the fix reverted a run failed at the 31st
  address (the 11th under load); with it, 4 runs passed (keys were held
  4 to 15 times a run), and `jalousie-cookies` passed 4 times in a row.
- **Jalousie: no keys after a click inside it, with a graphics card**
  (the maintainer's M4700, 2026-12-02, on the tenth update). FIXED
  2026-12-02 (for R11), in the compositor. After a search from the address
  bar and a result opened in a new tab, no key reached Jalousie (the
  page, the address bar, shortcuts) until Alt+Tab or signing in again
  activated it. `transom diag focus` showed the desktop's keyboard on
  Jalousie's window (0x800003) but XWayland's input focus on another
  window under it (0xe00007) of another X client. Cause: with a real
  graphics card Chromium's GPU process draws through a child window of
  the browser's window, made over its own X connection and covering all
  of it, asking only for Expose. The compositor's click handling
  (`x11focus.rs`) moves the X focus to a window of another X client in
  another process under the pointer, taking it for an embedded program
  (a web page in a Quill or WebView2 program), and the GPU process is a
  process of its own; so the first click anywhere inside Jalousie gave the
  X focus to a window that takes no keys. The new tab only made the
  click (on the result or the tab row) likely; typing in the address bar
  straight after Ctrl+L, with no click, worked. The VM has no graphics
  card, so Jalousie drew straight into its own window and the tests never
  saw it; with `--ignore-gpu-blocklist --use-gl=angle --use-angle=gl`
  Chromium draws with Mesa's software OpenGL through the same child
  window, and the first click into a page lost the keys. Now another
  program's window counts as embedded only if, on the way down to the
  pointer, a window of that X client asks for key presses (every
  toolkit's window does: jalousie-webview's page window inside its outer
  window, which still gets the focus as before; a window made only to
  draw into doesn't).
  New test `jalousie-new-tab-keys` (Jalousie with that software OpenGL):
  an address-bar search, then a result opened in a new tab each way
  (middle-click, Ctrl+click, the menu, target=_blank, window.open) and
  back by click or Ctrl+Tab, and with no new tab; typing into the page
  and the address bar must reach the host's site server and `transom
  diag focus` must name the active window as XWayland's input focus.
  Without the fix (and with only its key check taken out) it failed at
  the first typing after the first click, and with that typing left out,
  `transom diag focus` showed what the M4700 did: the keyboard on
  0x800003, XWayland's input focus on 0xe00006 (the GPU process's
  window). With it, the test, every other `jalousie-*` test, `quill-page-keys`
  (a click into an embedded page still gives it the keys), the `webview-*`,
  `win-*` and focus-related `desktop-*` tests, `diag-focus`,
  `bottle-links`, `keys-after-shortcut`, `click-still-pointer` and
  `x11-stuck-key` passed (in four or five parallel streams some
  `jalousie-*` typing steps failed now and then from load, with keys
  repeating or a popup taking the first keys; each passed when run alone).
### R12 engine work (2026-12-03)

The first batch of engine fixes for R12, before screen sharing; each has
its own commit and VM test.

- **Bottles no longer get PipeWire's main socket**, through which a
  Windows program could list and link every PipeWire node (webcams, and
  with screen sharing a share's stream). A bottle now gets only the
  PulseAudio-compatible server's socket for bottles
  (`$XDG_RUNTIME_DIR/pulse/bottle`, shown inside as `pulse/native`):
  pipewire-pulse gives its clients the access "bottle" (per-address
  `client.access`, `recipes/pipewire/50-transom-bottles.conf`), and
  WirePlumber gives that access read-and-call permissions with every
  object that has a media class other than sound hidden (a permission
  manager in `access.permission-managers`,
  `recipes/wireplumber/50-transom-bottles.conf`). Two holes found in
  pipewire-pulse and closed by `recipes/pipewire/bottle-access.patch`: a
  client's own property list could set `pipewire.client.access`, which
  the daemon's access module trusts from pipewire-pulse's connection (a
  bottle could have named itself "unrestricted"; upstream this lets a
  Flatpak app out of its "flatpak" access too; the maintainer decided on
  2026-12-04 not to report this or the WirePlumber findings upstream), and module loading is global (a module
  runs outside the sandbox; `module-rtp-send` or a tunnel reaches the
  network from a bottle without network access): a per-address
  `allow-module-loading = false` now refuses it on the bottles' address.
  Found on the way: Transom's Wine was built without its PulseAudio driver
  (`--without-pulse`), so Windows programs' sound went through Wine's ALSA
  driver, ALSA's PipeWire plugin and PipeWire's own socket; Wine is now
  built with winepulse (libpulse, recipe release 3) and uses it. As
  Flatpak does (its `--socket=pulseaudio` gives no PipeWire socket;
  cameras and screen streams come through the portals' restricted
  connections), cited in `bottles.md`. A raw PipeWire socket for bottles,
  restricted the same way, was the other choice: it would still let a
  program make a video stream and ask WirePlumber to link it to a node it
  can't see (WirePlumber 0.5.18's linking scripts don't look at the
  client's permissions on the target),
  so PulseAudio's protocol, which has no video, is the tighter one. Quirks
  (`bottles.md`): a program can still hear what others play (a sink's
  monitor) and see and stop other programs' sound streams, as with
  PulseAudio and Flatpak; ALSA and PipeWire tools started inside a bottle
  get no sound. New test `bottle-audio`: a Windows program plays a tone
  (heard in QEMU's recording of the sound card) and records (from a
  PipeWire loopback source); a Linux program it starts inside the bottle
  finds no PipeWire socket and can't reach PipeWire, while the PulseAudio
  socket works without the webcam (vivid) among its sources and refuses a
  module; outside, that program's client, which named its own access
  "unrestricted", has the access "bottle", the webcam's node has no
  permissions for it, its default is r-x, and its recordings asking for
  the webcam by id and by serial weren't linked to it. With PipeWire's
  socket given to the bottle again (a dev build of transom-bottle), it
  failed: the socket was there and PipeWire answered. win-media and
  hw-sound still pass (the full run at the end of this section).
- **Jalousie's find bar no longer loses the first keys** (Ctrl+F, the same
  race as Ctrl+T's address box; Jalousie 9feed8e). The find box got the
  keyboard only when the toolbar's page ran `J.findOpen()`, sent
  separately after Ctrl+F moved the keyboard to that page; keys reaching
  the page first went to its body. The address bar's hold (8962f24) is now
  general: keys typed in the window are held from the moment a box is
  asked for until the page says that box has the keyboard (`address-ready`
  or the new `find-ready`, each with the number of its ask, so a late
  answer to an earlier ask releases nothing), 2 s at most. New test
  `jalousie-find`: Ctrl+F and a word typed at once, 20 rounds and 40 with
  six busy loops on the VM's two processors, the word alternating between
  two whose endings are found more often on the page than the word, so a
  lost letter or keys that never reached the box (it keeps the last word)
  show in the count Jalousie reports. With the fix it passed, keys held 22
  times in a run. With the old Jalousie (8962f24 as a dev build on a data
  disk) the test passed as it stands (60 rounds; the race is narrow), and
  failed twice with the VM starved (its container capped at 0.35
  processors, as in the key-repeat investigation below): in one run the
  24th word never reached the find box, which kept the last one; in
  another the 37th lost its first letter ("estrel", found 3 times, not
  once). With the fix, under the same cap, all 60 rounds passed (keys held
  48 times). So `jalousie-find` as it runs in the regression set guards
  the fix but may not catch a revert in one unstarved run.
- **Keys repeating under load** (`paaaaaage`, `aalice` in parallel
  `jalousie-*` runs): not the harness, and not fixed. Investigated with
  Jalousie typing 40 addresses after Ctrl+T while six busy loops ran, in
  three VMs at once, with the compositor's key log on, and to reproduce it
  with three VMs, the test containers capped (`docker run --cpus=0.35` or
  `0.25`, starving each VM as five or six parallel streams do). Findings:
  - **tvm sends press and release in time**: the kernel's time stamps of
    each key's press and release (libinput's event times) were 30 ms apart
    unloaded and about 100 ms in the capped containers (tvm's 30 ms sleep
    stretched by the cap), at most 200 ms in 5,000 keys but one (2.2 s);
    XWayland's repeat starts at 500 ms.
  - **The compositor handled releases late**: the press handled at once,
    the release up to 0.6-2 s later. In those rounds Jalousie got the key
    repeated, by XWayland: Wayland's key repeat is the client's (XWayland
    repeats for every X11 program, 500 ms then 30 a second, from when it
    gets the press until it gets the release), so a release the compositor
    passes on late repeats the key, though it was let go in time.
    Examples: "h t t p" typed, the compositor handled the second t's
    release 801 ms after its press (the keyboard sent it after 100 ms),
    Jalousie got six t's (`htttttp`, the address became a search);
    `paggekey1`, `pagekey19...test`, `alice15555555`.
  - **Priority inside the VM didn't help**: the compositor and XWayland at
    nice -10, then the session's `main` cgroup (compositor, XWayland,
    shell) at cpu.weight 10000 with the busy loops in a cgroup of the
    session (as busy programs would be): just as many late releases (0.4-2
    s) and repeated letters. The capped VM as a whole doesn't get the
    processor, and the compositor draws every frame on the processor
    (llvmpipe, no graphics card in the VM), as does XWayland for Jalousie:
    a frame of the new tab takes long enough that the release waits.
  So it is the test environment (a starved VM with software rendering),
  through a real mechanism: on a real computer it needs the compositor
  itself starved, most likely with software rendering on a slow processor
  (the dv6 on basic graphics, under load). Ways to really fix it, not done
  here: compositor-side repeat timed from the kernel's time stamps
  (`wl_keyboard` version 10's `repeated` state; XWayland 24.1 doesn't take
  it, and with its own repeat off it drops repeated presses), or input
  read and passed on apart from drawing. Changed: the compositor's key log
  (`/run/transom-keylog`) now gives the monotonic time each key was handled
  beside the kernel's time stamp (the clock time it had jumped with
  chrony's corrections, 3.6 s in a run), and `tests/vm/manual/keys-under-load.ini`
  measures it (late releases, longest lag, addresses typed wrongly).
  The `jalousie-*` typing flakes in five or six parallel streams remain:
  rerun alone, as `testing.md` says.
- **Scan reads the choices of the source chosen**, and logs scanimage.
  Switching between the glass and the feeder now runs `scanimage -d DEV
  --source X -A` and keeps the colour and resolution where the new source
  has them (otherwise 300 dpi, or the next above, or the highest). Every
  scanimage command line goes into the session's log (`desktop.log`,
  "transom-scan: /usr/bin/scanimage ...") and, when one fails, its exit
  status and messages; a scanner not found yet by scanimage's own search
  ("open of device ... failed: Invalid argument") is asked once more. The
  maintainer's first "Invalid argument" isn't explained for certain: with the
  mock scanner, the old Scan didn't fail on a resolution the feeder hasn't
  (sane-airscan picks the nearest it has: 150 dpi for 200), it only
  labelled the pages with the wrong resolution (a PDF page sized for 200
  dpi from a 150 dpi scan); sane-airscan answers "Invalid argument" when
  its own discovery hasn't found the device yet (`device_open`), and when
  a scan window is empty (`device_start`), so the next failure's log will
  tell. The mock eSCL scanner (`tests/files/escl-scanner.py`) now offers
  the glass 75-600 dpi and the feeder 75, 150 and 300, refuses a scan at a
  resolution its source hasn't (400), and can refuse the next scan on
  purpose (`PUT /fail-next`). `scan` now chooses 200 dpi on the glass,
  switches to the feeder (the re-read is in `desktop.log`) and the scan
  must ask for 300 dpi; then a refused scan must leave scanimage's failure
  in `desktop.log`. With the source re-read taken out (a dev build), it
  failed: the feeder scan asked for 150 dpi.
- **A window that wants attention marks its taskbar button**. A second
  `jalousie URL` (a PDF double-clicked in File Explorer) opens in the
  running Jalousie's window without bringing it forward (the maintainer's
  choice); now Jalousie sets the X11 urgency hint (WM_HINTS) when that
  window isn't active (Jalousie 1d962e9), cleared when it is activated.
  The compositor takes the urgency hint, `_NET_WM_STATE_DEMANDS_ATTENTION`
  (smithay 0.7.0 ignored it; Transom's copy hands it to a new
  `XwmHandler::demands_attention_request` and announces it in
  `_NET_SUPPORTED`, TRANSOM-PATCHES.md) and a Wayland program's activation
  request without a fresh input event (before, ignored), and marks the
  window; the window in front is never marked, and activating a window
  clears it. The window list carries it to the shell as a state value of
  Transom's own in wlr-foreign-toplevel (only the shell binds it), and the
  taskbar button turns amber with an amber line (#f0a030), the same in
  every colour scheme; steady, where Windows flashes a few times first.
  Wine's FlashWindowEx (sent as `_NET_WM_STATE_DEMANDS_ATTENTION`) falls
  out of the same path. New test `desktop-attention`: Jalousie behind
  Notepad, a second `jalousie URL` opens its tab (asked for on the test
  site), Notepad keeps the keyboard, Jalousie's button turns amber, a click
  on it activates Jalousie and clears it, again the next time; a Windows
  program behind Notepad calling FlashWindowEx (`wintest flash`) is marked
  and cleared the same way. With Jalousie's hint taken out (a dev build),
  it failed at the amber check.
- **Tests of the five together** (the live image with all of them,
  2026-12-04, three VMs at a time): `bottle-audio`, `jalousie-find`,
  `desktop-attention`, `scan` and every `jalousie-*`, `win-*`,
  `desktop-*`, `printers*`, `pdf*`, `bottle-*` and `webview-*` test,
  `diag-focus`, `quill-page-keys` and `hw-sound`: 46 of 46 passed, none
  rerun. `tests/vm/manual/keys-under-load.ini` on the same image (host not
  loaded): 1,622 keys, the keyboard's longest press 36 ms, no release
  handled late, all 40 addresses as typed. For R12 (new or changed
  packages): pipewire (release 2), wireplumber (release 2), wine (release
  3, with winepulse), jalousie (1d962e9), transom-init, transom-compositor,
  transom-desktop and transom-boot (sources), transom-wintests (test
  programs only).

### R12 screen sharing and the screenshot tool, phase 1 (2026-12-04)

The `r12-screen-sharing` branches (transom and Jalousie) merged into main
and brought from "compiled and unit-tested" to "working and VM-tested"
(`screen-sharing.md` has the design, what was found and the steps). One
textual conflict (transom-desktop's recipe: R11's `transom-scan` link and
the branch's `transom-screenshot`, both kept; Jalousie's `add_tab`, where
main now makes the tab before its view). Phase 2 (the 3 h and 24 h
capture soaks, the M4700, two screens, a real call) is still to
come. The WirePlumber findings below are fixed in Transom only; the
maintainer decided on 2026-12-04 not to report them upstream.

Found in the VM and fixed (each with the test that found it):

- **xdg-desktop-portal refused every share**: it reads the backends'
  `version` property in lower case, and zbus had named it `Version`, so
  ScreenCast counted as version 0 and every `cursor_mode` was refused
  (`screencast`).
- **No Screenshot portal at all**: xdg-desktop-portal 1.22.1 offers it
  (and Camera) only when a backend answers Access. transom-portal now
  answers Access with a window (`transom-pick ask`, used by the Camera
  portal for Flatpak apps); its Screenshot backend says version 1, so a
  non-interactive request goes straight to the snip view instead of an
  extra, remembered "Allow apps to take screenshots?" (`screencast`,
  `flatpak-share`).
- **Every screenshot and shm frame upside down**: the read-back turned
  rows round by smithay's `flipped()`, though its GLES renderer already
  draws the top first (`screenshot`; the probe now reads pixels near the
  top and bottom too).
- **Print Screen saved nothing** ("the picture is short"): the sealed
  memory file was handed over with its offset at the end (`screenshot`).
- **A screen-sharing app's PipeWire connection saw everything**:
  WirePlumber 0.5.18's portal rule set the default back to all on the
  connection xdg-desktop-portal had narrowed to the shared node. A
  permission manager of Transom's now decides it: the core, the node
  factory and the app's own shares only (by app id, put on the share's
  node by transom-portal), nothing else
  (`recipes/wireplumber/transom-portal-share.lua`; `screencast`,
  `flatpak-share`). A simpler "default none" raced with the portal and
  ended about one share in two at once when two were running.
- **A Flatpak app given PipeWire's socket saw and could record webcams and
  other apps' shares**: video objects are hidden from such connections
  and WirePlumber no longer links their streams to a video node named by
  serial (`50-transom-flatpak.conf`, `transom-refuse-hidden-target.lua`;
  `flatpak-share`).
- **The picker's buttons ran off its panel**; its line now says what may
  be chosen (screens only, for Chromium).
- **The pointer setting** is kept in `~/Settings/screenshot.ini` (beside
  the person's other settings; the branch's `~/.config` copy wasn't
  written in the VM).
- **After a text mark the markup window lost the keyboard** (Ctrl+S did
  nothing): the window's keys get it back.
- **Jalousie** (af21532, 867d4eb, 0381a1d): its lines were never put into
  pages (CEF's `V8Context::eval` evaluates nothing without places for the
  result and the exception), so the chip's Stop couldn't work; the chip
  now goes however the share ends; no camera sign for a share; refused
  unasked without a usable session bus.

Tests (the live image with all of the above, three VMs at a time): the
new `screencast`, `screenshot`, `jalousie-share` and `flatpak-share` and
the extended `bottle-audio`, then every `desktop-*`, `jalousie-*`,
`win-*`, `bottle-*` and `webview-*` test, `scan`, `printers*`, `pdf*`,
`diag-focus`, `quill-page-keys`, `hw-sound`, `portals`, `flatpak` and
`doc-portal`: 52 of 53 passed. `jalousie-new-tab-keys` failed at its
second Ctrl+Tab (the page stayed on the new tab), and then failed 2 of 5
times alone or with two others; with Jalousie as it was before R12
(1d962e9, the same image otherwise) it failed 1 of 3 times the same way,
so it isn't the sharing work: a flake to look into (the R12 engine-work
run had passed it). `flatpak-share` passed 3 of 3 times after the last
WirePlumber change (it had failed about half its runs with the "default
none" rule). A one-hour `tools/desktop-soak.sh 1 capture` (as a smoke
check only, on the image before the app-id rule): passed, the share
running all along (54,525 frames, about 15 a second with the load's
Vulkan window), nothing growing (the compositor 160 then 157 MB,
transom-portal 15 MB, PipeWire 8.5 MB, WirePlumber 16 MB,
xdg-desktop-portal 13.6 MB, flat). Unit tests: compositor 17, desktop 66,
Jalousie 31, the workspace's all pass. New or changed packages for R12:
transom-compositor, transom-desktop, transom-init and transom-boot
(sources), wireplumber (release 3: two rules and two scripts), jalousie
(8a52988, now needing pipewire); test programs: transom-testclients
(clip-png, png-check).

Settled in the VM: CEF's Alloy style sends getDisplayMedia through
Chromium's PipeWire capturer and the ScreenCast portal (no CEF patch);
the PipeWire driver stream delivers frames at the producer's pace (19 a
second with a Vulkan window presenting, none while the screen is still);
the access questions as above. Bottles: S6 was done by the engine work
(bf37e00); `bottle-audio` now also checks a running share's node.

### R12 screen sharing, phase 2 (2026-12-04)

What the VM can do before the real-hardware test, on the `r12-phase2`
branch (`screen-sharing.md`, "How it was built and checked", has the
numbers):

- **The 3 h capture soak** on main's image passed: 155,294 frames, still
  coming at the end, the compositor, transom-portal, PipeWire, WirePlumber
  and xdg-desktop-portal flat. The soak tool now also fails a run whose
  frames stop or whose sharing stack grows, and can run on its own copy
  of the disc. **The 24 h capture soak** on the phase 2 image passed
  (2026-12-04 13:44 to 2026-12-05 13:46): 1,303,201 frames, 0 stalls in
  100 samples, memory available 2284 MB at the start and 2321 MB at the
  end, the compositor 158 MB at the end.
- **New tests**: `screencast-window` (a window shared, maximised,
  restored and closed mid-share), `screencast-screens` (the second of two
  screens shared, its mode changed mid-share; the picker in the light
  theme), and `flatpak-share` now uses the camera after Allow (vivid's
  frames through the Camera portal's PipeWire connection).
- **Found and fixed**: a shared window was its bounding box (the resize
  band round it, 12 pixels too big), now its outline; sharing one of two
  screens drew a 3-pixel line on the other, and a maximised window's
  border fell off the screen; the Camera portal's connection gave an app
  allowed the camera every node (speakers, other apps' shares), now only
  the cameras (`transom-portal-share.lua`); screens are named by their
  model ("Screen 2 (DELL U2415)").
- **`jalousie-new-tab-keys`'s flake** was the test's own race: Ctrl and
  the click went to QEMU's keyboard and tablet at once and sometimes
  arrived the other way round (a plain click, the result in the same
  tab); the test now leaves a moment, as a hand does.
- **Regression** on the phase 2 image: 148 tests, 138 passed, 7 more on a
  rerun (waits on a busy host); `role-files`, `explorer-copy` and
  `explorer-copy-problems` fail the same way on main's image (not this
  work; to look into).

Left for the owner's real-hardware test: `screen-sharing.md`, "What's
left".

### R12 engine work, second batch (2026-12-04)

Five backlog items, in order, each with its own commits and VM tests
(branch `r12-engine-2`). Checked against the code first: Windows' small
partitions getting no letter, BitLocker volumes listed as locked and the
hardware report asking for an administrator were done in the tenth
update, and so was the touchpad page (item 2); their backlog lines were
stale and are marked so above.

- **1. Wi-Fi: hidden and enterprise networks, a Wi-Fi page in Settings**
  (`network.md`). Quick settings lists WPA2-Enterprise (802.1X) networks
  as "Enterprise: sign in with your user name"; clicking one asks for the
  way it signs in (PEAP with MSCHAPv2 inside, or TTLS with PAP inside),
  the user name and password, and optionally the server name to check
  (then the server's certificate must come from an authority the system
  trusts and carry that name). *Hidden network* at the end of the list
  joins one by name (open, password or enterprise). Settings' new
  **Wi-Fi** page lists the saved networks (kind, hidden, last joined) with
  *Connect automatically* and *Forget*, and adds one by hand (all five
  kinds, hidden, connect automatically). iwd needs an enterprise
  network's settings in a file of its own in `/config/wifi` (root's
  alone): transom-authd writes it (`wifi-save`; no password at the
  computer, as joining never needed one; an administrator over SSH),
  never through a command line; `transom-config::wifi` makes iwd's file
  (names in hex when iwd wants them so, values escaped as ell reads them;
  unit tests). A network saved from quick settings that then can't be
  joined is forgotten again. Found on the way and fixed: quick settings
  replaced its network list every 3 seconds, which made the rows again
  and threw away a password half typed (the old password box had the same
  hazard; the list is now left alone while a box is open, and replaced
  only when it changed); a new try clears the last try's message (it
  pushed the list down under the pointer); a network added in Settings is
  joined at once when it is in range (iwd by itself found a hidden one
  only at its next look round, minutes away). Tests: the new
  `wifi-enterprise` and `settings-wifi` run hostapd (a new build-only
  recipe, `transom-wifitests`: hostapd 2.12 with libnl 3.12 linked in,
  Arch's versions) on simulated radios, with hostapd's own EAP server
  (PEAP, TTLS; a test CA made fresh, trusted by nothing), a hidden
  WPA2-Personal network beside it, and iwd kept off the access points'
  radios by the test disk's settings (`tests/vm/make-wifi-disk.sh`).
- **2. Touchpad settings: already done** in the tenth update (Settings'
  Mouse and touchpad page: pointer speed, tap to click, two-finger tap
  for right-click, reversed scrolling, off with a mouse; `hardware.md`
  was right, the roadmap's Later line wasn't). Nothing to build; the
  stale lines in the roadmap and `desktop.md` are fixed. Not tested here
  beyond the tenth update's screenshot check (a VM has no touchpad).
- **3a. File Explorer: the tree closes folders again** (`desktop.md`).
  The tree closes what it opened to show the folder in the list when the
  list goes elsewhere, as Windows 11 does; folders opened with their
  arrow stay open (unit test, and `explorer-tree`, which fails with the
  File Explorer before it).
- **3b. File Explorer: dragging between windows and programs**
  (`desktop.md`). Dragging now goes through Wayland's drag and drop from
  its start (transom-ui can start a drag of files, `text/uri-list`, and
  hears of files dragged over its windows: `transom_ui::{start_file_drag,
  on_file_drag}`): to another File Explorer window (a folder, a file's
  folder or the empty part of its list: the folder shown), to and from
  other Wayland programs, and within the window as before (Ctrl and
  Shift there too). A program's answer is asked again a loop turn after
  each move, since File Explorer's own target follows the pointer one
  turn late (a drop straight after a move was refused). **Not to or from
  X11 programs** (Windows programs, Jalousie): the compositor would need
  a bridge between Wayland's drag and drop and X11's XDND, which smithay
  hasn't got: a large piece of work, left out (`desktop.md` says so).
  Esc no longer cancels a drag (the compositor holds it). Tests:
  `explorer-drag-windows` (with `wl-dnd`, a new Wayland test program
  that takes and gives files); `explorer-drag` and `explorer-multi`
  still pass on the new path. tvm's `drag` takes a number of steps.
- **4. Refreshing the EFI partition on updates** (`updates.md`). Once a
  slot has started properly (marked good, so started by the old loader),
  transom-init brings each Transom folder on the EFI partition up to the
  slot's shim, GRUB, MokManager and certificate (each checked against
  the slot's signed manifest): old files copied to `previous/` first, each
  new one written beside the old as `NAME.new`, flushed, read back and
  only then renamed over it, shim last; no room for both sets leaves it as
  it is (and it is tried again at the next start); `previous/` goes at the
  next start that gets as far again. Another system's loader folders are
  never touched (unit tests). Found on the way: a slot holding the same
  build as the other (an update made from the same image, as tests do)
  was taken for the other one, under UEFI (its kernel image names no
  slot), so the new slot was never marked good; transom-boot and
  transom-config now prefer the slot on trial (`next_slot`), then the good
  one (unit tests). `tbuild update --new-loader` makes an update with a
  GRUB of its own, and `--broken` now breaks the signed kernel images too
  (it only broke BIOS starts before). Test: `update-esp` under Secure
  Boot.
- **5. BitLocker drives unlocked with their password or recovery key**,
  read-only (`desktop.md`, Drives): in File Explorer (opening the locked
  drive asks) or `transom unlock E`; transom-authd passes the secret to
  transom-volumes (no administrator at the computer, as on Windows; never
  on a command line or in a log), which runs `cryptsetup bitlkOpen
  --readonly` and mounts the volume read-only; a recovery key typed
  without dashes gets them. Ejecting (or `transom eject`) locks it again.
  Test: `drives-bitlocker`, with one of cryptsetup's own BitLocker test
  volumes (its encrypted data was left out when cryptsetup packed it, so
  the test writes an NTFS volume through it first).

Tests of the five together (the live image with all of them, 2026-12-04,
`regress.sh`'s six streams beside another set of VM tests on the same
PC): the new `wifi-enterprise`, `settings-wifi`, `explorer-tree`,
`explorer-drag-windows`, `update-esp` and `drives-bitlocker` passed, and
145 of the 152 tests run passed in all. Of the other seven: `role-files`
counted a home-network port that R11's scanner discovery added (the test
is fixed, a227d03, and passed); `session-bus`, `desktop-prompt` (QEMU's
control socket busy), `jalousie-typing`, `explorer-copy-problems` and
`printers` passed when run again alone (load); `hwtest-ssh` needed the
hardware test disc, which the run's work folder hadn't got (built and
run again: passed). Unit tests: the workspace's 108 (with new ones
for Wi-Fi files, the EFI refresh, the slot choice, uri-lists and
recovery keys) and the desktop's 68 pass. For R12 (new or changed
packages): transom-init (authd's `wifi-save` and `drive-unlock`,
transom-volumes' BitLocker unlock, `transom unlock`, transom-init's EFI
refresh, transom-config), transom-desktop (Wi-Fi in quick settings and
Settings, File Explorer's tree, drag and drop and unlock, transom-ui's
drag and drop), transom-boot (the slot choice), transom-compositor
(rebuilt with the sources, no change of its own); build-only:
transom-wifitests (new: hostapd for the test disk), transom-testclients
(`wl-dnd`), tbuild (`update --new-loader`, `--broken` for UEFI) and tvm
(`drag` steps). An image built from a git worktree gets the snapshot's
serial, not the last commit's (the worktree's git data is outside the
build container's view); built from the main checkout it is as before.

### R12 NVIDIA driver (2026-12-04)

NVIDIA's own driver in the non-free firmware pack, ready for the hardware
tests: a desktop with an RTX 4060 (Ada AD107, 10DE:2882; UEFI and Secure
Boot), a desktop with an RTX 2070 (Turing TU106, 10DE:1F02, subsystem
1458:4011; an AMD FX-8150 PC with a legacy BIOS only, 2560×1440 at 144 Hz
over HDMI with the card's HDMI sound 10DE:10F9; the card also has a USB
3.1 controller 10DE:1ADA and a USB-C controller 10DE:1ADB) and the Acer
VN7's GTX 850M (Maxwell GM107, 10DE:1391, Optimus), the only pre-Turing
card. (The second desktop was first thought to have a Maxwell or Pascal
card; it was found to be the RTX 2070 the same day.) No NVIDIA card was at
hand, so it is built, signed, chosen and VM-tested; driving a real card
waits for those machines (`hardware-testing.md`, *The NVIDIA driver*). It
replaces the 2026-10-25 plan (two branches, chosen by the installer).
Branch `r12-nvidia`; the user-facing description is `hardware.md`, *The
NVIDIA driver*.

- **One branch, 580** (580.196.11, released 2026-11-14, the newest of the
  branch on NVIDIA's download site). Checked on NVIDIA's own pages, not
  from memory: 580.196.11's README, *Supported NVIDIA GPU Products*, lists
  the GTX 850M (1391) and the RTX 4060 (2882), and Kepler (the GTX 650,
  0FC6) only under "The 470.xx driver supports the following set of GPUs";
  its *Open Linux Kernel Modules* chapter: "The proprietary flavor supports
  the GPU architectures Maxwell, Pascal, Volta, Turing, and later GPUs
  until Blackwell. Blackwell and later are only supported by the open
  kernel modules ... The open flavor of kernel modules supports Turing and
  later GPUs". The newest branch then (620.85.02) lists Maxwell, Pascal and
  Volta under "The 580.xx driver supports the following set of GPUs" as
  legacy. So one branch covers all three machines. With only the VN7
  pre-Turing, dropping Maxwell to Volta was weighed: it would save the
  proprietary kernel modules (about 100 MB of the pack) and let the two
  Turing/Ada desktops have a current branch, but the VN7 would be left to
  nouveau, which can't raise the GTX 850M's clocks (unplayable), and
  nothing in Transom needs a newer branch's features yet. Two branches
  would add about 235 MB. Decision: 580 alone; revisit when it stops
  being updated for Transom's kernel, when the VN7 is retired, or when a
  card needs a newer branch.
  NVIDIA's supported-gpus.json (in the driver) marks each card: legacy
  branch, open modules, GSP with the proprietary ones, runtime D3; that is
  the list Transom chooses by (`gpus.txt`, made at build time).
- **Built** (`recipes/nvidia`, in the pack only): both kinds of kernel
  module against Transom's kernel (7.2.10), the open ones from NVIDIA's
  source tarball, the proprietary ones from the .run's `kernel/`; GSP
  firmware; GL/EGL/GLX/GLES 2-3 through libglvnd; Vulkan with the Optimus
  layer and ray tracing; the GBM backend (`nvidia-drm_gbm.so`) and NVIDIA's
  EGL platforms (Wayland, GBM, X11: libnvidia-egl-wayland/-gbm/-xcb/-xlib
  from the .run); NVML and nvidia-smi; application profiles. Not built,
  because nothing in Transom uses them yet: CUDA, OpenCL, NVENC/NVDEC/VDPAU
  (Transom has no VA-API or VDPAU consumer; Flatpak players bring NVDEC
  with Flathub's GL.nvidia extension), NGX/DLSS (no dxvk-nvapi), OptiX,
  the smooth-motion layer (needs CUDA), the X driver, nvidia-settings,
  persistenced, powerd, and 32-bit libraries (Wine is WoW64 only; the
  `-no-compat32` .run).
- **The pack can hold drivers** (tbuild): a pack package may install
  `usr/lib/nonfree/<name>` (its folder in the mounted pack) and may need
  packages the system image has; tbuild signs every `*.ko` in the pack with
  the module key (found in the build's secrets by matching
  `transom-module-cert.pem`; deterministic ECDSA, so the pack stays
  reproducible) and puts the pack's `lib` folders in the system image's
  library cache. The open image gets only links into the pack (the GBM
  backend, NVIDIA's EGL platform folder, its profiles folder,
  `nvidia-smi`) and `/etc/glvnd/egl_vendor.d` and `/etc/vulkan/{icd,
  implicit_layer}.d` links to `/run/transom/gpu`, filled only while the
  driver is in use, so programs on other GPUs never load NVIDIA's
  libraries.
- **Chosen at each start** (transom-config `nvidia.rs`; startup items
  `gpu-select` before udevd, `gpu-driver` after the data disk): by PCI ID
  against `gpus.txt`; supported card: the driver (nouveau kept off for
  that start), open modules for Turing+, proprietary when a Maxwell to
  Volta card is there; Kepler, unknown IDs, no pack, basic graphics,
  `transom.nvidia=off`, `[graphics] nvidia = off` (new; Settings, Games
  and performance): nouveau. Loaded with `nvidia-drm modeset=1 fbdev=1`,
  video memory kept over sleep (powerd writes `/proc/driver/nvidia/
  suspend`), device files made (0666), runtime D3 for a Turing+ laptop's
  discrete card. Bottles get the device files and `/run/transom/gpu`.
- **Falls back to nouveau by itself**: if the modules don't load
  (`gpu-driver`), or the desktop doesn't start on it (transom-login
  watches the compositor: an error exit, no drawing within 30 s, or
  software drawing on an NVIDIA card that drives the screen); a desktop
  notification and `transom gpus` say why; an installed system keeps the
  failure (`/data/nvidia-failed`) until `transom admin nvidia retry`. If
  the driver won't unload, tty1 shows a text sign-in saying to restart.
  The test hook `transom.nvidia.test=load-fails|desktop-fails` pretends an
  RTX 4060 for the VM tests.
- **Hybrid laptops**: the existing per-app GPU choice already had NVIDIA's
  offload variables (`transom run-on discrete`, *Open on the discrete
  GPU*, app.ini `gpu = discrete`); nothing new was needed beyond the
  Optimus layer's file being in `/run/transom/gpu` while the driver is in
  use.
- **Found on the way**: the desktop's own notices from other threads
  never showed: the "Transom N is available" notification (since the
  update check, step 14) called the shell's notification code straight
  from its thread, whose timers belong to the UI thread, so nothing
  appeared; both it and the new NVIDIA notice now go through the event
  loop (seen in `nvidia-load-fails`: the notice was logged but not
  shown). The update test disk (`make-update-disk.sh`) outgrew its fixed
  4 GB with the bigger pack; it is sized from its contents now.
- **Tests**: the package builds reproducibly (`tools/tb build nvidia
  --verify`, after fixing the open modules' build user, host and date in
  their version string); the pack itself too (two image builds gave the
  same `nonfree.erofs`, signatures and all). Offline, every signed module's
  CMS signature verifies against `transom-module-cert.pem` and its body is
  the package's module. Unit tests (transom-config `nvidia.rs`, 7, with the
  real 580.196.11 list): RTX 4060 2882 and RTX 2070 1F02 open, GTX 850M
  1391 and other Maxwell/Pascal IDs proprietary, a Turing laptop card with
  runtime D3, the GTX 650 0FC6 (Kepler, 470.xx) and an unknown ID nouveau,
  mixed cards, the kernel command line. New VM tests, all passing:
  `nvidia-none` (no NVIDIA card: nothing changes, nouveau not kept off, no
  module loaded, EGL/Vulkan files out, the desktop as before),
  `nvidia-signed` (signatures enforced: the kernel takes each signed
  module, stopping only at "No such device", and refuses it unsigned),
  `nvidia-load-fails` and `nvidia-desktop-fails` (the fallback through the
  test hook; the notice seen on screen). The regression list
  (`~/transom-work/regress.sh`'s, 150 tests that exist on main, plus the
  four) in five streams beside other agents' VMs and a 24 h soak: 132
  passed at once; of the 18 that failed, 16 were the busy host (QEMU's
  socket missing, QMP timeouts, a soft lockup, fixed host ports in use, a
  host tool missing from this work folder) and passed when run again;
  `init-basic` failed for real (the two new startup items moved udevd to
  system.ini line 28 and pushed `udev-coldplug finished` past its 40 log
  lines; test updated, passes); `role-files` fails on main too (it counts
  3 "home network only" firewall lines, and main's scanner WS-Discovery
  rule, 07ea522, made it 4; not changed here).
- **Size**: the pack grows from 429 to 765 MB (NVIDIA's driver about 336
  MB with lz4hc, 539 MB unpacked: libraries 438 MB with the modules, GSP
  firmware 101 MB); the ISO from 1876 to 2214 MB. The proprietary modules
  (kept for Maxwell to Volta, today the VN7 only) are about 100 MB of that;
  a second, current branch would add about 235 MB; what was left out would
  have added about 290 MB more.
- **Licence**: NVIDIA's licence (section 1.1 d) allows distributing the
  driver "for use with operating system kernels distributed under the
  terms of an OSI-approved open source license ... provided that (i) the
  binary files thereof are not modified in any way (except for
  uncompressing of compressed files) and (ii) this Agreement is provided
  to each SOFTWARE recipient"; 2.4: no modified header files. Kept: the
  libraries are copied unmodified (the recipe's `strip = no`); the kernel
  modules are built and linked as NVIDIA's own build does, NVIDIA's binary
  object untouched, then lose their debug information (as DKMS does by
  default) and get Transom's signature appended; the licence is in the
  pack (`licenses/nvidia/LICENSE`, shown by `transom firmware`, listed in
  `licences.md`). The open modules are MIT/GPL-2.0; supported-gpus.json is
  under a zlib-style licence (kept beside it; the copy in
  `src/transom-config/testdata` is marked as altered, as it asks).
- **Next**: the hardware tests (`hardware-testing.md`, *The NVIDIA
  driver*): the RTX 4060 desktop first (1440p 144 Hz over HDMI with HDMI
  sound, Vulkan, a Windows game through DXVK and VKD3D-Proton, Flatpak
  video decode, screen sharing's dmabuf path, sleep, Secure Boot), then a
  Maxwell card and the VN7.

### R12 WebView2: the page white after clicking back (2026-12-04)

Found on the M4700 with R11: StepBench (a .NET 10 WinForms program with
the WinForms WebView2 control) went completely white when its window was
clicked back after another window had the keyboard; a second click in the
page brought it back. On the `r12-webview-focus` branches of transom and
Jalousie (`browser.md`, the WebView2 runtime, "R12: the page white after
clicking back", has the details):

- **Not shown in the VM**: StepBench itself and `wv2test winforms`
  (hosted the same way), in software and with OpenGL, at 100% and 125%,
  clicked back, by Alt+Tab, minimised, maximised: the page stayed.
- **Cause, as far as the VM and the sources show**: the page's Chromium
  window is a child of the program's X11 window, and other clients draw
  there without Chromium hearing of it: Wine draws the window from its own
  copy with `IncludeInferiors` (white where the WinForms control is), and
  with a graphics card Xwayland shows Chromium's buffer in place of the
  window's (a window flip, only with GPU buffers, so not in the VM) and
  stops again when the window changes. Wine doesn't deactivate the window
  on the way out (the window manager keeps `_NET_ACTIVE_WINDOW`), so the
  program itself doesn't paint on the way back: the flips remain the
  likely trigger on the M4700.
- **Fix (Jalousie, the engine)**: a new frame from Chromium puts the page
  back (the second click), so the engine watches the program's window and
  has Chromium draw the page again after each Expose, activation or
  deactivation (`_NET_WM_STATE`), resize or showing (`overdraw.rs`).
- **Also**: the runtime takes Chromium switches from
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` or the program's
  `AdditionalBrowserArguments`, as Edge's does; `wv2test` has `winforms
  URL [gl]` and `gl-run PROGRAM.exe`.
- **Tests**: `webview-focus` (new) fails with the engine before the fix
  (no redraw after the click back; the page's colour itself stays right in
  the VM) and passes with it; `manual/webview-stepbench` (new, StepBench
  with OpenGL) passes. On the branch's image: the `webview-*`,
  `jalousie-*` and `desktop-*` tests, 31: 27 passed, and
  `webview-pages`, `jalousie-media`, `jalousie-share` and
  `jalousie-typing` passed when run again alone (four streams at once on
  a busy host); `manual/webview-apps` (Quill and SASFlat Studio) passed.
  The full regression run wasn't made.
- **For the owner's real-hardware test**: StepBench on the M4700, clicked
  back after another window several times (with
  `JALOUSIE_WEBVIEW_DEBUG=1`, its output shows the engine's redraws).

### R12 security (2026-12-05)

The maintainer's decisions of 2026-12-05 (design: `security.md`), on the
`r12-security` branches of transom and Jalousie. The gap: a Windows program
the person runs themselves reaching their folders, other drives and the
network from a bottle, which by default it can.

1. **First-run check** of Windows programs (installers and portable ones):
   the Authenticode signature checked on the computer (who signed it, the
   chain, the time stamp; "unsigned" and "signature invalid" said plainly)
   against Microsoft's code-signing roots (from the CCADB report), and the
   SHA-256 against a downloaded known-bad list; nothing about the person
   sent out; a setting turns it off.
2. **Trial mode** for programs that aren't validly signed: only their own
   folder (network on by default, `trial_network`); signed programs as
   today; known-bad ones refused (an administrator can override). "I trust
   this program" from File Explorer and Settings, per bottle, surviving
   updates; trust follows the publisher's signature; `trusted_publishers`
   and `signed_programs = listed` for administrators; after an install the
   bottle follows the installer's signature.
3. **Ransomware tripwire**: transom-guard watches the people's folders and
   other drives with fanotify; a bottle changing many existing files fast
   is frozen and the person asked: Stop it / Let it continue / Always
   allow. Services and Flatpak apps aren't watched.
4. **File history** to a USB drive: hourly versions with hard links,
   thinned, owners kept; Previous versions in File Explorer, a folder from
   Settings; a notice after N days; the drive never visible to bottles and
   mounted only while used; ext4 (formatted after asking), encryption
   offered.
5. **Dangerous sites in Jalousie** from downloaded phishing and malware
   lists, with a warning page (Go back, a small Continue anyway).
6. **One Security page** in Settings and `transom security`; `[security]`
   in system.ini.
7. **No bundled virus scanner** (ClamTk from Flathub described).

Steps (each with its commits and tests): the design; `transom-trust` (the
check, with its unit tests and the trust store); the lists service; trial
mode and trusting programs in transom-bottle, authd and the CLI;
transom-guard's tripwire with the desktop's prompt; File history; Jalousie's
warnings; the Security page and File Explorer's entries; the VM tests and
the regression run.

**Built and tested (2026-12-05).** Each layer as `security.md` describes
it; on the branch's image:

- **First-run check**: `transom-trust` (Rust on ring) checks PE and
  Windows Installer signatures and the known-bad list. Checked on the
  maintainer's PC against real signed programs and packages (Microsoft,
  Artifact Signing, DigiCert, Sectigo, Intel, Logitech: all valid; a
  changed copy refused). Unit tests sign with test certificates made on
  the spot. `security-firstrun` passes.
- **Trial mode**, trusting programs, `trusted_publishers` /
  `signed_programs = listed`, the known-bad refusal and an
  administrator's override, installs in trial mode: `security-firstrun`.
- **The tripwire** (transom-guard): `security-tripwire` (200 new files
  don't trip it; the stand-in for ransomware is frozen after 30 files,
  the window appears, Stop it ends it, Always allow lets it finish).
- **File history**: `security-backup` (two versions, a restore, the drive
  pulled out mid-copy and plugged in again), `security-backup-luks`
  (encrypted: the passphrase opens it).
- **Jalousie's warnings**: `jalousie-dangerous`.
- **Found and fixed on the way**: restores written as root through the
  person's own folders (now as the person); a watcher that never read
  could stall the tripwire; a trial program could promote itself by
  putting a signed program beside a library of its own; the guard held
  watched USB drives open (eject failed); versions were never found (a
  name-length slip); a "never backed up" reminder the moment a drive was
  chosen.
- **Regression** on the branch's image: 160 tests (`regress.sh`
  with the five new ones), 155 passed in the parallel run; the
  other 5 (`jalousie-lean`, `jalousie-media`, `explorer-copy-problems`,
  `update-esp`, `settings-wifi`: waits on a busy host) passed when run
  again alone. All the `role-*` tests passed, `role-stephub` with them;
  `tools/make-stephub-appliance.sh` built the appliance again (its VM
  install and first-start check passed): StepHub, a native role under its
  own account, is untouched by the first-run check and the tripwire.

Found while designing: **abuse.ch's exports need a per-user Auth-Key since
21 October 2026** (not-for-profit use, volume limits), so Transom ships
without a known-bad hash list; an administrator can add their own key
(`security.md`, Waiting on the maintainer).

### R12 patch (2026-12-06)

Found on real hardware after R12, on the `r12-patch1` branch.

1. **Bottles made before R12 had no sound.** A portable program's bottle
   (and its shared base, made 2026-11-24) played nothing: Wine couldn't
   load `winepulse.drv` (`c0000135`), fell back to its ALSA driver, which
   failed (`-112`: the bottle has no PipeWire socket since R12), so there
   were no sound devices (`wintest tone`: `TONE-FAIL open 2`; a Godot
   game's WASAPI start failed). **Cause**: R12 built Wine with its
   PulseAudio driver and gave bottles only the PulseAudio-compatible
   socket. Wine puts a driver's file into a prefix's `C:\windows\system32`
   only when it updates the prefix, which it does when wine.inf's date
   differs from the prefix's `.update-timestamp`; Transom's reproducible
   builds give wine.inf the same date in every build, so prefixes made
   before R12 were never updated. Every VM test makes fresh bottles, which
   is why none caught it; installed bottles and each person's layers made
   before R12 were the same. **Fix**: Transom's own stamp in each prefix
   (`.transom-wine`: the wine package's version-release from image.ini and
   a hash of wine.inf and the names of Wine's DLLs); when a bottle starts
   and the stamp of the bottle as the person sees it isn't the current
   build's, the bottle is first run on its own (plain wineboot, its
   `.update-timestamp` removed) and Wine's own start-up updates it, in the
   bottle's sandbox but with empty stand-ins for the person's folders
   (Proton's update makes folders in Documents and Pictures: the new test
   found them in the person's own Documents when the update ran with the
   program), then the program starts as usual. It is done in the person's layer; a new layer over a
   current prefix is just stamped; the portable base is refreshed before a
   new portable program's first start. Installed bottles' own folders
   aren't run by Wine as root (an installer's files). New DLL copies are
   linked to the system's as the refresh ends. In the test VM a bottle's
   refresh took 4.5 s (7 s for a start that otherwise takes 2.5 s), the
   portable base's 4 s. Also: Wine wraps long hex values in user.reg over
   several lines, which Transom's registry edits now replace whole.
   `bottles.md`, Sound.
   **Also found**: Wine couldn't find Wine Mono in any bottle once it was
   made (it looks for /usr/share/wine/mono through a drive letter, and
   bottles have no Z:), so the update put up Wine Mono's download window
   and waited; Transom now names Mono's folder by its Linux path in the
   registry (`HKCU\Software\Wine\Mono`, `RuntimePath`) at each start,
   and .NET Framework programs find it too (Mono's `al.exe` runs; none
   had been tested since bottles lost Z:).
2. **The theme in bottles** (the maintainer's request): Windows programs
   that follow Windows' theme (Starsworn, Quill, SASFlat, StepBench) found
   nothing in a bottle's registry and fell back to light and blue. Each
   bottle's start now writes the person's theme into its user.reg, before
   Wine runs (Wine's server rewrites the file while it runs): light or
   dark (`AppsUseLightTheme`, `SystemUsesLightTheme`), the accent (DWM's
   `AccentColor`, `ColorizationColor`, `ColorizationAfterglow`) and
   Explorer's `AccentPalette` (shades made as Windows' own default palette
   is, measured), `AccentColorMenu` and `StartColorMenu`. Running programs
   don't change until their bottle's next start (`WM_SETTINGCHANGE` is a
   later step). `bottles.md`, Theme.
3. **After sleep, the desktop came back plain white** (found 2026-12-06 on
   a desktop with an RTX 2070 and an HDMI monitor): the monitor dropped off
   for about 2 s as it woke; the compositor removed the screen and made a
   new one, and the taskbar and wallpaper never came back (the start menu
   and new windows worked; signing out and in fixed it). **Cause**: the
   desktop's layer surfaces for the main screen (made once at sign-in,
   without naming a screen) lived in the removed screen's layer map and
   were lost with it; nothing moved them to the new screen, and a layer
   surface made while there was no screen was dropped without an answer.
   **Fix**: the compositor keeps a screen that goes away for 5 s (its
   Output and wl_output), and a monitor that comes back in that time on the
   same connector (the same EDID, where given) is the same screen; one
   that doesn't is removed, and the desktop's layer surfaces move to the
   main screen, or wait for the next screen when there is none (those made
   for that screen are closed, as the protocol asks); the shell shows its
   taskbar and wallpaper again if they are ever closed. The "frame on a
   non-existent CRTC" message was a page flip finishing for the screen
   that had just gone, harmless (now a debug message). `desktop.md`,
   Screens coming and going. **Confirmed fixed on the hardware**
   (2026-12-08): on the RTX 2070 desktop with its HDMI monitor, updated to
   the patch, the taskbar and wallpaper come back after sleep. Closed.

**Tests** (on the branch's image): the new `bottle-audio-upgrade`,
`bottle-theme` and `desktop-screen-return` pass, with unit tests for the
stamp and its decisions, the registry edits, the colour maths and a
returning monitor; and the affected tests, 18: `bottle-audio`,
`win-basic`, `win-portable`, `win-filetypes`, `win-menus`, `win-graphics`,
`game-mode`, `webview-basic`, `security-firstrun`, `security-tripwire`,
`desktop-looks`, `settings-personal`, `desktop-basic`, `desktop-taskbar`,
`display-modes`, `display-main`, `hw-displays` and `screencast-screens`,
all passed. The full regression run wasn't made (`regress.sh` has the
three new tests). Not covered in the VM: a real HDMI monitor's EDID and
its timing after sleep, and a bottle made by R11's image (the test
makes one old-style by hand).

**For the real-hardware test**: the laptop's bottles made before R12
should play sound from their first start on the patched image (that start
some seconds longer, once per bottle); a program that follows Windows'
theme shows Transom's light or dark and accent; on the desktop with the
HDMI monitor, sleep and wake should bring the taskbar and wallpaper back.
**Result**: all three confirmed by the maintainer on the hardware: sound
and the theme on the M4700, sleep and wake on the RTX 2070 desktop
(2026-12-08).

### Later

- **Quill Server Pages** (the maintainer's request, 2026-11-24; its own thread
  later): a web server role for Server and Both installs serving static
  files and pages written in Quill (as classic ASP with VBScript or
  JScript), with ready-made templates such as a bulletin board and a blog.
  Builds on the web role (Caddy, `roles.md`) and Quill for Transom.
- **StepBench in a bottle** (the maintainer, 2026-11-30; minor): once the
  StepBench edition (personal: no server databases, SQLite on demand) is
  built, the maintainer tries the new StepBench on Transom to see how a
  .NET 10 WinForms + WebView2 portable app does in a bottle (the WebView2
  runtime: W1-W4). A Transom test more than a StepBench one.
- **Wi-Fi follow-ups** (2026-11-20, `network.md`): DONE in R12 ("R12
  engine work, second batch").
- **More touchpad settings** (2026-11-20, `hardware.md`): DONE in the
  tenth update (Settings' Mouse and touchpad page: pointer speed, tap to
  click, two-finger tap for right-click, reversed scrolling, off with a
  mouse); this line was left behind until 2026-12-04.
- **(Dropped 2026-12-04, dv6 retired.) Touchpad taps lost on the dv6** (2026-11-20): 10 of 10 light taps
  clicked, 2 of 5 firm ones. Replaying the session's `libinput record`
  through libinput in the VM (`tools/evreplay.c`, `tp-replay.ini`) drops
  the same taps: one moved 2.3 mm (over the 1.3 mm limit); the others
  started in the pad's bottom strip within about 230 ms of the finger
  moving the pointer, and libinput's area thumb detection
  (`TAP_EVENT_THUMB`) dropped them as a resting thumb. The pad is 52 mm
  tall, just over the 50 mm below which libinput skips thumb detection.
  Options: a setting to switch thumb detection off (a libinput patch: it
  has no option or quirk for it), or leave it (`hardware.md`, Touchpads).
- **(Dropped 2026-12-04, dv6 retired.) Going to sleep takes about 4 s** before the kernel starts freezing
  (dv6): the compositor's hand-over of the screen to the kernel's console.
  Windows takes about 2 s.
- **(Dropped 2026-12-04, dv6 retired.) radeon's video decoder after sleep** (dv6, Redwood): UVD's ring test
  fails on waking (`ring 5 test failed`), so hardware video decoding is gone
  until a restart. Look for a driver option or a re-initialisation.
- **Refreshing the EFI partition on updates**: DONE in R12 ("R12 engine
  work, second batch").
- **A game's own server beside its client** (2026-10-27; not needed soon):
  a game whose local server and client run from the same folder. A useful
  test of a server and a client running at once: whether they belong in one bottle running two programs
  or in two bottles (design 5.1, shared bottles), and of local networking
  between them under the bottle sandbox.
- **Developer workspace** (design 11): its step is placed at the next
  roadmap review.

### R13 (planned): enterprise connections and hardening

Decided by the maintainer on 2026-12-06: everything for enterprise use is R13
(nothing of it in R12), with R13's share of the backlog. Accessibility (a
screen reader, keyboard-only use, high contrast) is R14. To be designed
in detail when R13 planning starts.

- **A limited role** (agreed with the maintainer, 2026-12-08; first
  priority; detailed design agreed the same day): a third role beside
  administrator and standard. Standard stays as it is; the restrictions
  below belong to limited, are built once in Transom, and work on any
  machine, with or without AD (a child's account, a shop's counter PC, a
  small office). AD later only decides who is limited (AD groups mapped
  to roles, below).
  - **The role**: `role = limited` in `accounts.ini`;
    `transom admin account add NAME --limited`,
    `transom admin account role NAME limited`, the three roles in
    Settings' Accounts page. At a prompt a limited account is as a
    standard one (an administrator's name and password). Limited
    accounts sign in **only to the desktop** (at the computer or by
    remote desktop): a text console or SSH would be a shell, as Terminal
    is.
  - **Two machine switches** (`system.ini`), both on by default:
    installed programs only, and USB storage blocked, each for limited
    accounts (a family PC may want the first and still let a child use a
    homework stick).
  - **An administrator may install at a limited person's prompt** (their
    password is the approval, as on Windows); Terminal stays hidden.
  - **Installed programs only**: "installed" is Transom's own programs
    (the verified image), Windows programs installed for everyone and
    Flatpak apps installed for everyone. Refused: portable `.exe`s, trial
    bottles, Flatpaks installed for oneself, AppImages, anything in the
    person's folders, temporary folders or removable drives. In layers:
    1. *The desktop*: Terminal and the install app hidden; a program
       that isn't installed says so plainly ("This program isn't
       installed. Ask an administrator."); the person's own start-menu
       and autostart entries are ignored (they can name anything);
       scripts (`.sh`, `.py`, `.bat`, `.vbs`, `.ps1`) open as text,
       never run.
    2. *The kernel, for Linux programs*: the limited session gets its own
       mount namespace in which the home folder, `/tmp`, the runtime
       folder, shared memory and removable drives are `noexec`, so
       nothing there runs or loads as code, whatever starts it. (Not
       Landlock: a landlocked process can't mount, and bottles and
       Flatpak must.)
    3. *Wine, for Windows programs*: Wine's loader may fall back to
       reading a file into memory when mapping it is refused (to be
       checked); for limited sessions Transom's Wine build drops that
       fallback, which also stops an installed program starting an
       `.exe` from Downloads.
    4. *A log* of every refusal, for IT.
    Limit to document: an installed program that runs scripts itself
    (Python, a game's mods, Quill) still can; that is the "Quill and
    Step under application control" item below.
  - **Drives approved by an administrator** (the maintainer's addition):
    - **A new internal disk needs an administrator's approval before it
      opens, on every machine** (not only those with limited accounts):
      it gets its letter, shown with a lock and "Needs an
      administrator", and isn't mounted at all until approved (which
      also closes the crafted-file-system risk); opening it brings the
      administrator prompt, and approval is for everyone. A disk is
      known by its hardware serial number as well as its volumes' IDs,
      so a drive given a copy of an approved disk's file system ID
      doesn't pass; an approved disk reformatted stays approved.
      Transom already notices new disks (`/config/drives.ini` keeps
      every volume seen; transom-volumes hears the kernel's device
      events, at start and when one is hot-plugged).
    - **Disks already inside a machine when the update first runs are
      approved automatically**, and listed in Settings, where an
      administrator can withdraw approval.
    - **Removable drives** (USB, SD cards, optical discs) are blocked for
      limited accounts unless on the machine's allow-list: mounted so
      only a new group `removable` (administrator and standard accounts)
      can open them, allowed ones for everyone. A limited person
      clicking a blocked drive gets the administrator prompt with
      **Allow until it's unplugged** (a teacher letting a student copy a
      file) or **Always allow this drive** (added to the allow-list in
      `system.ini`: one stick by maker, model and serial, or every stick
      of a model, e.g. a company's encrypted sticks; revocable in
      Settings). Administrators and standard accounts use removable
      drives as today.
    - Limited accounts don't get the seated person's access to optical
      drives. Phones have no storage access yet (no MTP in Transom);
      tethering is a network connection and works.
    - Documented, not solved: someone who can open the case can do more
      than add a disk (boot another system, take the Transom disk out);
      the guide for limited setups says to set a BIOS password, lock the
      boot order and use an encrypted data disk.
  - **Tests**: `accounts-limited` (CLI, Settings, text console refused),
    `limited-exec` (portable `.exe`, a Linux program in the home folder,
    a script, one's own start-menu entry, an installed program starting
    an `.exe` from Downloads all refused; installed Windows programs and
    Flatpak apps work), `limited-usb` (a QEMU stick blocked, allowed once
    and always, an administrator using any stick), `drives-approval` (a
    new internal disk locked until approved, existing ones approved at
    the update, a disk with a copied file system ID refused).
- **Active Directory sign-in**, likely through Samba's winbind (already on
  the image): joining a domain, Kerberos, the same user numbers on every
  machine, sign-in while offline (laptops), AD groups mapped to Transom's
  three roles (e.g. Domain Admins to administrator, a staff group to
  standard, everyone else limited), single sign-on to file shares.
- **Managed mode through AD** as the main way to manage Transom in an
  organisation (no SCCM: its Linux client is gone): a signed settings file
  in SYSVOL that machines apply and people can't change (the group-to-role
  mapping, the USB allow-list and the other switches), updates from the
  organisation's own mirror, hardware reports sent to IT as an inventory.
  Entra ID and Intune are out of scope for now (the maintainer: to revisit).
- **Quill and Step under application control** (to design with the
  maintainer): in locked mode they run only scripts and programs signed by
  a trusted publisher or kept in folders an administrator approved, and
  every run is logged, so they fit the Essential Eight instead of undoing
  it.
- **Kiosk and school modes** (to discuss): one program signed in
  automatically, shared guest accounts emptied at sign-out.
- A tested and documented mail client (webmail, Thunderbird from Flathub);
  no mail server of Transom's own.

Decided with the maintainer on 2026-12-09 for the rest of R13 (built in
one run, serially, on main; built: R13 built, below):
- **AD sign-in**: any domain user may sign in, as on Windows; mapped AD
  groups give administrator or standard, everyone else is limited.
  winbind, user numbers derived from AD's IDs (the same on every
  machine), offline sign-in. Tested against a Samba AD domain
  controller (a Docker test image).
- **Managed mode**: managed settings are locked: shown so in Settings
  and refused by authd; leaving the domain needs a domain administrator.
  The organisation's signing key is pinned when the machine joins.
- **Quill and Step under application control**: Transom's side (the
  locked-mode switch, trusted signing keys, approved folders, a run log
  through authd) and Quill-for-Transom's enforcement now; Step adopts
  the same rules later, in a Step thread.
- **Kiosk and school modes**: both. Kiosk: one installed app (a Windows
  program, a Flatpak, or Jalousie on a set page) signed in
  automatically, full screen, restarted if closed, left with a key
  combination and an administrator's password. Guest: a passwordless
  Guest tile, a limited account whose folder is emptied at sign-out.
- **Mail**: webmail in Jalousie and Thunderbird from Flathub, documented
  and tested, and a default mail app for mailto: links; no mail server.

Backlog for R13 (all built 2026-12-09: R13 built, below):
- **No busy pointer when a bottled program is started from File Explorer**
  (the maintainer, 2026-12-07, on the M4700): double-clicking a Windows
  program gives no sign it is starting, so it isn't clear whether it did,
  most noticeably on the slower first start after an update (the bottle's
  refresh, about 5 s). desktop.md says the busy pointer shows only for
  programs the desktop itself starts and keeps a Windows program's own
  pointer over it; Explorer's launches should show it too, until the
  program's first window appears.
- **The snip tool, reworked** (agreed with the maintainer, 2026-12-08,
  after trying R12's on the M4700; R12's opens only by keys, its timer's
  freeze-then-choose order wasn't clear, and the taskbar vanished):
  - **Keep R12's order**: the wait comes first with the screen live, the
    screen freezes when it ends, then the area is chosen on the frozen
    picture (Rectangle, Window, Full screen), so nothing can close while
    the area is drawn (the maintainer prefers it to Windows' order).
  - **A Delay choice** in place of the two Wait buttons: none, 3, 5 or
    10 s (10 s for anyone unsure of getting there in 5).
  - **The countdown explains itself** ("Freezing in 3... open your menu
    now"), still never in the picture.
  - **Nothing loses focus**: until the freeze, the program under the
    pointer keeps the keyboard and pointer, so hovers, context menus and
    dialogs that close when their program loses focus (Starsworn's report
    dialog) stay open; check whether R12's bar takes the keyboard at once.
  - **The taskbar in the picture, by a switch on the bar** (like Pointer;
    on by default: the screen as it looks), notifications, the start menu
    and quick settings with it; only the bar and the countdown are left
    out. Check first whether R12's pictures leave the taskbar out or only
    the view does (capture/render.rs draws "the screen's windows").
  - **A crosshair pointer while drawing a rectangle** (as Windows shows),
    and the window under the pointer outlined in Window mode.
  - **Self-explaining, uncluttered bar**: a tooltip on each button saying
    what it does and what happens next, and one on the bar itself when
    the pointer rests on it between buttons. No help screen.
  - **A first-use guide, as games train a new feel**: the first time the
    snip view opens, a short walk-through in place (pointers and callouts
    over the real bar: choose an area, try a delay on an open menu, the
    Pointer and Taskbar switches, the markup window), shown until the
    person turns it off with a small **Tips** checkbox on the bar (it can
    be turned on again there or in Settings). The bar must not grow into
    a cockpit: switches grouped, the rarely used ones behind the delay
    menu if needed.
  - **In the start menu**: a "Snipping Tool" entry (found by screenshot,
    snip, capture) that opens the snip bar directly, as Windows+Shift+S
    does: no separate window with a New button (the maintainer found
    Windows' window clunky beside this design). The markup window stays
    for after a snip, and opens pictures through File Explorer's Edit.
  - Its Tips guide is the first piece of the Transom-wide one below.
- **A UI revisit: one Tips experience across Transom** (the maintainer,
  2026-12-08; guiding rule 10 in design.md; started in R13, more in R14
  if needed). For a Windows user making the move, the places where
  Transom behaves differently get short in-place tips the first time
  they're met, in one consistent style, switched off with the same
  **Tips** setting (on the bar or prompt, and in Settings):
  - **trial mode** (what it means, that the program is safe to try, how
    to trust it) and the **tripwire's prompt** (what happened, what each
    button does, that File history has the files), the "scary bits",
    calm and plain;
  - **quick settings** (that personalisation and other settings are a
    click away there);
  - **the tray**: other programs' icons sit *beside* quick settings, what
    they are, and that a program like Steam keeps running there after its
    window is closed (quit it from its tray icon to close it fully);
  - the snip tool (above), and other places found as R13 goes on.
  Design the tip style once (a small callout with a pointer, Next and
  Don't show again, keyboard reachable), then apply it.
- **Steam's tray icon goes blank** (the maintainer, 2026-12-08): a bug,
  confirmed on the M4700 with Steam (Flatpak) running: its item gives
  `IconName` "steam_tray_mono", `IconThemePath` its own folder (where
  steam_tray_mono.png is) and no `IconPixmap`. The tray reads a StatusNotifierItem's `IconName`
  and `IconPixmap` but not `IconThemePath`, so an icon named from the
  program's own icon folder (Steam keeps its tray icons in its own
  folder) isn't found and comes out blank or generic; check also that an
  icon changed later (the `NewIcon` signal) is picked up. Verify with
  Steam running, fix, and test with a test item that uses its own icon
  folder.
- **A program closed to the tray keeps its taskbar button** (the
  maintainer, 2026-12-08, confirmed on the M4700 many times: Steam not
  pinned, its window closed, its button stays on the taskbar beside the
  tray icon; only Exit from the tray icon removes both). Behaviour agreed,
  as Windows does it:
  - a taskbar button stands for a program's **windows that can be shown**:
    open or minimised (a minimised window keeps its button and running
    mark); a window the program hid or withdrew (closed to the tray, as
    Steam, Discord and others do; an X11 window unmapped without being
    iconic, a Wayland toplevel unmapped) doesn't count, so with none left
    the button goes, while the program goes on running in the tray;
  - **pinned**, the button stays, with **no running mark** under it
    while the program has no window that can be shown (as Terminal looks
    when pinned and not running); the mark comes back when a window does;
  - clicking the tray icon (Steam's own action) brings the window back,
    and its button with it.
  Find what keeps the button today (likely the taskbar counts a hidden
  X11 window, or the program's process, as running), fix it, and add a VM
  test with a test program that hides its window to the tray and shows it
  again (pinned and unpinned). desktop.md to say how the taskbar and tray
  relate.

### R13 limited role, built (2026-12-08)

The first R13 item, built in one session on main (the maintainer: no
branch this time), in the four steps agreed:

1. **The role**: `role = limited` (accounts.ini, the CLI's `--limited`
   and `account role NAME limited`, Settings' Accounts page now offers
   Administrator, Standard and Limited as a list, also for a new
   account); the group `limited` (95) lists limited accounts; authd's
   sign-in check is told what the sign-in opens (the desktop or a shell)
   and refuses a limited account a shell ("only to the desktop"); sshd
   has `DenyGroups limited`. A role changed while the account is signed
   in applies from its next sign-in (the message says so).
2. **Drive approval** (every machine): transom-volumes knows each internal
   disk by its firmware's identity (WWN, else model and serial, else the
   partition table's ID) and mounts only approved ones (`[approved]` in
   `/config/drives.ini`); a new one is listed by its letter only
   ("Local disk (E:), needs an administrator"), and opening it asks for an
   administrator (authd `drive-approve`, never without one); the disks
   there at the first start with approvals are approved by themselves
   (`[approval] started`); `transom drives approved`,
   `transom admin drive forget ID`. tvm gained `disk3` and
   `disk_serial`/`disk2_serial`/`disk3_serial`.
3. **USB block**: a limited session gets its own mount namespace
   (transom-login, before it becomes the person): the system's mounts
   reach it except under `/volumes`, where transom-volumes puts only the
   drives limited accounts may use (open_tree/move_mount into each
   registered session, `/run/transom/limited`), and takes them out when
   they are blocked, ejected or gone. Removable drives are blocked unless
   on `[limited] allowed_drives` (by `vvvv:pppp:serial` or a model's
   `vvvv:pppp`) or allowed until unplugged; File Explorer shows a blocked
   drive as "USB drive (E:), needs an administrator" and offers Allow until
   it's unplugged / Always allow this drive (authd `drive-allow`); the
   seated person's device access skips block devices (optical drives) for
   limited accounts. This covers every file system, whatever the
   permissions stored on it (the simpler idea, a group owning FAT
   drives, couldn't cover Linux file systems or discs).
4. **Installed programs only**: in the same namespace the person's
   folder, `/tmp`, `/var/tmp`, `/dev/shm`, the runtime folder and every
   drive are `noexec`; Transom's Wine refuses PE images on noexec file
   systems (`recipes/wine/noexec-images.patch`: Wine read such files into
   memory and ran them anyway, and does so for removable media
   regardless); transom-bottle refuses portable programs and trial mode
   for limited accounts; the desktop hides Terminal (start menu, pins,
   right-click menus, Explorer's toolbar; Terminal itself refuses to open
   a shell), Windows+R opens installed apps, files and folders only, and
   the person's own start-menu entries are ignored; refusals are logged
   in authd's log. The bottle sandbox's read-only binds keep a folder's
   noexec (it is locked for a sandbox, and leaving it out was refused);
   authd's FUSE mounts for a limited account are noexec too.

Decisions on the way (within the agreed design): Software and File
Explorer's Install stay visible to limited accounts, since every install
asks for an administrator (agreed: an administrator may install at a
limited person's prompt); game launchers can't run games for a limited
account (their games live where nothing runs: documented); the internal
disk approval doesn't cover removable bays the kernel calls removable
(they are USB-like here).

**Tests**: `accounts-limited`, `drives-approval`, `limited-usb`,
`limited-exec` (new), `settings-accounts` (updated for the role list),
and the affected tests: `auth-accounts`, `auth-live`, `desktop-signin`,
`net-ssh`, `remote-desktop`, `drives`, `drives-windows`, `drives-linux`,
`drives-bitlocker`, `drives-live-internal`, `drives-ntfs-dirty`,
`explorer-drives`, `security-backup`, `hw-devices`, `init-basic`,
`hardening`, `attack-surface`. Then the full regression on the final
image (the new Wine touches every Windows program; `regress.sh` has the
four new tests): 167 tests passed, four of them (`limited-exec`,
`jalousie-window`, `jalousie-share`, `update-esp`) only when rerun alone
(busy-host timing; `limited-exec`'s was the test reading authd's log
before the refusal reached it, now waited for).

**For the real-hardware test**: the disks already in a test machine are
approved by themselves at the first start (nothing changes); a disk added
later (or a SATA disk hot-plugged) waits, with the administrator prompt
naming its model and size. A limited account made in Settings signs in at
the desktop only; a USB stick shows as needing an administrator until
allowed (once, or always); nothing runs from its Downloads (a portable
program says why); installed programs and Flatpak apps work.

### R13 built (2026-12-09)

The rest of R13, built in one run on main, serially, as decided on
2026-12-09 (above), with the whole R13 backlog.

- **Active Directory sign-in** (`accounts.md`, Domain accounts): Samba
  rebuilt with AD support (winbind, `net ads`, MIT Kerberos: new recipes
  krb5, openldap (client only), keyutils, talloc, cifs-utils; Kerberos on
  the image is MIT's throughout). `transom admin domain join|leave`
  (authd: the domain administrator's password goes to `net` in a
  root-only credentials file, never its arguments; `kerberos method =
  secrets only`, as `/etc` is read-only); the `winbind` service; NSS
  `files winbind`; user numbers by `idmap rid` (domain users from
  100000, the same on every machine). authd signs domain users in through
  libwbclient (Kerberos ticket, cached offline sign-in), maps AD groups to
  administrator or standard, everyone else limited, and lets a domain
  administrator approve with their own domain password. The sign-in screen
  gained an **Other user** tile (and refreshes its list when accounts
  change); text console and remote desktop take domain names too; SSH
  stays local-only (`AllowGroups users root` when joined).
- **Network drives** (`desktop.md`, Network drives): kernel SMB mounts by
  transom-volumes, asked by authd; Kerberos (`cifs.upcall`) or a name and
  password; owner-only, `noexec` for limited accounts; File Explorer opens
  `\\server\share` from its address bar (asking for a name and password
  when Kerberos isn't accepted) and has Disconnect; `transom net use`;
  the AD home folder as H: at sign-in; all gone at sign-out.
- **Managed mode** (`accounts.md`, Managed mode): Ed25519 organisation key
  (the update signing format), `transom managed keygen|sign`; SYSVOL
  `transom\{key.pub,settings.ini,settings.ini.sig}` fetched with the
  machine account; the key pinned at join; `/config/managed.ini` laid over
  `system.ini`; managed keys refused by authd and marked in Settings; the
  `managed` service refreshes and writes the hardware inventory to a
  share; leaving the domain ends it.
- **Quill under application control** (`quill.md`): `[scripts] mode =
  open|limited|locked`, `trusted_keys`, `approved_folders`; `transom
  scripts check|sign|keygen`; Quill-for-Transom asks `transom scripts
  check` before running a script and its includes (Quill commits acc832a,
  90f564f on its `linux` branch; recipe pinned to 90f564f); every run
  logged through authd. Step adopts the same rules later, in a Step
  thread.
- **Guest and kiosk** (`accounts.md`, Guest and kiosk): a passwordless
  Guest tile (a limited account, desktop only, its folder emptied before
  and after each session); a kiosk account starting one installed app or a
  page in Jalousie, full screen with no desktop keys, restarted if closed,
  left with Ctrl+Alt+Del and an administrator's password (`transom kiosk
  exit` from a console).
- **Mail** (`desktop.md`, Mail): webmail in Jalousie and Thunderbird from
  Flathub, documented; `mailto:` links to the Mail links page
  (`mail_web`, Settings, Personalise) or an installed mail app.
- **Backlog**: the busy pointer for programs opened from File Explorer
  (until the first window, up to 45 s for a Windows program; also found
  and fixed: `transom-open` exited before its request reached the shell);
  the tray reads `IconThemePath` (Steam's blank icon); a window closed to
  the tray (withdrawn X11 window) loses its taskbar button, a pinned one
  stays without the running mark; the snip tool reworked (no focus
  stolen, Delay menu of 3/5/10 s, a countdown that explains itself,
  Taskbar on/off, hints on the bar, the first-use walk-through, Snipping
  Tool in the start menu); one Tips style across Transom (the snip bar,
  quick settings, the tray, trial mode, the tripwire's question, and a
  switch in Settings, Personalise; `desktop.md`, Tips).

**Test setup**: a second Docker image, `transom-test` (`build/
Dockerfile.test`: the build image plus Samba, python-markdown and
python-dnspython), runs the VM tests, so the test domain controller
(`tests/ad/start-dc.sh`, a Samba AD DC for `corp.test` started inside the
test's own container, reached through QEMU's user network) doesn't put
Arch's Samba where packages are built. `testing.md` has it, and the
hazard that a full rebuild of the build image now fails against the
pinned package snapshot (a newer base image; the existing image is kept).

**Tests**: new `domain-signin`, `domain-managed`, `quill-scripts`,
`guest-mail`, `kiosk`, `desktop-tray`, `desktop-busy-open`, `snip-tool`;
updated `screenshot` (the new bar), `accounts-limited` (the sign-in list
now refreshed), `desktop-tray` (a pinned program closed to the tray),
`wifi-picker` and `wifi-enterprise` (tips off first: the quick-settings
tip moves the tiles), `role-media` (Jellyfin answers `ProductName`; the
match is now case-blind). The full regression (`regress.sh`, 174 tests,
six streams) on the image before the last fix: 168 passed; the six
others were the four tests above (since fixed, passing) and
`jalousie-shield` and `win-keys`, which passed rerun alone (busy-host
timing). After the last fix (the busy pointer through `transom-open`),
on the final image: the eight new tests, `screenshot`,
`desktop-busy-pointer`, `explorer-open`, `accounts-limited`,
`wifi-picker`, `desktop-basic` and `security-tripwire` passed.

**For the real-hardware test**: joining a real AD domain (a Windows
Server domain controller, not only Samba); Thunderbird from Flathub with
a real mail account (the VMs have no internet); Steam's tray icon and
closing Steam to the tray on the M4700; the snip tool's Delay on a menu
of a Windows program (Starsworn's report dialog).

### R14 (planned): accessibility

Decided by the maintainer on 2026-12-06: accessibility (a screen reader,
keyboard-only use, high contrast) is R14, to be designed in detail when
R14 planning starts; more of the Tips experience (design rule 10) if
needed.

Decided with the maintainer on 2026-12-10 (R14 built in one run on main,
serially, at most one helper agent):
- **Screen reader: Orca** (with speech-dispatcher and eSpeak NG), reached
  through the Linux accessibility bus (AT-SPI): Transom's own apps (Slint's
  AccessKit), Jalousie, Flatpak apps; Windows+Ctrl+Enter starts it, as
  Narrator; it works on the sign-in screen and the secure prompt.
- **Also in R14**: the Magnifier (Windows+Plus, in the compositor, so every
  program), sticky, filter and mouse keys, and text and pointer size. Not
  the on-screen keyboard (later).
- **Windows programs** read by the screen reader as far as Wine passes
  them on today (best effort), said plainly in the docs; the Magnifier,
  high contrast and the keyboard features work with them.
- **VPN types**: WireGuard, OpenVPN, IKEv2 (strongSwan) and OpenConnect
  (Cisco AnyConnect, GlobalProtect, Fortinet, Pulse/Ivanti).

Backlog for R14:
- **The build environment brought forward, and kept current** (the
  maintainer, 2026-12-10). The build image (`build/Dockerfile`) starts
  from `archlinux:base-devel`, unpinned, and brings it to one Arch
  Linux Archive snapshot (2026/10/17 since R12): the compilers, headers
  and build tools every recipe is built with. On 2026-12-09 a fresh
  base image could no longer be brought back to that snapshot (`openssl`
  and the newer `openssl-3` own the same files; `testing.md`), so the
  image can't be rebuilt from scratch, only kept.
  - **Move the snapshot to a current date** and pin the base image by
    digest (`FROM archlinux:base-devel@sha256:...`), as one step: a new
    toolchain for every recipe, so a full rebuild of every package, the
    image and a full regression, and a hardware check.
  - **Two kinds of update, both checked on a schedule.** The snapshot is
    the toolchain (compiler fixes, headers in step with Arch's versions,
    which Transom tracks). What ships is the recipes' own pinned upstream
    versions (each checked by signature or hash), so security fixes to
    Transom itself come from recipe updates, not from the snapshot.
    - *Recipes*: a check (a `tools/tb` command) listing each recipe's
      newer upstream releases and known security advisories, run at
      once a quarter and before every release; security fixes taken as
      a patch update (as the R12 patch), the rest at the next release.
    - *The toolchain*: the snapshot and the base image's digest moved
      together at the start of each release (or sooner for a security
      fix in the toolchain), with a full rebuild and regression.
  - Until then the existing `transom-build` image is kept (deleting it,
    or `tools/tb container`, would leave no way to rebuild it).
- **Gaps a new user meets in the first week** (review with the maintainer,
  2026-12-10: things people would call broken rather than missing; each
  checked: none is in Transom today):
  - **Zip files**: File Explorer opens a zip as a folder (browse inside,
    copy out), **Extract all**, and **Send to, Compressed (zipped)
    folder**, as Windows does. Today double-clicking a zip shows the
    folder it is in. libarchive is already a recipe.
  - **A media player**: Transom's own, for video and music (play, pause,
    seek, volume, full screen, a simple playlist, subtitles), the default
    for video and audio files. Today a video or song double-clicked on a
    fresh install shows its folder unless a player was installed from the
    Software app. GStreamer and FFmpeg are already on the image.
  - **VPN**: WireGuard (in the kernel), OpenVPN and IKEv2 (what most
    organisations use; new recipes), a Settings page and a quick-settings
    switch, and in managed mode a VPN set by the organisation. Pressing
    since R13: a domain laptop at home needs the office VPN to reach its
    domain and network drives; `roles.md` already tells server users to
    use one.
  - **Phones**: their storage in File Explorer (MTP), to copy photos off;
    for limited accounts it follows the removable-drive rules.
- **Star Trek Online doesn't install** (the maintainer, 2026-12-10, on the
  M4700 with R13): Steam installs STO's launcher (Cryptic's Arc), but when
  the launcher starts and goes to Arc to download the game itself, the
  whole thing disappears from the desktop. The maintainer suspects it asks
  for access (to C:, to manage the game files) that it doesn't get. Read
  the M4700's logs, find the cause, fix it, and try the whole install and
  a sign-in on the M4700.
  - **Found and fixed (2026-12-10)**: not access but **open files**: Wine
    logged "Too many open files, ulimit -n probably needs to be
    increased" as the launcher's browser processes started, and Proton
    warned of the low limit (4096) and of vm.max_map_count (65530).
    transom-init now sets the open-files limit as systemd does for Arch
    (1024, raisable to 524288) and vm.max_map_count = 1048576. With both
    raised by hand on the M4700, STO installed, patched and started.
  - **Next: clicks in raw-input games**: in the game only a second click
    on the same control registers (keyboard fine; Hexcells, which reads
    the mouse through window messages, fine). Wine's event trace: every
    press and release reaches the window (with GrabPointer=N; without
    it, after the game's ClipCursor the clicks went to Wine's clip
    window), raw button events arrive, raw motion never does in the game
    though the desktop gets it (x11-raw counted 1111 raw motion events).
    Reproduce in a VM with a raw-input mode in wintest and a relative
    QEMU mouse, find whether Transom's compositor (focus churn at the
    first click: WM_TAKE_FOCUS with time 0, Leave/Enter and FocusIn
    between press and release) or Wine is at fault, fix, test.
  - **Taskbar icon**: a Steam game's window (`steam_app_NNNN`) gets its
    icon from Steam's library cache when no start-menu entry claims it
    (the Flatpak's Steam made none for STO).
  - **Clicks, narrowed (2026-12-10)**: the clicks that work are Windows
    double-clicks (a second click within a few pixels), so STO hit-tests
    with its own pointer, built from Raw Input movement, which Proton's
    Wine never gets (its X11 driver set up XInput 2 but never turned raw
    motion on, in every log). Transom delivers it: win-rawmouse (new, a
    relative virtio mouse, wintest's rawmouse mode clipping as STO does)
    passes with Transom's Wine (upstream Wine 11, no raw input patches),
    and the x11-raw counter sees raw motion from Xwayland's relative
    pointer. So it is Proton's X11 raw input. Proton's Wayland driver
    (PROTON_ENABLE_WAYLAND=1) can't help with the Proton on the M4700: its
    log still loads winex11.drv only, and Proton Experimental's files have
    no winewayland at all. Next, the maintainer's choice: another Proton
    (GE-Proton, which ships the Wayland driver, or Proton 10), or
    documenting it as Proton's limit (compatibility.md, STO).
- **Games tried on the M4700 (2026-12-10)**: Saints Row: The Third, Sid
  Meier's Ace Patrol: Pacific Skies (32-bit, mouse only), Hexcells
  Infinite and Starsworn play perfectly. Command & Conquer Remastered
  fails in two ways, both to reproduce in a VM and fix:
  - **its game cursor is invisible** (the hover shows where it is): a
    program's own colour cursor (through Xwayland, a cursor surface)
    isn't drawn, or isn't drawn for this game; wintest to set a colour
    cursor as games do, and a test reading the pixels under the pointer;
  - **keys don't reach the game until it is clicked** (Esc didn't skip the
    videos): a window opened by a program started from another (Steam,
    the EA app) doesn't get the keyboard; Windows gives it, as the
    program the person started. Check the compositor's focus rule for
    new windows of another process.
  - **Found and fixed (2026-12-10, `win-cursor`)**: a game's borderless
    window is override-redirect in X, which the compositor raised but
    never gave the keyboard; with the launcher's window gone, the keyboard
    was on nothing until a click. Such a large window now gets it when no
    X11 window has it. The same test showed the program's own colour
    cursor missing (the desktop's arrow instead) until the window had the
    keyboard, and shown after the fix; a plain X11 program's colour cursor
    always showed. To be confirmed with the game on the M4700.
- **Anno 2070 through Ubisoft Connect** (the maintainer, 2026-12-10, R13
  on the M4700): the launcher's sign-in took the password but not clicks
  the first time; the second time its password box took no keys (the
  compositor's record afterwards: the keyboard on nothing). The R14
  keyboard fix covers a borderless window mapped with the keyboard on
  nothing, and `win-cursor` now also checks one clicked while another X11
  window has the keyboard (passes). To retry on R14; if it still fails, a
  PROTON_LOG=1 run with the launcher left open, to read the focus over SSH.
- **Euro Truck Simulator 2** (the maintainer, 2026-12-10, its native Linux
  build through Steam on the M4700 at 125%): clicks landed below and right
  of the pointer. The game hides the X cursor and warps the pointer;
  XWayland turns a warp into a pointer lock with a position hint in its
  own coordinates (the screen's real pixels), which smithay passes on
  unconverted, so the compositor put the pointer 1.25 times as far from
  the window's corner. Fixed: the hint divided by the client's scale and
  placed on the surface where it is drawn (`x11-warp`, at 125%, failed
  with the jump before: 154 right and 104 down).

### R14 built (2026-12-10)

R14, built in one run on main, serially, as decided on 2026-12-10 (above).

- **The build snapshot moved** to 2026-12-09, the Arch base image pinned by
  digest with it (`build/Dockerfile`); about 90 recipes follow Arch's
  current releases (kernel 7.3.7, OpenSSL 4.1 with openssl-3 beside it).
- **Accessibility** (`accessibility.md`): Orca through speech-dispatcher
  and eSpeak NG, at the sign-in screen too; Transom's windows on the AT-SPI
  bus through transom-a11y (Slint's AccessKit bridge, ported) and a
  patched accesskit_unix (at-spi2-core 2.62 dropped the property 0.21
  waited for); the Magnifier, sticky, bounce, slow and mouse keys,
  pointer and text size, high contrast (with a Wine patch so Windows
  programs see it); Settings, Accessibility; the Windows shortcuts.
  Limits documented: Fluent's colours can't be made pure black and white;
  text size reaches only DPI-aware Windows programs; Windows programs are
  read as far as Wine passes them on.
- **Zip files and other archives** in File Explorer (libarchive), **Media
  Player** (GStreamer; GStreamer gained its sound outputs, which it never
  had), **VPN** (WireGuard, OpenVPN, IKEv2, OpenConnect; openresolv for
  DNS), **phones** (MTP through android-file-transfer, as drives that
  wait to be opened).
- **Games** (the SteamOS comparison and the maintainer's M4700 runs): open
  file limits as SteamOS (Star Trek Online wouldn't install),
  vm.max_map_count, split-lock mitigation off, more inotify instances,
  steam-devices' udev rules; a game's borderless window gets the keyboard
  (C&C Remastered); XWayland's pointer-lock hint converted from its scale
  (ETS2). STO's clicks stay Proton's (its X11 driver never turns raw
  input on), the maintainer's choice of next step.
- **Fixed on the way**: the shell crashed showing a notification after one
  had hidden; notifications could show the last one's text (Slint's
  partial drawing); File Explorer's dialogs were missing their text fields
  (Extract all, network sign-in); phones were never found, then forgotten
  as soon as opened; Shift five times couldn't turn sticky keys off.
- **The regression run** found what the snapshot move changed: kernel 7.3
  panicked at power-off with two display devices (unregistering the
  console's framebuffer remaps the consoles to the other one without
  opening it, leaving a NULL fbcon_par: fixed by fbcon-null-par.patch in
  the kernel recipe), printed a crash's note above the crash
  (its log is printed from a thread now; both go through it), CUPS
  2.4.21's test printer checks the Host header, and the snapshot's
  libslirp answers the test DC's DNS itself (tests adjusted); and what R14
  did: high contrast turned off took a bottle's own colours away (now
  kept and put back), Media Player took video from the busy-pointer
  test's app, and the broken-update maker damaged transom-boot.
- **Tests**: fifteen new (testing.md, Current tests), and hand checks for
  what a VM can't hear or time (testing.md, By hand: accessibility).

### R15 (planned): polish and release readiness

Agreed with the maintainer on 2026-12-10: R15 is polish and getting ready
for the release process (legal work aside): the hardware-test builds'
SSH removed from release builds, and the items below.

Polish (from the review of 2026-12-10):
- **Calculator** (standard and scientific, as Windows').
- **Clipboard history** (Windows+V: the last items copied, pinned ones
  kept) and **the emoji picker** (Windows+.).
- **Night light**: a warmer screen in the evening, on a schedule or from
  sunset (the compositor's gamma ramps), in quick settings as on Windows.
- **A problem report**: one action (Settings and `transom report`) putting
  the hardware report, recent logs and the version into one file the
  person can read before attaching it to a forum post; nothing sent by
  Transom itself (no telemetry).
- **Safely remove drives from the tray** (the maintainer, 2026-12-11): a
  tray icon while a USB drive (or phone, memory card) is connected, its
  menu listing each one to eject, as Windows' "Safely Remove Hardware",
  so a stick can be ejected without opening File Explorer again (it is
  closed as often as not by then). The eject itself is File Explorer's
  (`transom eject`, through transom-volumes); its answer ("E: can be
  removed now", or why not) comes as a notification, the tray having no
  window to show it in.

Game test set (the maintainer, 2026-12-10): rather than many games one by
one, a set chosen by the paths games take through Transom (input,
display, launchers), each problem found becoming a VM test (as
win-rawmouse for STO's raw input). Candidates from the maintainer's
library: Command & Conquer Remastered, Mass Effect Legendary Edition (EA
app launcher, mouse-look), Saints Row: The Third (DirectX 9 full screen),
EVE Online (CEF launcher), Euro Truck Simulator 2 (also a
native Linux build), Star Trek Online (raw input), Hexcells Infinite
(works). Old and light ones on the M4700, heavy ones on the RTX 2070
desktop. No controllers; the VR headset when there is room (Valve's
steam-devices rules are in from R14).

Decided (the maintainer, 2026-12-14; the questions were from the same
review):
- **Automatic updates, as Windows does.** A home computer downloads an
  update in the background (not over a metered connection), installs it
  into the spare slot unattended, and the tray says *Restart to finish
  updating*; it starts at the next restart, with GRUB's fallback as now.
  Checked daily while running, not only at start-up. Settings can turn it
  back to notify-only. Managed computers do the same from the
  organisation's mirror unless managed mode turns it off; a server
  installs but starts the update only at a restart someone chooses.
- **A forgotten administrator password: both ways.** A recovery key is
  shown at installation (to write down or save to a USB drive) and opens
  *Forgot password* at the sign-in screen; without it, *Reset a password*
  on the installer USB stick. Saved passwords are lost either way, by
  design; an encrypted data disk still needs its own passphrase.
- **Start over: remove everything**, from Settings (an administrator, on
  the secure prompt) and as a boot menu entry for when nobody can sign
  in; it asks twice and names what goes. No "keep my files" variant.
- **English only for the first release**, said plainly on the site and in
  the installer; strings kept ready for translation; region settings
  checked for Australian, New Zealand, British, Irish, American, Canadian,
  South African and Indian date and number formats.
- **Basic touch, tested**: tap to click, drag, two-finger scroll, a long
  press for the right-click menu, a VM test, and the maintainer's try on
  the Dell Inspiron 5379 (passed 2026-12-15, live USB, after sleep too). No on-screen keyboard, rotation or tablet mode
  yet, said so.
- **Anti-cheat**: the statement on the installer's first screen, the
  release page and `compatibility.md`, linking to a public list of such
  games; and a one-time notice when a game whose files carry a known
  kernel anti-cheat (EasyAntiCheat, BattlEye, Vanguard) is first started.
  Star Trek Online was tried on the M4700 (R14; a Proton matter).
- **Release readiness brought into R15**: the source archives (`tbuild
  sources`), CONTRIBUTING.md and SECURITY.md, the release signing key and
  a spare made offline, and the recipe check. **The supply-chain refresh
  is quarterly, not monthly** (the maintainer: new stability without
  maintenance overlapping updates): recipes and the toolchain checked and
  moved once a quarter and before each release; a security fix still
  comes as a patch update at once.

### R15 built (2026-12-14)

R15, built on the `r15` branch in one run, as decided the same day
(above).

- **Polish**: Calculator (`desktop.md`: Standard and Scientific, as
  Windows'); clipboard history (Windows+V; off until turned on, pinned
  items kept) and the emoji panel (Windows+.), one shell panel over
  wlr-data-control, the compositor sending Ctrl+V (transom_shell_v1
  `paste`); night light (the compositor's gamma ramps, on, sunset to
  sunrise from the time zone's city, or set hours; quick settings tile,
  Settings, Display); the problem report (`transom report`, Settings,
  System); the tray's eject icon.
- **Decided items**: automatic updates (`updates.md`: the update-check
  service stays on and has authd install found updates unattended, not
  over metered connections; the tray's *Restart to finish updating*); the
  recovery key, the sign-in screen's Forgot password, Reset a password on
  the USB stick, and Start over from Settings or the boot menu
  (`accounts.md`); English only, said in the installer, and the region
  (`[system] region`, eight English-speaking countries' formats, their
  locales in the new `glibc-locales` recipe); touch as the mouse
  (`desktop.md`, Touchscreens); the anti-cheat statement in the
  installer and `compatibility.md`, and a one-time notice per game found
  with anti-cheat.
- **Release readiness**: `tbuild sources` and the advisories in `tbuild
  upstream` (`recipes.md`; the refresh is quarterly); CONTRIBUTING.md and
  SECURITY.md; the release update key and its spare trusted beside the
  development keys, the Secure Boot release keys made and kept back;
  `tbuild image` refuses transom-hwtest (SSH, the developer's key) in any
  image but the hardware test one.
- Found on the way: a change to glibc's recipe makes every package built
  against it stale (tbuild's build key includes its dependencies'), so
  the new locales are a recipe of their own; Jalousie's source archive
  holds CEF as a binary (an LGPL question, under Before the first public
  download).

### R16 (planned): feature-complete

The plan to release (the maintainer, 2026-12-15): **R16** finishes the
features and fixes, signed with the development keys and given a short
soak; then **the release logistics** (where the ISO is downloaded from,
the websites, the sample Quill Server Pages site: "Before the repository
goes public"); then **R17, the release candidate** (below), the build
that ships; then step 18, the first public release. Earlier the same day
R16 was to be the release candidate; it moved because the default update
address waits on the hosting decision, and any change after the long
soak means soaking again, so both belong to the last build. R16 is built
once the maintainer's R15 testing is done (not urgent).

- **Fixes from the maintainer's R15 testing** (passed 2026-12-15: touch
  on the Inspiron 5379, night light on the M4700; passed 2026-12-16 on
  the M4700: the recovery key, and an automatic update to a test update
  with no code changes, serial 1797312370, found by the daily look and
  installed by itself).
- **Change your password in Settings** (found by the maintainer,
  2026-12-16: only `transom password` in a terminal could). Settings >
  Accounts: your own row gets **Change password** (current password, new,
  new again; at least 8 characters), through authd's existing `password`
  message as `transom password` uses, so the sign-in keyring is wrapped
  again and Jalousie's saved passwords stay readable; the recovery key
  is the computer's and stays valid. A domain account's row says its
  password is changed in the domain instead. For an administrator, other
  rows get **Set a new password** (the secure prompt, as `transom admin
  account password NAME`), saying first that that person's saved
  browser passwords can't be read afterwards. A VM test: change it in
  Settings, sign out, the old password refused, the new one accepted,
  the saved passwords still there. accounts.md says where.
- **Video calls: the camera and microphone in Meet and Teams** (found by
  the maintainer on the M4700, 2026-12-15). In a Teams call from
  Jalousie, sound worked both ways but there was no video either way and
  no self-view; Meet showed no preview and the microphone as muted. The
  webcam and microphone themselves work in Jalousie (the WebRTC project's
  getUserMedia and volume pages, on the M4700). Found in the VM
  (`jalousie-permissions`, tests/web/perm.html): the Permissions API
  (`navigator.permissions.query`) says `prompt` for the camera and
  microphone before Allow, after it and after a reload with the answer
  remembered, where Chrome says `granted`; calling sites read it before
  asking, the likely cause. Fix: Jalousie's remembered and given answers
  reported through it (granted, denied), the test then expecting them;
  then the maintainer's Meet and Teams calls again. **Teams video also
  needs H.264**, which the ready-made CEF builds leave out (Teams'
  "no video codecs in common", as in Fedora's Chromium, 2024): R16 says
  so plainly in browser.md and compatibility.md and checks Meet, Zoom's
  and Webex's web clients and a Teams Flatpak. Decided 2026-12-15: no
  own CEF build with H.264; Teams video stays a known gap.
- **A video-call test** (the maintainer, 2026-12-15), after the fix
  above: real calls between Jalousie on the M4700 and the maintainer's
  other device, in Google Meet, Teams, Zoom's web client and Webex's web
  client, each checked both ways for sound, the camera (self-view and
  the other end's picture) and sharing the screen; Teams' video is
  expected to fail until H.264 is decided, and is said so if it does.
  What works is written in compatibility.md.
- **A short soak** (a few hours: desktop, Wine, sleep and wake, an
  update, server roles) on R16 with the development keys; the full one
  is R17's.
- **A hexagonal background** (the maintainer, 2026-12-15, for a more
  technical look): the dark background's carbon-fibre weave (a 16 px
  checker of shaded squares, `carbon.svg`, which reads as brickwork) is
  replaced by a honeycomb tile, keeping the near-black greys, the shading
  and the glow. Both copies change: the desktop's
  (`transom-desktop/ui/icons/carbon.svg`, shell.slint) and the sign-in and
  lock screens' (`transom-compositor/ui/carbon.svg`, screens.slint). The
  tile must repeat without seams in the software renderer, so its size is
  whole pixels (a honeycomb repeats every 3 sides across and √3 sides
  down, so the side is picked to make both near-whole, then the tile is
  checked on the VM and the M4700). The light shade stays plain (the
  maintainer, 2026-12-15). design.md and desktop.md
  say "carbon-weave" and change with it.
- **The pack's name where people see it** (the maintainer, 2026-12-15:
  "non-free" read as "costs money"; it is Debian's word for "not open
  source"). The installer's checkbox, the boot menu's entry, the start-up
  messages (`transom-boot`), `transom firmware` and the manual say
  **manufacturer drivers and firmware**, explained once as "closed
  source, free of charge" (the checkbox: "Use manufacturer drivers and
  firmware (closed source, free of charge; most PCs need them for
  graphics, Wi-Fi or sound)"; the boot entry: "Transom without
  manufacturer drivers"). File names, `nonfree.erofs`, `/usr/lib/nonfree`,
  `transom admin firmware on|off` and the settings keep their names
  (scripts and tests use them). Tests that look for the old words change
  with it.
- **Pinch to zoom** (the maintainer, 2026-12-15, after the Inspiron
  5379's touch test): two fingers spreading or closing zoom in or out,
  sent as Ctrl and the wheel (as Windows sends a touchpad's pinch), so
  Jalousie, Photos and Windows programs that zoom on Ctrl+wheel follow
  them. `touch.rs` tells a pinch (the fingers' distance changing more
  than their middle moves) from a scroll; one gesture stays the one it
  started as until the fingers lift. A touchpad's pinch (libinput's
  pinch gesture) does the same. Tests: unit tests on the gesture choice
  and the steps, a VM test pinching on QEMU's touchscreen in Photos and
  Jalousie; the maintainer tries it on the Inspiron if it's to hand.
  desktop.md's Touchscreens section changes with it.
- **Mark up from Photos, and a Pen** (the maintainer, 2026-12-15; no
  Paint program: painting, layers and filters stay with Pinta, Krita and
  GIMP from Software, as Photos' design said). Photos gets a *Mark up*
  button that opens the picture shown in the screenshot markup window
  (`transom-screenshot edit FILE`, which takes any picture); saving there
  asks before replacing, as for a snip, and Photos shows the saved
  picture when the window closes. The markup window gets a **Pen** for
  freehand drawing (in the five colours, with Undo and Redo, as the other
  tools; its key after Black out's). Tests: a VM test marks up a picture
  from Photos with the pen and checks the saved pixels; the manual's
  Photos and markup sections say so.
- **™ where the names are first seen**: "Transom™" on the installer's
  welcome page, Settings > About and the website, "Jalousie™" in its
  About page; once per screen, not in every title bar or menu (the
  Transom application was filed 2026-12-15; ® waits for registration).
- **Jalousie's repository public** and its recipe moved to it, and Quill
  builds published as downloads (its recipe fetching a release by hash),
  so anyone can build the image without Quill's source. Decided
  2026-12-16 (the maintainer): R16 prepares both (the recipes fetch from
  GitHub by hash; the Quill release is made ready), and they are made
  public with Transom in the release logistics, nothing visible before.
- **Sonos (roadmap step 17)**, brought into R16 by the maintainer: it
  tests ways Transom hasn't been used yet (devices found on the home
  network by multicast, a device calling back into the computer, a
  speaker reading a share). The maintainer's Sonos gear arrived
  2026-12-15. Sonos now steers people to its web app (play.sonos.com),
  and its desktop app looks to be on its way out, so in order:
  1. **The web app in Jalousie**: rooms, volume, playing, grouping.
  2. **The Windows desktop app in a bottle**, if Sonos still offers it:
     finding the speakers (SSDP multicast) and their event callbacks
     (UPnP, into the computer) through Transom's firewall and the bottle
     sandbox, without opening more than the home network needs.
  3. **The music library from Transom's share**: a Sonos speaker playing
     files from the Public share (Samba; Sonos needs SMB 2 or 3).
  4. A small native controller (UPnP/SOAP: rooms, grouping, volume,
     queue) only if 1 and 2 both fall short, as design 5.7 says.
  Each problem found becomes a VM test where it can (a stand-in speaker
  answering SSDP and UPnP in the test VM), as the game test set does.
  Agreed 2026-12-16 (the maintainer): the build PC may find the
  maintainer's speakers and read them, and briefly test play, pause, next
  and volume at a low volume, putting things back afterwards; on the
  M4700, copying R16's test updates and installing Sonos's Windows app in
  a bottle are allowed (no reboot without asking).
- **Desktop widgets** (the maintainer, 2026-12-15, for polish; details
  confirmed the same day):
  - **Where:** on the desktop, over the wallpaper, where the person puts
    them (like Windows 7's gadgets; no Widgets panel). Added from the
    desktop's right-click menu (a gallery); each has its own menu (size,
    settings, remove). Dragged by mouse or touch, kept per account and per
    screen; seen when windows are moved aside or with Windows+D.
    Follow light and dark and the accent; reachable by keyboard and
    Orca; nothing redrawn while covered.
  - **Every widget's look** (the maintainer): its background's
    transparency set freely, from none up to fully transparent; and,
    optionally, borderless (no frame, shadow or rounded edge, only the
    content) for a clean look. Text over a fully transparent background
    keeps a soft shadow (a setting) so it stays readable on any
    wallpaper.
  - **Built for later Quill-page widgets** (the maintainer: later, but
    designed for now): a widget is a kind plus its settings, so a widget
    made as a Quill page can be added as another kind without rework.
  - **Clock widget:** analogue in a few styles (such as classic with
    numerals, minimal with ticks only, a station clock, and a modern
    dotted face) or digital with a choice of fonts (open-licensed ones
    shipped with Transom, such as the system font, a light display font,
    a monospaced one and a seven-segment style), three sizes, seconds optional,
    the date, 12 or 24 hours from the region, up to three more time
    zones labelled by city, and the next alarm; a click opens the Clock
    app.
  - **Clock app** (as Windows' Alarms & Clock): alarms (name, time,
    repeat days, sound, snooze), several named timers, a stopwatch with
    laps, and a world clock. An alarm rings as a notification with sound,
    on the lock screen too. Alarms wake the PC from sleep where its
    hardware allows (the RTC wake alarm; not from hibernation or off):
    on mains power always, on battery only if a setting allows it.
  - **Sonos widget:** for a room or group, what's playing (cover, title,
    artist), play or pause, previous and next, volume, and a choice of
    room; speakers found on the home network only, and asked for news
    only while the widget is seen (no firewall change). The first piece of
    the native controller (Sonos, above), whatever the Sonos app does: a
    bottled Windows app can't show Windows widgets.
  - **Weather widget:** now and the next days, from MET Norway (yr.no;
    free for any use with no account, credited in the widget and sending
    only "Transom" as the program's name), the place chosen from a city list kept on the computer (the
    time zone's city to begin with), so only rounded coordinates are
    sent; units from the region.
  - **System monitor widget:** processor, memory, graphics and network
    with small graphs, as Task Manager reads them, updated only while
    seen; a click opens Task Manager.
  - **Sticky notes:** notes on the desktop in a few colours, plain text
    with simple lists (no bold or pictures in R16), saved as files in Documents (so File history
    keeps them).

#### R16 built (2026-12-16)

Built on the branch r16 and merged; signed with the development keys.

- **Done**: the Permissions API fix (Jalousie f2d3a6f; `jalousie-permissions`
  now sees granted, granted after a reload, prompt once forgotten); Teams'
  video written up as a known gap (browser.md, compatibility.md); Change
  password and Set a new password in Settings (`settings-password`); the
  honeycomb; the "manufacturer drivers and firmware" name everywhere a
  person sees it (an installed system's boot entry is renamed at its next
  update); pinch to zoom (`touch`'s pinch steps); Mark up from Photos and
  the Pen (`photos-markup`); ™ on the installer's welcome page, Settings >
  System's new About line and Jalousie's About; Jalousie fetched from its
  GitHub repository by commit and Quill as a ready-made build by hash
  (tools/make-quill-release; the Quill download and both repositories go
  public at the release); licences.md's doubled label.
- **Widgets** (`widgets`, `widgets-sonos`): the gallery, the clock (four
  analogue faces, digital in four fonts, other cities, the next alarm),
  weather (MET Norway; places from a GeoNames list on the computer),
  Sonos (mDNS through avahi and UPnP: read on the maintainer's own S2
  speakers, and the group volume set and put back on an idle room), the
  system monitor and sticky notes; any transparency, borderless, text
  shadow; nothing asked while covered.
- **The Clock app** (alarms, timers, stopwatch, world clock), its alarms
  and timers rung by the shell, on the lock screen too, and the next
  alarm waking the computer through the clock's wake alarm (`clock-alarms`).
- **Sonos' Windows app in a bottle** (step 2): Sonos still offers it (S2
  90.0, S1 57.23, 2026-12-16), and its InstallShield wizard runs in a
  bottle to the end (language, welcome, licence, Install), but stops with
  "The wizard was interrupted before Sonos could be completely installed"
  (in the VM; Wine's log has no error line). Not pursued further in R16:
  the widget (the native controller's first piece, step 4) and Sonos'
  web app cover control; an MSI log (`/v"/l*v"`) is the next look if
  wanted. The web app in Jalousie (step 1, a Sonos account) and the
  library from the Public share (step 3, the Sonos app on a phone) are
  the maintainer's to try on the M4700.
- **Checked**: the full regression (209 tests; 197 passed in the parallel
  run, nine more alone, and three wallpaper colour checks moved to the
  honeycomb's colours, then passed); a 3-hour desktop soak with widgets
  on the desktop (100 samples, nothing growing: the shell about 40 MB,
  2408 MB available at the start and 2333 MB at the end). Build serial
  1797385587, staged with its update.
- **On hardware** (2026-12-16): the live ISO on the Inspiron 5379: pinch
  and stretch on the touchscreen, and Mark up, work; the widgets work, and
  the Sonos widget found all three of the maintainer's rooms.
- **After that first look** (2026-12-16): a widget's see-through
  background was solid at every setting short of 100 % (Slint's
  `color.alpha` is 0-255, not 0-1; the sticky note showed it, the others
  too); notes put at the screen's top for good when the shell started
  before the wallpaper had its size; the clock's faces: the old Minimal is
  Basic, and Minimal is now the hands alone; the date in full (16 December
  2026, by the region); `widgets-look` checks all of these. **Speakers**
  (step 17's native controller, since Sonos' Windows app won't install in
  a bottle): rooms and groups, what plays with shuffle, repeat and
  seeking, the group's volume and each room's, grouping, the queue
  (play from, remove, clear, save as a Sonos playlist), Sonos Favourites,
  Sonos playlists and the music library (browsed, searched), each played
  now, next, at the end or in place of the queue; the widget opens it on
  its room (`speakers`, against two stand-in speakers). Music services
  can't be browsed (only Sonos' apps are let in): their favourites and
  Sonos playlists play. Read on the maintainer's three S2 rooms (no
  controls touched): rooms, queues from Spotify and Amazon Music with
  their covers, the default favourites shown as Sonos' app's own.
  Build serial 1797427183: the full regression (211 tests; 199 in the
  parallel run, the rest alone, update-esp after its update disk was made
  again for the new build), staged with its update.
- **On the M4700 (the maintainer, 2026-12-17)**: the update to
  1797427183 installed; widgets as expected, part transparency included,
  and the hands-only Minimal clock. Teams in the unofficial Teams for
  Linux Flatpak: a full call, video and sound both ways. Teams in
  Jalousie: sound, and the camera's preview before joining, but both
  pictures blank once connected (H.264, the known gap).
- **Later on 2026-12-17**: an alarm woke the Inspiron from sleep (lid
  closed) on time, on the hardware test disc with the logs read over
  SSH (keyboard, touchpad and touchscreen back after it). Meet in
  Jalousie sent neither picture nor sound (the other end Chrome on
  Windows, or Jalousie on the Inspiron) while playing theirs; the WebRTC
  project's pc1 page called itself with video on the M4700. Cause:
  Jalousie's screen-sharing lines locked MediaStreamTrack's `stop` and
  `clone` and getDisplayMedia, and call sites' strict-mode wrapping of
  them threw; fixed (Jalousie a561231), with `jalousie-call` (new: a
  call with itself per codec, a wrapping page, `chrome://` typed). The
  address bar sent `chrome://` addresses to the search engine; fixed
  (Jalousie 03f5c18). A hang after a long sleep on the Inspiron (live
  disc, keyboard and touchpad dead, no logs kept) didn't come back on
  the hardware test disc so far.
- **With the fix (build 1797500715, the maintainer, 2026-12-17)**: Meet
  in Jalousie made and received calls, picture and sound both ways
  (M4700 against Chrome on Windows). Teams in Jalousie still has no
  video (H.264, as decided; Teams for Linux has it).
- **Zoom's and Webex's web clients aren't tested** (no accounts to test
  with): left to people's reports after release (the maintainer,
  2026-12-17). The Sonos widget's play, pause and skip checked on the
  real rooms.
- **The Inspiron slept 8 h 17 min overnight and woke normally** (the
  maintainer, 2026-12-18; hardware test disc, logs read over SSH):
  keyboard, touchpad and touchscreen back. The earlier hang after a long
  sleep (live disc, no logs) hasn't come back; taken as a one-off unless
  seen again. A lead if it is: going to sleep, the Wi-Fi card's firmware
  (ath10k, QCA6174) timed out removing its key (-110); it recovered this
  time, but a device that doesn't resume holds back everything after it.
  It slept and woke again on 2026-12-18 (4 h 33 min, idle): clean, the same
  Wi-Fi time-out going to sleep, and 17 correctable PCIe errors from that
  card over the morning (the hardware put them right).
- **Still to do for R16**: Speakers' grouping on the real rooms, Office's
  web apps in Jalousie, the library from the Public share.

### R17 (planned): the release candidate

After the release logistics (the maintainer, 2026-12-15): the build that
ships, with nothing new in it but what is below and fixes.

- **The default update address: set** (2026-12-27; it was empty, so
  automatic updates did nothing until it was set). The address was decided
  (2026-12-19): `https://download.commandline.com.au/transom/update`, on
  Cloudflare R2. Tried with a whole update at a temporary place there, with the
  power cut partway: it went on from 516 MB, and started. To be set with the
  release key, as the first published update needs it.
- **A release-signed build, end to end**: the image and update signed
  with the release key, the Secure Boot release key in the image and
  used for signing, the development keys' public halves out at the first
  public release, and the test PCs enrolling the new key (MokManager).
  The release keys are on two YubiKeys (made 2026-12-27, attested, and
  their public halves and certificates in the image), not in files:
  `updates.md`, Release keys on YubiKeys.
- **ICU and unixODBC added** (the maintainer, 2026-12-20), so StepHub's SQL
  Server and Teradata connections work on Transom, and Jellyfin sorts titles in
  every language: 22 MB on the disc and in an update (about 1%). Before the
  signed release, as they mean another round of building and testing.
- **SSH out**: no hardware-test image released, and my root SSH key
  taken off the maintainer's machines (as "Before the repository goes
  public" lists).
- **Last fixes and polish** from R16's testing and the logistics.
- **After the soak, before the release** (the maintainer, 2026-12-28: small
  enough not to need another soak), found scanning on the M4700 during it:
  - **Scan: paper size.** The scanner app passes no scan area, so a
    scanner scans its largest one: the Canon's feeder gave US Legal pages
    (8.5 x 14 in, 2550 x 4200 at 300 dpi), and the PDF's pages are Legal too.
    A paper size choice in the scan window (A4, Letter, Legal, A5, Foolscap,
    the whole glass), kept as the default and changeable for each scan;
    A4 by default (Letter for the US, Canada and Mexico, from the region).
    Passed to scanimage as the scan area (`-x`/`-y`, within what `-A`
    allows), and the PDF's pages are that size, the picture scaled to fit.
    Done 2026-12-30: the sizes a source takes (by its `-x`/`-y` ranges),
    kept in `~/Settings/scan.ini`, from the glass's corner or centred across
    a feeder; the PDF's pages are the area scanned (unit test).
  - **The session's log grew for as long as a session ran** (found by the
    release candidate's VM soak, 2026-12-29: `/run` up about 4 MB a day under
    constant clicking; on the M4700, half a megabyte in two days of ordinary
    use). `desktop.log` is in memory and nothing trimmed it; the compositor
    wrote a line at every click. Now: clicks are logged only at debug level,
    transom-login opens the log for appending, and the compositor moves a log
    past 4 MB to `desktop.old.log` every five minutes (`log_cap.rs`, with a
    unit test). Wanted before the release by the maintainer, as anyone's own
    soak would find it; a 12-hour VM soak to confirm.
  - **Scan: a greyscale scan saved as a PDF shows the left third of each page
    stretched three times wide** (in Jalousie, as in anything built on
    PDFium). The PDF says its pictures are grey (`/DeviceGray`), but their
    JPEGs have three colour channels: `scan.rs` hands the image crate's
    `JpegEncoder::encode_image` a `DynamicImage`, whose pixels are RGBA, so it
    always writes colour. Colour scans are right. Fix: encode the picture's own
    bytes with its own colour type (`encode(bytes, w, h, L8 or Rgb8)`), and a
    unit test that the colour space a PDF names matches its JPEGs' channels,
    for grey and colour scans. Done 2026-12-30 (`scan::jpeg`, used for saved JPEGs
    too, which were three-channel grey).
  - **The accessibility shortcuts ask before turning a setting on** (found
    on the M4700 during the soak, 2026-12-29: mouse keys came on unnoticed,
    so the number pad moved the pointer). Left Alt+Left Shift+Num Lock
    (mouse keys) and Left Alt+Left Shift+Print Screen (high contrast) turn
    their setting on at once, with only a notice; Windows asks first ("Do you
    want to turn on Mouse Keys?"). They should ask too, Yes by Enter, No by
    Esc; turning off needs no question. Done 2026-12-30: the compositor asks
    with `transom-pick ask --enter-grants` and writes the setting after a
    yes (not on the sign-in screen, where no program runs); `access-keys`.
  - **Jalousie: downloads** (found on the M4700 during the soak,
    2026-12-29). A site's download opened in a new tab left that tab blank
    and open, saved without a question, and could stall once another tab
    was chosen. The cause of the stall: Jalousie's memory limit
    (`memlimit.rs`, 40% of the computer's) counts the cgroup's
    `memory.current`, which includes the file cache, the downloaded files'
    own pages that the kernel can drop at any time. On the M4700 it was
    counted at 13.2 GB of a 12.5 GB limit, 12 GB of it file cache and under
    1 GB its own, so `check_budget` unloaded the background tabs every
    three seconds, the blank one the download came from among them; with
    its page closed, CEF tells nothing more about the download (the panel
    stops, Cancel can't reach it). The fix, the maintainer's way:
    - **Ask first:** a question in the window, with the file's name, size and
      site: *Save* (to Downloads), *Save as…* (`transom-pick`), *Cancel*;
      the setting "Ask before each download", on by default.
    - **The blank tab goes:** a tab opened only for a download (nothing
      shown in it, no history) closes once the question is answered, as
      Chrome's does.
    - **The download manager keeps the page:** a page with a download going
      is never frozen or unloaded; closing its tab hands the page to the
      download manager, hidden, until its downloads end (progress and
      Cancel keep working).
    - **The memory count leaves out the file cache:** `memory.current` less
      `inactive_file` (`memory.stat`), so big downloads and big files read
      don't unload tabs.
    - **The programs it starts are waited for:** the M4700's soak found 12
      zombies, all Jalousie's: `transom-notify` ("Download finished") and
      `transom-explorer` (Show in folder), started with `spawn()` and the
      `Child` dropped, so never reaped while Jalousie runs. Every program it
      starts is waited for (on a thread, or started twice-forked).
    - A VM test: a large download from a new tab (the question, the tab
      gone, the download done with the cleanup forced meanwhile, and no
      zombie after its notice).
  - **Window titles out of the normal log:** the compositor logged each
    window's title at info level as focus and the pointer moved, a
    browser's being the page's title; people attach logs to reports. Done
    with the log fix (2026-12-30): the lines stay (they find focus faults),
    the title is in them only at debug level (`log_cap::title`, unit test),
    an X11 window named by its class instead.
  - **Trying the fixes on the M4700** (the maintainer, 2026-12-31): the
    scan paper size, grey PDFs, the shortcut question and the download
    question all work. Four things found, three fixed before the
    release:
    - **A tab opened for a download gave way to the next tab, not the
      page it came from.** Tabs now remember the tab whose link opened
      them, until they are left for another (as in Chrome); when one
      goes, closed or handed to the download manager, that tab is chosen
      again.
    - **The downloads button showed that downloads were going, not how
      many.** It has a count, as the shield's: those going and those
      waiting for an answer.
    - **Save sometimes didn't take a click, more with many downloads
      going.** The panel was made again at every progress update (several
      times a second), so a button pressed could be replaced before the
      press ended and the click was lost; Cancel in the list too. Now,
      while nothing comes, goes or changes state, only the figures change
      in place. Each question's 500 ms guard runs from when it showed,
      not from when the panel opened.
    - **Noted, not fixed: one "Invalid argument" from the scanner**
      (Canon TS9500 series, the feeder, colour then greyscale). The log
      shows `scanimage: open of device airscan:… failed: Invalid
      argument`: sane-airscan couldn't open the scanner at that moment,
      before any option was set; the same command worked at the next
      Scan, once the feeder was put back (a "Document feeder jammed" came
      earlier the same evening). If it comes again: the scanner's state
      after a jam or a feeder job is the first suspect; a retry after a
      few seconds when opening fails would hide it.
  - **1.0 on the M4700** (2026-12-31; release-signed, the development keys
    left out, SSH gone with the hardware-test build). Found there, fixed
    before 1.0 goes public:
    - **It said "Transom 0.1 (development)"** in Settings and at sign-in:
      `os-release` was a fixed file in transom-base. tbuild writes it now
      from the image's version ("(development)" unless release-signed);
      live-bios and the release check look at it.
    - **No button to look for updates** (only `transom update check` in
      Terminal). Settings, Updates now says what runs and where updates
      come from (with Transom's own address beside a changed one: the
      M4700's still pointed at a folder on its D: from testing), with
      Look for updates now and, when one is there, Install it now (on the
      secure prompt). Test settings-updates.
    - **File Explorer's This PC showed C: nearly full** (5 GB free) after
      files had been moved off: it read the drives' free space only when
      it opened or a drive came or went. It reads it again every 5 s
      while shown, in the background.
    - **The data disk kept 5% for the system** (ext4's default: 11.5 GB of
      the M4700's 230 GB nobody could use). The installer formats it with
      1%, and an older disk is changed once at start (`tune2fs -m 1`).
- **A stability soak** of 24-72 h on the release candidate (desktop,
  Wine, sleep and wake, updates, server roles), as agreed for every
  release; the last full ones were in R12. A fix after it means soaking
  again.

- **The icon from the brand package: done** (2026-12-19): the approved
  identity, v1.0, redrew the emblem (a hair different in proportion, the
  darker orange `#DF4D00`), so the site and the desktop show the same one.
- **The paused-program window** (the ransomware tripwire's question): fixed
  2026-12-19. Its buttons were cut off while the tip showed (the text now
  scrolls above them), and it says that File history has the files from
  before only when there is a backup. The first click on *Got it* did nothing in
  any tip: the layer that takes its keys lay over the one for clicks.
- **"[Administrator]" in a Windows program's title** (Notepad++ 8.9.9.1 adds
  it): Wine tells every program it runs elevated. Left for after the first
  release (2026-12-19): it is only a word in a title, and changing it means
  a change in the Wine that every game runs on, with a risk for installers.
- **The manual for readers** is written (2026-12-18): chapters of its own in
  `docs/manual/`, which `tools/tb manual` and the website use; the files in
  `docs/` stay as the project's notes. Take the limits out of it as the
  faults below are fixed.
- **Faults found while writing it**, by reading the code against the notes
  (2026-12-18), the first the most serious:
  - **An alarm could be lost without a word: fixed** (2026-12-18). One due
    at the same minute as another, or while another rang, never rang; nor
    did a daily one whose time came just after days of sleep; of two missed
    ones one was told; and those that passed while signed out
    showed none (`shell/alarms.rs`; `clock-alarms`).
  - **Software: fixed** (2026-12-18). *Update all* left out the apps
    installed for one person only; *Remove* deleted one of those unasked
    (it now wants a second press); and removing a Windows program left the
    person's settings for it, which the start menu's Uninstall doesn't.
  - **Text in Windows programs now follows the screen's scale** (2026-12-19)
    as well as *Text size*: it was small at 125 % and above. Games are left
    at the size they choose. To try on a real scaled screen, with older
    programs too (`access-contrast`).
  - **End task: fixed** (2026-12-18). It only asked one's own program to
    close, and never ended one that ignored it.
  - **Small ones fixed 2026-12-19**: the note about a drive to check says
    to click it, and the status bar names *Check and repair* instead of
    Windows' chkdsk; the note that an update is there installs it with a
    click; the start menu's search box no longer promises settings; File
    Explorer's toolbar has icons that match their words; and `transom net
    use` is documented with the slashes a shell keeps.
  - **A drive's letter** can be changed (2026-12-19): `transom admin drive
    letter D F`.
  - **Fixed 2026-12-18**: the power mode in Settings stopped counting once
    one was picked in quick settings (it counts again from the next change
    there, and applies at once); an OpenVPN password was never asked for
    when *User name* was left empty; Settings offered *Data disk label*,
    `gpu-select` and `usb-recover`, which are used before `/config` is read;
    and help texts named what isn't there.
  - **The sound output** can be chosen in quick settings (2026-12-19), under
    the volume, when there is more than one.
  - Jalousie's README said screen sharing was refused: corrected
    (2026-12-19).
- **Faults the full test runs showed: fixed** (2026-12-19). Tests that
  fail now and then and pass alone had been put down to a busy test PC;
  looked into this time, some were real:
  - **A click could do nothing** when it fell as a list was read again (the
    taskbar, quick settings' Wi-Fi, Bluetooth and sound outputs, the
    Printers and VPN pages, Task Manager): every row was made again, and
    the click went with the old ones. The rows now stay (`rows.rs`;
    `click-while-refreshing`).
  - **Jalousie showed the page before's address** over a page that couldn't
    be loaded, and **the shield** could go by the page before's site for a
    new page's first requests (`browser.md`).
  - **Jalousie's window went blank for good when memory ran out**, about one
    run in six of `jalousie-lean`: the process that starts pages was marked
    to end first along with them, and the toolbar's page never loaded again
    (`browser.md`; `jalousie-recovers`).
  - **All sound could be killed when the computer stalled for a moment**, and
    Jalousie then had no microphone or sound until restarted: the limit on
    real-time threads was too tight (`hardware.md`, Sound), and Chromium's
    audio process never connects again (`jalousie-sound-restart`).
  - **An update over the internet was all or nothing**: 2.3 GB again after
    any break, and the same drivers fetched every time. It goes on from where
    it stopped, and takes what hasn't changed from the running system
    (`updates.md`, Over the internet; `update-web`).
  - **A program that would have fitted in memory was ended** as it loaded,
    in some one run in eight of `jalousie-lean`, with 360 MB of file cache
    still to be had. The thrashing guard (2026-11-18) ended processes when
    the memory used in the last second couldn't be kept, and while a program
    loads fast nearly everything was used that recently. It is a quarter of
    a second now. Measured in a 2 GB VM without swap, a program loading at
    400 MB/s beside 16 tabs (8 runs each for the first, 48 at 0.25 s; 4 each
    for the second):

    | Guard | 1.2 GB (fits): ended | 1.8 GB (doesn't): longest stall |
    |---|---|---|
    | off | 0, but froze for good once | 3.6 to 6.5 s |
    | 0.1 s | 0 | 0.5 s |
    | **0.25 s** | 0 of 48 | 0.35 s |
    | 0.5 s | 0 | 0.2 s |
    | 1 s (before) | 2 | 0.2 s |

    Not measured: a computer whose system is on a slow hard disk, where
    reading back what was dropped takes longer.
  - **Jalousie contacted Google by itself**: 38 MB of Chromium's extra parts
    at the first start, a description of every form to Google, and more.
    Found within minutes of starting the day's watch below; it contacts
    nobody now (`browser.md`, No Google services; `jalousie-quiet`).
  - Not explained: once in some 150 runs of `jalousie-lean`, the tab meant
    to be playing sound was frozen. The test now checks first that the sound
    started, so the next time tells a missed click from Jalousie's fault.
  - Not explained: once in some 25 tries with other VMs running, a
    (simulated) network printer wasn't found within a minute.
- **Remote desktop from Windows' own client** (`mstsc`): **tried 2026-12-20**,
  and it was needed. What it found, all fixed the same day:
  - **Black at any size but 1280x800**, so always full screen (its default):
    the session was started at the size asked for while the client was told
    1280x800. Our own test asked for 1280x800.
  - **"Protocol error"** when the password wasn't saved, which is how most
    people connect: there is now a sign-in screen.
  - **No title bars, administrator prompt, Alt+Tab or lock screen**: the
    remote compositor never started the toolkit that draws them. It tried
    again for every title bar without end: both programs kept a core each
    half busy and the session's log (in memory) grew 190 MB a minute. Our
    test opened no window.
  - **A connection still open kept the next one waiting** (a laptop that
    slept): one person's new connection now takes over.
  - The name and password boxes of the sign-in screen and the administrator
    prompt were half their height (at the computer too).
  - `remote-desktop` now tests each of these; `transom-rdpshot` can ask for a
    size, click and type.
- **USB printers: done for the driverless ones** (the maintainer's decision
  and built, 2026-12-18): IPP over USB (`ipp-usb`), which its authors
  promise for AirPrint printers; older ones need drivers Transom leaves
  out. Tested with simulated printers only (`usb-printer`): a real one is
  still to be tried (`hardware.md`, Printers connected by USB).
- **A real Windows Server domain: done** (2026-12-18). R13 was tested with
  a Samba domain only. Against Windows Server 2025 (the evaluation, in a VM):
  joining, sign-in by AD group, the home drive, a share by the domain
  sign-in, a domain administrator's approval, offline sign-in, managed
  settings and the hardware report all passed, with no change to Transom
  (`tests/ad/windows-server`; `manual/win-domain-signin` and
  `-managed`). Not tried: a domain account by remote desktop.
- **What a fresh install contacts: done** (2026-12-20), two installed
  systems watched for a day each: the time servers and the two security
  lists, as the website's privacy page says, and nothing else. The watch
  found what no test had:
  - **Changed settings didn't reach the update service until a restart**: it
    had an update address for 24 hours and never looked. Its sandbox allows
    the settings file that was there when it started, and saving a setting
    puts a new file in its place; it then went on with the built-in settings
    and said nothing. "Never" and "only tell me" weren't heard either. The
    list service had the same fault, and neither could read an
    organisation's managed settings at all. Both now start again by
    themselves within a minute of a change (`SettingsStamp`). `update-auto`
    had hidden it by restarting the service after each change.

- **Editions, and systems made to be copied** (2026-12-21), for images made
  for something else, such as a server without the desktop: an update goes only
  to the edition it is for, though one key signs both (`updates.md`), and a
  copied system asks for its administrator's password at its first start
  (`accounts.md`). StepHub's appliance moved out of this repository.

### Backlog after the first release

- **Optional driver packs, downloaded when needed** (the maintainer's
  idea, 2026-12-15; not before release). The pack would keep what a
  first start needs (CPU microcode, Wi-Fi and wired network firmware,
  AMD and Intel graphics firmware, sound), and NVIDIA's driver (336 MB)
  would become a pack of its own, fetched by Transom from the release
  host when it finds an NVIDIA card, checked with the update key as an
  update is, and the kernel modules signed by Transom as now. Not from
  vendors' sites: they don't publish Linux firmware for download (it
  goes to the linux-firmware collection), and NVIDIA's own installer
  can't work on a read-only, verified system without a compiler. What it
  must solve first: the driver matches the kernel exactly, so every
  update with a new kernel must bring the matching pack with it (or
  NVIDIA cards start on nouveau); the live USB and offline installs on
  NVIDIA machines would run nouveau until a network is there; the
  installer would fetch it. Worth it once download costs or the ISO's
  size make it so; the ISO's 2 GiB question is settled by its host
  ("Where the ISO is downloaded from"), not by this.

## Real-hardware test machines

Transom must serve old and new hardware alike. Two laptops mark the range.
A third joined on 2026-11-20: a **Dell Precision M4700** (below), likely
the first install test, as the maintainer is happy to rebuild it. A desktop is a
candidate too: an **HP Pavilion p6-2171a** (about 6 GB of
memory), which blue-screens under Windows for reasons not found, so it also
tests Transom as a way to diagnose and rescue a failing PC.

### Worst case: HP Pavilion dv6

**Retired 2026-12-04** (the maintainer): its graphics chip's video decoder
went from starting cleanly (20-25 Nov) to needing a reset (3 Dec) to failing
outright from a cold start (4 Dec), on the same kernel and firmware: a
hardware fault. The SSD comes out and the frame goes to e-waste. The
maintainer's rule from it: hardware this far gone is for the e-waste depot,
not for Transom to work around. Its findings below are kept for the record;
its dv6-only backlog items (touchpad thumb detection, sleep entry time, the
video decoder after sleep) are dropped.

Laptop from about 2010, currently running Windows 7 Home Premium 64-bit.
Full report: `reference/DxDiag_dv6.txt`.

| Part | Hardware (PCI/HDA ID) | Linux driver | Firmware needed |
|---|---|---|---|
| CPU | Intel Core i7 Q720, 1.6 GHz (2.8 turbo), 4 cores/8 threads; SSE4.2, no AVX, no AES-NI | acpi-cpufreq | microcode (non-free pack) |
| Chipset | Intel HM55, 4-port SATA AHCI | ahci (built in) | none |
| GPU | ATI Mobility Radeon HD 5650, 1 GB (1002:68C1, Redwood, TeraScale 2); no integrated GPU, so no hybrid switching | radeon (kernel), r600 (Mesa) | **yes:** REDWOOD_pfp/me/rlc/smc, CYPRESS_uvd (non-free pack) |
| Screen | 1366×768, 60 Hz, internal (AUO22EC) | | |
| Sound | Intel HDA (8086:3B56) + IDT 92HD81B1X5 codec; speakers, headphones, mic array, external mic | snd-hda-intel, snd-hda-codec-idt | none |
| HDMI sound | Radeon HDMI audio (1002:AA60) | snd-hda-intel | none |
| Wi-Fi | Atheros AR9285, 802.11b/g/n (168C:002B) | ath9k | **none** (fully open) |
| Wired | Realtek RTL8111/8168 gigabit (10EC:8168 rev 03) | r8169 | rtl_nic PHY patch, optional (non-free pack) |
| Bluetooth | HP integrated module (USB 03F0:231D, Broadcom BCM2070), Bluetooth 2.1 + EDR, no Low Energy | btusb | none needed (Broadcom's optional patch file is not used) |
| USB | Intel EHCI ×2 (USB 2.0 only, no USB 3) | ehci-pci (built in) | none |
| Keyboard, touchpad | PS/2 keyboard, Synaptics PS/2 touchpad | atkbd (built in), psmouse | none |
| Webcam | HP Webcam (USB) | uvcvideo, probably | none |
| Disk | Samsung HM641JI, 640 GB, 5400 rpm; Windows uses C: 588 GB, HP recovery D: 21.7 GB, HP tools E: 0.1 GB. **Failing** (2026-11-20, below): to be replaced by a 500 GB SATA SSD | | |
| Optical | HP BD-ROM BC-5501H (reads Blu-ray, writes DVD) | sr (built in) | none |
| Firmware | legacy BIOS only, no UEFI | | |

What this machine tests, and what it can't:

- **GPU:** no Vulkan, so this machine tests the WineD3D fallback (design
  4.2), not DXVK. Mesa's r600 driver gives OpenGL 4.x on this chip.
  Older DirectX 9 games are the realistic target. WineD3D can run DirectX
  10/11 over OpenGL 4, but slowly: Star Trek Online is a measurement, not a
  promise, and Saints Row 2022 is beyond this GPU even on Windows. Without
  the Radeon firmware the GPU has no acceleration at all (the desktop falls
  back to software drawing) and no power management, so it runs hot. This
  laptop is the test case for offering the non-free firmware pack.
- **Boot path:** BIOS only, so it is the real-hardware test for BIOS boot
  from the Blu-ray drive, a USB stick and the hard disk. Some HP BIOSes of
  this age refuse a GPT disk unless the protective MBR is marked active.
  The installer (step 13) must cover that.
- **Screen:** 1366×768 is the smallest screen Transom is designed for. The
  shell, Settings and the installer must fit it at 100% scale.
- **Hard disk:** start-up time and idle footprint are measured here against
  a spinning disk, the slowest case Transom supports.
- **USB 2.0 only:** a live USB stick reads at about 30 MB/s here.
- **No AES-NI:** encryption (LUKS) runs in software. The hard disk is
  slower than the CPU's software AES, so the main cost is CPU time, not
  disk speed.
- **Bluetooth** is 2.1 + EDR, with no Bluetooth Low Energy. It covers
  headsets, PlayStation and Switch Pro controllers, but not LE devices such
  as newer Xbox controllers. Those wait for the midrange laptop.
- **Old-CPU security mitigations** (Spectre and others) cost more on this
  generation. Step 15 measures the cost; step 16 decides the defaults.
- **Passes when** Transom installs, starts and is usable here, and older
  games play. Newer games failing on this GPU is expected, not a fault.

Results so far (2026-11-20, the hardware test disc from a USB stick; the
checklist is in `hardware-testing.md`):

| Check | Result |
|---|---|
| Live USB starts (BIOS) | works, after the serial-console fix above |
| Every PCI device has a driver | works: the devices left without one are the processor's own registers (uncore, memory controller), which need none |
| No firmware missing | works: radeon and r8169 take theirs from the pack |
| Desktop drawn by the GPU | works: AMD REDWOOD, OpenGL ES 3.1 (Mesa r600) |
| Native resolution | works: LVDS 1366×768 |
| Wired network | works (r8169, DHCP) |
| Wi-Fi, Bluetooth, webcam, sound cards, touchpad, accelerometer, battery, backlight | all found with their drivers; still to try by hand |
| Sound: speakers, stereo, headphone switching, volume keys | works |
| Microphone | works; too loud until the boost limit (fixed, to retest) |
| Webcam | works (640×480 still taken over SSH) |
| Wi-Fi: joins the home network | works |
| Bluetooth: pairs a phone | works, after the agent fix |
| Brightness keys | work |
| Touchpad: pointer, two-finger scroll, light taps | work; firm taps are sometimes lost (backlog) |
| Sleep (lid) and wake | works, after the compositor fix: wakes to the lock screen in about 4.5 s; radeon's video decoder (UVD) fails its ring test after waking (backlog) |
| Battery level, charger in and out | the switch is seen; the battery's gauge gives placeholder values (NiMH, 0 cycles, full = design) and no current, and the processor has no RAPL, so the power draw can't be measured here |
| Idle | 0.6% of the processor, 305 interrupts a second, 500 MB of memory in use |
| Start-up | 44 s to the desktop, about 30 s of it waiting on the failing hard disk (below) |

- **The hard disk is failing.** The Samsung HM641JI returned uncorrectable
  read errors (`UNC`) at four places in its first few megabytes read, each
  costing seconds of retries; Windows' system partition and C: are among
  them. The maintainer is replacing it with a 500 GB SATA SSD; the install test
  waits for that. The spinning-disk measurements above therefore don't
  count: the Acer gives the hard disk figures.
- The sound codec is an IDT 92HD81B1X5 (driver snd-hda-codec-idt), not the
  92HD75 the DxDiag report suggested.
- The processor's microcode is 0xa, the last Intel made for it: MDS stays
  *vulnerable* (no microcode for its mitigation).

Accounts (the maintainer, 2026-11-26): a new standard (non-administrator)
account was made; both accounts sign in, and the standard account's
administrator actions asked, at the secure prompt, for an administrator's
name and password, as designed (`auth-accounts`).

### Workstation: Dell Precision M4700

17-inch workstation laptop from about 2012, running Windows (installed the
BIOS way). From its hardware report (2026-11-20, the hardware test disc):

| Part | Hardware (PCI ID) | Linux driver | Firmware needed |
|---|---|---|---|
| CPU | Intel Core i7-3820QM, 2.7 GHz (3.7 turbo), 4 cores/8 threads (Ivy Bridge); AVX, AES-NI, no AVX2 (x86-64 v2) | intel_cpufreq | microcode (non-free pack): 0x21 |
| Memory | 32 GB | | |
| Chipset | Intel QM77; SATA set to Intel RST RAID mode (8086:282A, no RAID volume) | ahci | none |
| GPU | AMD FirePro M4000 (1002:682D, Chelsea/Verde, GCN 1), not the NVIDIA the maintainer's memory suggested; no integrated GPU in use | amdgpu (chosen over radeon), radeonsi (Mesa) | **yes** (non-free pack) |
| Screen | 1920×1080 LVDS; DisplayPort ×3 and VGA | | |
| Sound | Intel HDA (8086:1E20) + IDT 92HD93BXX codec; AMD HDMI audio | snd-hda-intel | none |
| Wi-Fi | Intel Centrino Advanced-N 6205 (8086:0082) | iwlwifi (iwldvm) | **yes:** 6000g2a (non-free pack) |
| Wired | Intel 82579LM gigabit (8086:1502) | e1000e | none |
| Bluetooth | none found (not fitted, or off in the firmware setup) | | |
| USB | Intel xHCI (USB 3) and EHCI | xhci_hcd, ehci-pci | none |
| Keyboard, pointing | PS/2 keyboard; ALPS DualPoint touchpad and pointing stick | atkbd, psmouse | none |
| Webcam | Dell Integrated HD Webcam (USB 0C45:643F) | uvcvideo | none |
| Disks | Samsung PM830 256 GB SSD (Windows; 17,500 hours, healthy) and Samsung 850 EVO 1 TB SSD (data; healthy) | ahci | none |
| Other | O2 Micro FireWire and SD card reader; Dell accelerometer, fans and temperatures (dell_smm) | firewire_ohci, sdhci-pci | none |
| Firmware | Dell A19 (2018); started the BIOS way; UEFI and Secure Boot to look at in its setup | | |

What this machine tests: a GCN GPU with Vulkan (RADV), so DXVK rather than
the dv6's WineD3D; a 1080p screen; SSDs; 32 GB; Intel Wi-Fi with
firmware. It is likely the first install test (with the maintainer's approval
before its disk is touched).

Results so far (2026-11-20):

| Check | Result |
|---|---|
| Live USB starts (BIOS) | works |
| Every PCI device has a driver | works |
| No firmware missing | works: amdgpu and iwlwifi take theirs from the pack |
| Desktop drawn by the GPU | works: AMD Radeon HD 7700M Series (radeonsi, verde), OpenGL ES 3.2 |
| Native resolution | works: LVDS 1920×1080 |
| Wired network | works (e1000e, DHCP) |
| USB drive: copying to it in File Explorer | works (about 20 GB over a USB 2.0 port); on the night of the 20th the machine crashed during a long copy (blue panic screen, cause unknown) and the drive was left needing a check in Windows: see the log above |
| Disk health | both SSDs pass, no reallocated sectors |
| Temperatures | 65 °C package while copying, fans reported at 0 rpm |
| Battery | 74% of its design capacity left (5.8 of 7.8 Ah); charging seen |
| Clock | wrong (2018) and not set by network time: fixed above, to retest |
| Brightness | the report says 0% (amdgpu's raw backlight reads 0 though the screen is lit): to try the keys |
| Sound, Wi-Fi, touchpad, pointing stick, webcam, sleep, battery draw, start-up | to try |

- The FireWire controller fails its register reads at start-up
  (`firewire_ohci: register access failure`): harmless unless FireWire is
  used, which nothing in Transom needs.
- **The clock battery is probably flat:** the clock read the firmware's
  own date. Windows hides that by setting the clock from the network.

### Midrange: Acer Aspire VN7-791

This is where the cost of each feature (idle RAM, CPU wake-ups, start-up
time, disk use) is weighed against what it gives. The aim is to find the
point where Transom's overhead stays low enough to be worth having over
Windows, and to set the overhead budget from it.

Laptop from about 2014, currently running Windows 10 Home 64-bit, installed
in legacy BIOS mode. Full report: `reference/DxDiag_vn7.txt`.

| Part | Hardware (PCI/HDA/USB ID) | Linux driver | Firmware needed |
|---|---|---|---|
| CPU | Intel Core i7-4710HQ, 2.5 GHz (3.5 turbo), 4 cores/8 threads, Haswell; AVX2, AES-NI | intel_pstate | microcode (non-free pack) |
| Chipset | Intel HM86, SATA AHCI (8086:8C03) | ahci (built in) | none |
| GPU, integrated | Intel HD Graphics 4600 (8086:0416), drives the screen | i915, Mesa crocus (OpenGL 4.6), hasvk (Vulkan, incomplete) | none |
| GPU, discrete | NVIDIA GeForce GTX 850M, 4 GB (10DE:1391, Maxwell GM107); Optimus, renders through the Intel GPU | NVIDIA 580 legacy branch, or nouveau/NVK | NVIDIA driver (non-free pack) |
| Screen | 1920×1080, 60 Hz, internal (LGD0469) | | |
| Sound | Intel HDA (8086:8C20) + Realtek ALC283 (10EC:0283) | snd-hda-intel, snd-hda-codec-realtek | none |
| Wi-Fi | Qualcomm Atheros AR5BWB222 (168C:0034, AR9462), 802.11a/b/g/n | ath9k | none |
| Bluetooth | on the same AR9462 card; Bluetooth 4.0 with Low Energy | btusb (Atheros AR3012) | yes (non-free pack) |
| Wired | Broadcom NetLink BCM57780 gigabit (14E4:1692) | tg3 | none |
| USB | Intel xHCI (USB 3.0) + 2 EHCI | xhci-hcd (built in) | none |
| Touchpad | Synaptics on USB (06CB:2970) | hid-multitouch | none |
| Webcam | Chicony HD WebCam (04F2:B474) | uvcvideo | none |
| Disks | Lite-On L8T-128L9G 128 GB SSD (Windows C:), WD WD10JPVX 1 TB 5400 rpm (D:) | ahci | |
| Optical | Panasonic BD-MLT UJ272Q (Blu-ray writer) | sr (built in) | none |
| Firmware | InsydeH2O UEFI with Secure Boot; Windows currently boots it in legacy BIOS mode | | |

What this machine tests:

- **Hybrid graphics (Optimus):** the desktop runs on the Intel GPU and
  games on the NVIDIA one (design 4.4). This is the only test machine with
  two GPUs.
- **NVIDIA legacy branch:** Maxwell needs NVIDIA's 580 branch, which gets
  security fixes but no new features, with the closed kernel module. If that
  branch stops building against the kernel Transom ships, this laptop falls
  back to nouveau/NVK. That path is slow, because nouveau can't fully raise
  this GPU's clocks.
- **DXVK on real hardware:** the GTX 850M has Vulkan 1.3+ through the NVIDIA
  driver, so DirectX 9–11 games go through DXVK here. The Intel GPU's Vulkan
  (hasvk) is too incomplete for current DXVK. DirectX 12 (VKD3D-Proton) on
  Maxwell works for some titles and is measured, not promised. This GPU
  has 4 GB and is roughly a GTX 750 Ti.
- **Idle power:** before Turing (GTX 16/RTX 20), NVIDIA's driver can't
  switch the discrete GPU fully off at idle. Battery life and idle draw are
  measured with the NVIDIA driver loaded and with it unloaded.
- **SSD + hard disk:** the installer places the system on the SSD and offers
  the hard disk for data (step 13).
- **UEFI and Secure Boot** on real hardware, with Transom's own key (MOK).
- **Dual-boot:** this Windows 10 install boots in legacy BIOS mode from an
  MBR disk. A dual-boot Transom must start the same way, or Windows must
  first be converted with Microsoft's `mbr2gpt` tool. The installer
  explains this choice (step 13).
- **Bluetooth Low Energy:** newer Xbox controllers and LE mice/earbuds,
  which the dv6 can't test.
- **Screen:** 1920×1080 at 100% on a 17.3-inch panel; scaling is tested at
  125%.

### Spares

Two more older laptops, close to the worst case, are available for extra
hardware coverage if a step needs them (specs not taken yet).

### Machines tried live (2026-11-28)

The maintainer started the ninth update's hardware test disc on three
laptops and ran `transom hardware-report` (as the live user, so S.M.A.R.T.,
kernel messages and missing firmware were left out):

- **Dell Latitude E7440** (2014, i7-4600U, 16 GB, Intel HD 4400, BIOS
  start): every device has a driver (Intel Wi-Fi 7260, I218 wired, NFC,
  card reader, webcam). The clock read 2014-05-01 (a flat clock battery
  or a reset; nothing set it, the network wasn't connected), so the report
  is dated 2014. Battery at 58% of its design capacity.
- **Dell Inspiron 5379** (2-in-1, 2019 firmware, i5-8250U, 4 GB, UHD 620,
  UEFI with Secure Boot on; the maintainer had to change a Secure Boot
  setting first): every device that needs a driver has one (Atheros
  QCA6174 Wi-Fi, ELAN touchscreen, the sensor hub with accelerometer and
  hinge sensor). The two "no driver" entries (LPC bridge, PMC) need none.
  **Touch passed** on R15's live USB (the maintainer, 2026-12-15): taps,
  dragging windows, two-finger scroll, the long press's right-click menu,
  touch after sleep and wake, and a Windows game under Wine; a two-finger
  spread in a game zoomed it (the scroll its fingers' middle made, which
  the game zooms on, not a pinch: see desktop.md, Touchscreens). Not
  tried: rotating the screen, tablet mode (not in Transom yet). Battery
  at 22% of design. Windows' 225 GB partition got no drive letter, likely
  because BitLocker (device encryption) locks it.
- **Acer Aspire VN7-791** (the midrange machine above): HD 4600 draws the
  desktop; the GTX 850M runs on nouveau, which can't raise a Maxwell
  card's clocks, so *run on discrete* is slower than the Intel graphics
  there. The "no driver" host bridge is the memory-error driver declining
  a machine without ECC: normal. The touchpad's name is blank spaces.

Found across them, all in the tenth update (the maintainer, 2026-11-28);
the first three DONE in the tenth update itself (`drives-windows`,
`hw-report`; found still listed here on 2026-12-04):
- **Windows' small partitions get drive letters**: recovery, *System
  Reserved* and makers' tool partitions became D:, E:, F: (and Windows'
  own volume F: on the Acer). Windows gives them none. Skip, as Windows
  does, GPT recovery partitions (`de94bba4-...`), partitions with GPT's
  *no drive letter* or *hidden* attribute, MBR types 0x27, 0x12 and
  0xde, and the small active *System Reserved* volume.
- **A BitLocker volume is left out silently**: show it in This PC as
  locked by BitLocker (and later, perhaps, unlock it with its recovery
  key: cryptsetup reads BitLocker; see "R12 engine work, second batch").
- **The hardware report as the live user** leaves out S.M.A.R.T., kernel
  messages, missing firmware and file system types: let it ask for the
  administrator password (the secure prompt) and include them; and mark
  devices that need no driver (LPC bridges, PMC, EDAC on non-ECC
  machines) as normal rather than missing.
- **Secure Boot on newer PCs**: on the Inspiron the maintainer had the
  firmware's own key management load Transom's key from the stick and
  trust it permanently (not MokManager; exact steps not recorded: write
  them down next time, for the install guide). Note for the release: a
  machine that trusts the test key in its firmware will need the release
  key enrolled too (and the test key taken out).

## Release decisions (the maintainer, 2026-11-26)
- **Open source:** Transom's own code under **GPL-3.0** in a **public
  repository on GitHub** (the maintainer is making the account; `gh` in WSL
  manages releases and issues). The ISO's GPL parts get their source
  offered with every release (tbuild's licence table, our patches and
  recipes).
- **Downloads:** ISO and update folders on **GitHub Releases** (2 GB per
  file: the ISO, 1.9 GB, needs watching; 2.28 GiB by R15, so its host is
  to decide: "Where the ISO is downloaded from" below); the small signed update index
  on the website.
- **Hosting (changed 2026-12-18): Cloudflare for everything**, in place of
  Netlify and Netlify Forms below: the site (Workers static files), the ISO
  (R2), the forms (a Worker), cookie-free visit counts. Netlify's free plan
  pauses a site when its monthly credits run out (about 15 GB of traffic),
  as a launch could; and Cloudflare already has the domain. Updates and
  sources stay on GitHub Releases.
- **Website:** **transom.commandline.com.au**, its own Netlify site:
  download, install guide, manual, release notes, privacy policy.
- **Bug reports:** a no-account **"Report a problem" form** on the site
  (Netlify Forms) **plus GitHub Issues and Discussions**; a daily
  scheduled watch reads both and sends the maintainer a ranked fix list.
  Later: StepSight pulls them into a dashboard (StepHub needs a web API
  reader first).
- **Updates:** `[updates] url` defaults to the release site; **servers
  look daily while running, notify only** (today only at start-up).
- **Before the first public download:** a release signing key made
  offline (`/work/secrets`), my root SSH key off the maintainer's machines,
  no hardware-test disc in the release, a trademark search for
  "Transom", "runs Windows programs" wording, a support address
  (sales@commandline.com.au for now, to be created).
- **Stability:** memory-creep sampling on the HP and M4700 (2 days over
  SSH), then a 24-72 h soak run in VMs (desktop, Wine, sleep/wake,
  updates, server roles with StepHub) that fails on steady growth; run
  before every release.
  - **First 24 h server soak (26-27 Nov): failed, on StepHub, not
    Transom.** Transom's own programs and Caddy stayed flat. StepHub's
    worker grew 208 MB (all of the system's anon growth) and the load
    slowed to half its speed (366 requests an hour in the second quarter,
    180 in the last); 1 error in 11,461 requests. The appliance still had
    StepHub 1.0's DuckLake libraries: side by side for 30 minutes, the old
    build slowed the same way with 2,009 files in its data folder, the new
    per-data-set storage kept a flat speed with 12. The worker's growth
    was DuckDB's external file cache (new files at every write, kept up
    to 80% of the machine's memory per worker): off in StepHub's workers
    since 27 Nov. `tools/soak-report.py` now fails a load that slows down
    and names the programs behind a growing system total.
  - **8 h soak of the rebuilt appliance (27 Nov): StepHub fixed.** Worker
    172 MB and server 196 MB, flat; speed flat (5,905 then 5,826 requests
    an hour); 3 errors in 47,089. Memory available fell 123 MB. Still
    marked failed on the kernel's caches: reclaimable slab +418 MB and
    unreclaimable +27 MB (StepHub now writes new files and deletes old ones
    at every write, so cached names of deleted files are the likely kind).
    The soak now ends by listing the biggest kernel caches and dropping the
    reclaimable ones for a last sample; growth that comes back then is
    reported as cache. Open: whether the +27 MB unreclaimable is real
    (a 24 h run will tell). StepHub's workers also have a 1 GB DuckDB
    allowance now (Step 9b16291).

## Before the repository goes public (review of 2026-11-26)

**Public on 2026-12-31**, with Transom 1.0: Transom and Jalousie each start
again from one import commit (the private repositories, renamed
`transom-history` and `jalousie-history`, keep the history since
2026-11-26); Jalousie's recipe pins its import commit, which holds the same
files as the commit 1.0 was built from. Issues (with forms), Discussions and
private vulnerability reporting are on; the release's source archives are
on GitHub's v1.0 release.

Done in the review:
- History: the public repository starts from one import commit under
  GitHub's private address; the development history stays private.
- No private keys or tokens in the tree (the module certificate is public).
- The test account is `robin` (`Robin Tester`), not a real person's name;
  design notes say "the maintainer"; a workstation card describing the
  maintainer's own PC was taken out; no home addresses or drive paths of
  the maintainer's.
- Wording: "runs Windows programs" rather than "Windows-compatible", and a
  line that Transom isn't affiliated with Microsoft.
- `tools/unit-tests.sh` runs every unit test (the desktop's had one
  failing since the seventh update, unnoticed: screens dragged beside
  another now line up within a tenth of the screen).

Still to do before the first public download:
- **Sources of the shipped packages** published with each release (GPL,
  LGPL and AGPL need it): a `tbuild sources live` step collecting each
  package's source, patches and recipe, one archive per package (each
  under GitHub's 2 GB a file; about 2.5 GB in all, 4.1 GB with Chromium's
  source from 2026-12-15).
- **Jalousie** is published beside Transom (GPL-3.0-or-later; repository
  `commandline-au/jalousie`, the same fresh start): its recipe moves from
  the local folder to that repository when both go public.
- **Quill stays closed source but ships in Transom** (the maintainer,
  2026-11-26; Windows Quill exists too, and Quill sits with the Step family
  more than with the system). That's allowed: Quill is a separate program
  on the image (it starts Jalousie's web engine as its own process and
  talks to it in JSON lines, not linked in). Its licence is the **Quill
  Licence 1.0** (closed freeware by Command Line Automation Pty Ltd, ACT
  law; `LICENSE.txt` in Quill, installed in `/usr/share/licenses/quill`):
  free to use and to pass on unchanged, including inside Transom. To do:
  Quill builds published as downloads (its recipe then fetches a release by hash, so anyone can
  build the image without Quill's source).
- **Where the ISO is downloaded from** (2026-12-15, to decide closer to
  release): the ISO is 2.28 GiB, over GitHub Releases' 2 GiB a file (it
  was 1.9 GB when Releases was chosen). Not split into parts (the
  maintainer: people won't know how to join them, and making a live USB
  stick is hard enough). Leading option: Cloudflare R2 (the maintainer's
  Cloudflare account already exists, for the commandline email routing;
  storage about US 1.5c a GB a month, no charge for downloads); others:
  SourceForge's mirrors, or a smaller ISO (the non-free part, 824 MB,
  as its own download; but some Wi-Fi needs that firmware to install).
  Updates (largest file, the system image, 1.37 GB) and the source
  archives (Chromium's 1.87 GiB is the closest) stay on GitHub Releases;
  `tbuild` refuses anything at 2 GiB or more. Later, smaller updates: skip
  a part that hasn't changed (the non-free part rarely does).
- **The release signing key**, made offline, with a spare (test machines
  that trust the test key in firmware or MokManager enrol it too); my root SSH
  key taken off the maintainer's machines; no hardware-test disc released.
- **Trademark**: a first web check found no active "Transom" operating
  system, but an iPad app and a software company use the name; a search
  at IP Australia and the USPTO (ideally with a trademark attorney) before
  release.
- **Register "Transom" as a trademark** (the maintainer, 2026-12-06), not
  only search for it: under the GPL the name, the official builds, their
  signing keys and the update server are what Command Line Automation
  controls, so the name is worth protecting before the first public
  download. **Filed** (2026-12-15): an application for "Transom" in
  classes 9 (software) and 42 (software services). Until it's registered
  the name takes ™, as README and TRADEMARKS.md already use; ® only once
  IP Australia registers it (in Australia, ® on an unregistered mark is an
  offence). Jalousie isn't filed: TRADEMARKS.md claims it as an
  unregistered mark (™), which is allowed; whether to file it is the
  maintainer's call.
- **Licences to check before distributing** (2026-12-06; both settled
  2026-12-15, no lawyer needed for a free release, the maintainer's
  decision):
  - **Video codecs: the decoders stay** (the maintainer). The image's
    FFmpeg (Wine's Media Foundation, gst-libav) has every decoder,
    H.264, HEVC and AAC among them, and no encoders: as Debian and Arch
    ship them (Fedora and openSUSE take them out, which would stop some
    games' videos). The licences list says so. Jalousie's CEF build has
    no H.264 and stays so: **Teams' video is a known gap** (its sound
    works), written in browser.md and compatibility.md; an own CEF build
    for it isn't planned.
  - **NVIDIA's driver licence** (the .run's LICENSE, v. 2025-02-25, read
    2026-12-15): 1.1(d) allows distributing the driver for use with an
    OSI-licensed kernel (Linux) if NVIDIA's binary files are unmodified
    and the agreement goes to each recipient. Transom does both (no
    NVIDIA binary changed; the kernel modules are built from NVIDIA's
    interface source, linked with its object as it came, losing only
    debug information as DKMS's would, as Ubuntu ships built modules; the
    licence is in the pack's licenses/nvidia). Accepted by distributing
    it: no reverse engineering or circumventing its limits (Transom
    doesn't), an indemnity of NVIDIA for products using the driver
    (2.11), and California arbitration (10). GeForce drivers are licensed
    for GeForce cards their owner owns, not data centres (2.8): the
    person's terms, said in hardware.md. Selling it is barred beyond
    that grant (2.7), so **anything sold (paid assurance, a StepHub
    appliance) leaves the NVIDIA driver out** (a VM appliance has no use
    for it); the free release is fine. The release page links the
    licence beside the download.
  - Spotted on the way: licences.md says "(non-free firmware pack)"
    twice on the nvidia row; R16 fixes the generator. **CEF in Jalousie** (found by `tbuild sources`,
  2026-12-14; settled 2026-12-15, the maintainer chose publishing the
  matching source): libcef.so carries LGPL code (FFmpeg, parts of Blink),
  so each release publishes Chromium's source (the 2.0 GB "lite" tarball)
  and CEF's at the versions the CEF build names, beside Jalousie's archive
  (`[published.*]` in the jalousie recipe; docs/browser.md, "The engine's
  source"). Building CEF ourselves stays a later decision. An Australian lawyer's look at support
  terms and liability disclaimers before anything is sold.
- **A private channel for security reports** (2026-12-06): GitHub's private
  vulnerability reporting switched on, a security contact on the website
  (and `security.txt`), so a vulnerability isn't public before its fix;
  bug reports stay public (the daily digest reads both).
- **Business model, leaning** (2026-12-06, not decided): Transom free and
  open for everyone, every security fix to everyone at once (never paid
  customers first); free users get community, best-effort support, said
  plainly on the site; organisations that want commitments could pay for
  assurance (response times, long-term support of older releases, help
  deploying AD and managed mode); StepHub on Transom as the paid product
  that funds it.
- **Contributions: open source, closed contribution** (the maintainer,
  decided 2026-12-06). The code is public under the GPL; bug reports,
  ideas (GitHub Issues, Discussions, the site's form) and security reports
  (privately) are welcome; outside code isn't accepted. A reported bug or
  suggested fix is written by us from its description, so no outside
  copyright enters the code (relicensing stays open) and nothing can be
  slipped in through a contribution (the 2024 xz backdoor came in that
  way). CONTRIBUTING.md says so before the repository goes public, and
  Jalousie follows the same rule. Nobody else gets merge rights or the
  signing keys. Revisit once there is a community; accepting code from
  then on starts with a contributor agreement.
- **A sample Quill Server Pages site** (the maintainer, 2026-12-15, for
  the release-logistics step): a small dynamic site (pages, a form, data
  kept between visits) that proves QSP works as documented, offered as a
  separate download beside the release, never in the image, for people
  who learn by taking a working example apart. Its README says how to
  put it on a Transom web server role and where `qsp.md` explains each
  part.
- The roadmap and design notes describe the maintainer's own machines
  (models, the HP's faults): fine to keep, but read them once as a stranger
  would.

## Waiting on the maintainer
- GitHub: account `commandline-au` (it also holds the website source); `gh` to be signed in.
