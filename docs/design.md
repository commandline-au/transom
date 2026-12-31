# Transom: design

Transom is a light operating system for old and new PCs and VMs that runs
Windows programs. It is built first for **gaming performance**. Its second job is to be
a **stable server** (web, media, file sharing, game servers). It is open source
(GPL-3.0) and free to download.

> A transom is the crosspiece over a door or window: the bar that frames a
> wide opening and joins the two sides.

Every decision below was agreed with the project owner on 2026-10-18 during
the design questions. When a later step overturns one, record the change here
with its date and reason.

## 1. Guiding rules

1. **The game comes first.** At idle the OS uses as little CPU and RAM as it
   can. While a game runs, everything else steps aside (Game Mode).
2. **Nothing hidden.** Every running process can be traced to one of three
   places: a line in the system INI, a user's session, or the kernel. All
   startup activity is listed in one readable file.
3. **Every system change is authorised.** Any change to system config,
   services, drivers or installs needs the interactive user's password, given
   at a secure prompt. Every request is logged, whether approved or refused.
4. **INI is the source of truth.** Some bundled programs need their own config
   formats (Samba, Caddy, Jellyfin). Those files are *generated* from the INI.
   They are read-only and can be viewed, but are never edited directly.
5. **Open source only.** Transom bundles only components built from scratch or
   from open source. The one exception is the optional, clearly labelled
   "non-free firmware" pack (see 4.3). Other people's well-known apps (VLC,
   Notepad++, browsers) are pointed to in the manual, not bundled.
6. **Apps are contained.** Each app has its own files and its own permission
   list, so there is no shared system space and no DLL hell.
7. **One OS, two roles.** Desktop and server are roles turned on or off in the
   INI. There is one image, not two builds.
8. **Document every quirk.** Every user-visible limit or difference from
   Windows goes in the manual (see the documentation standard). Where a quirk
   can be fixed, fix it rather than document it.
9. **People's own Windows programs run unchanged** (owner, 2026-10-26).
   Transom is for people who bring their own apps, or write them (.NET
   development included), so it aims to be as Windows-compatible as it can
   within its security rules. When a program fails, Transom (or its Wine)
   is fixed, not the program. Porting a program fixes it once; fixing the
   platform fixes the next program too.
10. **Teach the differences, gently and in place** (owner, 2026-12-08).
   Transom assumes a Windows user making the move. Where it behaves
   differently from what they expect (the snip tool's order, trial mode,
   the ransomware tripwire, quick settings, tray icons beside quick
   settings, a tray program that keeps running after its window closes),
   it shows them, the way a game trains a new feel: short tips and
   pointers on the real controls the first time they meet them, one
   consistent "Tips" style everywhere, which the person can switch off,
   rather than a help page they won't open or leaving them to hunt.
   Above all for the parts that can feel scary (a program paused, a
   program in trial mode). Choices stay compact switches, never a
   cockpit.

## 2. Architecture

```
┌──────────────────────────────────────────────────────────────────────────┐
│ Apps   Windows apps in bottles (Wine/Proton)   Flatpak apps (Steam,       │
│        our .NET apps (native or bottle)        Heroic, Chrome, Zen ...)   │
├──────────────────────────────────────────────────────────────────────────┤
│ Shell  compositor (Wayland + XWayland) · taskbar · start menu · tray ·    │
│        notifications · secure prompt · Game Mode · gamescope for upscaling│
├──────────────────────────────────────────────────────────────────────────┤
│ System transom-init (PID 1, reads system.ini) · transom-authd (the only   │
│        way to change the system) · udevd · seatd · dbus · PipeWire ·      │
│        network · firewall · server roles (each in its own cgroup/account) │
├──────────────────────────────────────────────────────────────────────────┤
│ Kernel Linux (tracking Arch's stable) · ntsync for Wine · Mesa / NVIDIA   │
└──────────────────────────────────────────────────────────────────────────┘
```

### 2.1 Foundation
- **Linux kernel + Wine/Proton**, chosen over ReactOS. ReactOS can't run
  modern GPUs, Vulkan, Steam or Epic.
- **Windows drivers can't be used.** Devices need a Linux driver. Most have
  one, but some cheap scanners and webcams don't. The manual will list known
  problem devices.
- **Kernel-level anti-cheat games won't run.** Examples: Valorant, Fortnite,
  Apex, some CoD/Battlefield titles. This is a permanent limit and is
  documented.

### 2.2 Build
- **Every component is compiled from source** with our own recipe files, in
  `recipes/`. We follow **Arch Linux's** package versions and security patches
  as our upstream: we use Arch's PKGBUILDs as the reference and track their
  updates. That way we inherit their security tracking without inheriting
  systemd or their package set.
- **Build tools** (gcc, clang, rustc, dotnet SDK) come from an Arch Linux
  container image. Everything that ships in Transom is built by our recipes.
- **No systemd.** Transom has its own init, its own logging (plain text) and
  its own service config.
- **Languages:** Rust for all of Transom's own programs: init, authd,
  compositor, shell, bottle manager, CLI, and the apps (Settings, Installer,
  Software), whose windows use Slint like the shell's (owner, 2026-11-19:
  leaner, and Settings shares transom-config's rules). There is **no .NET
  runtime in the system**: .NET programs that Transom runs natively
  (Jellyfin, the Freelancer server) carry their own (self-contained).
- **CPU baseline:** x86-64 v1. Any 64-bit PC from about 2006 on, booting from
  BIOS or UEFI. There is no 32-bit OS.

### 2.3 Boot and storage
- **Bootloader:** GRUB 2 (handles both BIOS and UEFI) with A/B boot
  counting. To be confirmed in step 2.
- **Disk layout:**

  | Partition | Contents |
  |---|---|
  | ESP + BIOS-boot | bootloader |
  | system (TRANSOM-SYSTEM) | the two slots A and B, each a read-only signed OS image (EROFS + dm-verity, ~1.5 GB), and GRUB's menu: one 8 GiB partition holding both (decided 2026-11-19, step 14: GRUB reads each slot's kernel from it, and a slot is files, as on the live disc) |
  | data | ext4, optionally LUKS-encrypted; holds `/config`, `/apps`, `/users`, `/data` |

- **Updates:** the OS image is read-only, so nothing can change it while it
  runs, malware included. An update is written to the spare slot and the PC
  switches slots on reboot. If the new slot fails to boot, it rolls back
  automatically. Images are signed (ed25519). Transom checks the project's
  website for updates, weekly by default; it notifies and never installs
  silently.
- **Encryption:** optional full-disk encryption (LUKS), offered at install and
  recommended for laptops.
- **Secure Boot:** Transom starts with it on through a Microsoft-signed shim
  (Fedora's, until Transom has its own) and Transom's own key, enrolled once
  in MokManager (MOK); the kernel, initramfs and command line are one signed
  image (`updates.md`). Secure Boot may also be turned off.
- **File systems:** Transom's own disk uses ext4. NTFS (in-kernel ntfs3),
  exFAT and FAT are read/write. Proton games run unreliably from NTFS, so
  Steam and Heroic libraries must sit on a Transom-format drive. The manual and
  the Steam setup helper both say so.

### 2.4 What the user sees on disk
Drive letters, Windows style:

| User sees | Real path |
|---|---|
| `C:\Users\<name>` | `/users/<name>` |
| `C:\Programs` | `/apps` |
| `C:\Config` (read-only view) | `/config` |
| `D:\`, `E:\` ... | other volumes, at `/volumes/<letter>` |

- Other volumes get a letter by UUID. The letter assignments are kept in the
  INI (`/config/drives.ini`, kept by the `volumes` service).
- The real tree is short and readable: `/system`, `/config`, `/apps`,
  `/users`, `/data`, and `/volumes` for other drives (added 2026-10-24,
  step 7: mount points need a folder, and the system image is read-only).
  It is shown in an "Advanced" view and in the manual.
- Each Windows bottle sees the same letters.

## 3. System layer

### 3.1 Configuration
- **`/config/system.ini`** is the master file. Its sections: `[system]`,
  `[startup]`, `[services.*]`, `[groups.*]`, `[network]`, `[firewall]`, `[roles.*]`,
  `[gamemode]`, `[drives]`, `[updates]`, `[remote]`, `[hardware]`. Large
  areas may move into sibling INI files in `/config`, referenced from
  `system.ini`.
- **Per-user settings** live in `C:\Users\<name>\Settings\*.ini`.
- **Defaults** ship in the read-only image. `/config` holds only what differs
  from them.
- **`transom config show`** prints the effective configuration: defaults plus
  overrides, each value with its source file and line.

### 3.2 Startup and processes
- **`transom-init`** is PID 1, written in Rust. It starts only the services
  listed in `[startup]`, supervises them (restart policy, cgroup, user,
  limits) and logs to `/data/logs/*.log` in plain text with rotation.
- **`transom startup`** lists every startup item and the INI line it comes
  from.
- **`transom ps` / Task Manager** show every process with its origin:
  service, user session, bottle, Flatpak or kernel thread.
- **Resource groups** (cgroups v2): `system`, `servers`, `desktop`, `apps`,
  `game`. Their weights and caps are in the INI.
- **Device manager:** udevd, built standalone from systemd's source; its rules
  are listed. `seatd` handles seat access and `dbus` the message bus. elogind
  is added only if a required app can't work without it, and if so, that is
  documented.

### 3.3 Authorisation
- **`transom-authd`** is the only privileged path for changing the system.
  The image has no `sudo` and no `su`.
- Clients ask authd for a change: Settings, the CLI (`transom admin ...`), app
  installs, Flatpak system installs. authd asks the compositor for a
  **secure prompt**: the screen dims, input is grabbed, and no other app can
  draw on it or fake clicks. The user's password is required **every time**,
  with no grace period. On a text console the prompt runs in the terminal.
- **Who can approve** (decided 2026-10-18): accounts are *administrator* or
  *standard*, as on Windows. An administrator approves with their own
  password. A standard account gets the same prompt, but an administrator
  must type their name and password. The installer makes the first account
  an administrator, and the last administrator can't be removed or demoted.
- **Live disc** (decided 2026-10-18): with no accounts yet, Transom starts
  straight into a passwordless `live` administrator. Authorisation prompts
  still appear and say what is changing, but they only need a confirmation
  and are marked as a live session. Once any real account exists (on a
  data disk or an installed system), the live account is gone and sign-in
  is normal.
- **`transom admin shell`** (decided 2026-10-18): after the prompt, a root
  shell for repairs and server work. It is logged when it opens and closes,
  and the password is asked every time. Built-in actions (services,
  settings, accounts, installs) are preferred, because they log exactly what
  changed.
- Every request goes to `/data/logs/authd.log` (transom-authd's log): who
  asked, from which session, what for, who approved, and the result. Sign-in
  attempts go there too, since authd checks every password.
- Switching off or restarting needs no password from someone signed in at
  the computer itself, as on Windows. From a remote session (SSH) it needs
  authorisation.
- Per-user changes (installing an app into your own user folder, your own
  settings, your own password) don't need authorisation. System-wide changes
  always do.
- There is no polkit. System-wide Flatpak installs go through authd.

### 3.4 Network and remote access
- **Network:** dhcpcd for addresses, iwd for Wi-Fi, config from `[network]`.
  Joining a Wi-Fi network needs no authorisation, as on Windows; user
  accounts are in the `network` group, which may use iwd (chosen
  2026-10-18 during step 5; easy to reverse).
- **Firewall:** nftables. **All incoming traffic is blocked by default**, and
  outgoing is open. Turning on a role suggests the ports it needs and asks for
  authorisation.
- **SSH** (OpenSSH): off by default; turning it on needs authorisation.
  Unlimited admin sessions.
- **Remote desktop:** an RDP server in the compositor, so Windows' own Remote
  Desktop client works. One interactive user at a time. Off by default.
- **Server roles:** unlimited client connections.

### 3.5 Accounts and locale
- **Accounts:** local accounts only; there will never be an online account.
  Several accounts can exist, but **one interactive session at a time**,
  whether at the desktop or over RDP. Switching locks or logs out the other
  user. Text sessions (consoles, SSH) are administration sessions and are
  not limited. Each server role runs as its own restricted account.
- **Where accounts live:** `/config/accounts.ini` (names, roles, user IDs;
  readable by everyone) and `/config/passwords.ini` (yescrypt hashes; root
  only). The classic `/etc/passwd`, `/etc/group` and `/etc/shadow` are
  generated from them into `/run` at every start and change, so standard
  programs such as OpenSSH work unchanged. Home folders are
  `/users/<name>`, kept on the data disk.
- **Locale:** English (Australia) by default: "authorise" and "colour"
  spellings, DD/MM/YYYY, A4, AUD. All UI strings are kept in translation
  files. The installer picks keyboard layout and time zone.

## 4. Hardware

### 4.1 Scope
| Area | How it's handled |
|---|---|
| GPU | Mesa (AMD radeonsi/RADV, AMD r600 for Radeon HD 2000–6000, Intel iris/ANV/crocus, nouveau/NVK, virgl/venus for VMs, llvmpipe fallback), NVIDIA driver in the non-free pack |
| Sound, mic, webcam | PipeWire + WirePlumber |
| Network | wired, Wi-Fi |
| USB | keyboards, mice, external drives |
| Printers, scanners | CUPS, SANE + sane-airscan |
| Game controllers | Xbox, PlayStation, Switch Pro and generic pads, wired and Bluetooth |
| Bluetooth | BlueZ, runs only when an adapter is present and enabled |
| Laptops | battery, sleep/hibernate, brightness, touchpad gestures, lid, power profiles |
| Displays | multi-monitor with per-screen scaling; VRR; HDR where the GPU supports it (HDR is likely to come after the first release) |

### 4.2 GPU expectations
- DirectX 9–11 through DXVK needs a Vulkan GPU, roughly 2012 or newer:
  GeForce 600, Radeon HD 7000, Intel Broadwell.
- DirectX 12 through VKD3D-Proton needs a newer GPU.
- Pre-Vulkan GPUs fall back to WineD3D (OpenGL). That suits older games.
- Very old NVIDIA cards need legacy drivers, which may not support current
  kernels. The manual will list the cut-off.
- **NVIDIA driver branch (decided 2026-12-04, R12):** one branch, 580,
  for every NVIDIA card Transom drives. It is the last branch for Maxwell,
  Pascal and Volta (GTX 750 to GTX 10, the proprietary kernel modules) and
  also drives Turing to Blackwell (GTX 16, RTX 20 to 50, the open kernel
  modules); newer branches drop Maxwell to Volta. A second, newer branch
  for Turing and later would have doubled the driver's share of the pack
  for features the 580 branch's long-term updates don't lack yet; it is
  added when a card needs it. Kepler and older get nouveau only. The pack
  carries both kinds of kernel module, and each start picks one by the
  cards' PCI IDs against the driver's own list (`hardware.md`, *The NVIDIA
  driver*).

### 4.3 Non-free firmware pack
- **Contents:** NVIDIA driver (580 branch, from R12), Wi-Fi/Bluetooth
  firmware, AMD/Intel GPU firmware, CPU microcode.
- **At install:** the installer detects hardware that needs the pack,
  explains why, and offers it. Each item is listed in a manifest.
- **Without the pack:** the core OS stays 100% open source.
- **On the live disc:** the one ISO carries the pack, and the kernel loads
  a firmware file only when a device asks for it. A boot-menu entry,
  *Transom without manufacturer drivers* (until R16 *without non-free firmware*), runs fully open. The installer
  still asks before copying the pack to disk. (Decided 2026-10-18: a
  separate open ISO would make the wrong download look broken on hardware
  such as the dv6's Radeon.)

### 4.4 Hybrid graphics
- Laptops with an integrated and a discrete GPU (NVIDIA Optimus, AMD
  switchable): the compositor and desktop run on the integrated GPU, which
  drives the screen. Programs render on the discrete GPU through PRIME
  render offload.
- Games use the discrete GPU automatically: Game Mode sets the offload
  variables. Any app can be pinned to either GPU in its `app.ini`
  (`gpu = integrated | discrete | auto`).
- Direct scan-out isn't possible for frames from the discrete GPU, which
  has no screen wired to it. They are copied to the integrated GPU once
  per frame. This costs a little latency, the same as on Windows.
- Idle discrete GPUs are switched off where the driver allows it: AMD, and
  NVIDIA Turing or newer. Older NVIDIA GPUs stay powered at idle clocks
  while the NVIDIA driver is loaded. Settings says so and offers
  "integrated GPU only", which unloads the driver.

## 5. Apps

### 5.1 Windows apps in bottles
- **What a bottle is:** each Windows app gets one, in `C:\Programs\<app>` with
  an `app.ini` holding its name, exe, Wine build and permissions (files,
  network, devices). Each bottle has its own Wine prefix and runs sandboxed
  (Linux namespaces + Landlock + seccomp), managed by `transom-bottle`.
- **Wine build:** Wine with Proton's patches, plus DXVK, VKD3D-Proton and
  ntsync.
- **32-bit apps** run in WoW64 mode, so the base image needs no 32-bit Linux
  libraries. Only if testing shows WoW64 isn't good enough do we add 32-bit
  libraries. (Decided in step 9, when Wine arrived: WoW64 only. Proton 11
  builds Wine the same way.)
- **Installing:** double-clicking a `setup.exe` offers to install it into a
  new bottle.
- **Installed once, a layer per person** (decided 2026-10-25, step 9):
  installing puts the program in `C:\Programs\<app>` for every account, with
  an administrator's approval, as on Windows. Whoever runs it gets their own
  copy-on-write layer in their profile: the program sees its folder and its
  Wine prefix as writable, and what it writes (settings, registry, saves
  next to its exe) goes to that person's layer. Portable programs keep
  working, and accounts don't see each other's changes.
- **.NET Framework and Internet Explorer's engine** (decided 2026-10-25,
  confirmed 2026-10-26): Wine Mono is in the system image; Wine Gecko waits
  until programs show they need it, then comes on demand with an
  administrator's approval. Wine Gecko is not a browser engine choice: it
  is how Wine draws the Internet Explorer control (MSHTML, still part of
  Windows 11), used by the WinForms `WebBrowser` control, CHM help, HTA
  files and older installers. Its engine is from 2016, so it is for local
  and program content, never the open web.
- **Script hosts** (decided 2026-10-26): Windows Script Host (`wscript`,
  `cscript`), `mshta` and HTA files are left out, and `.vbs`, `.js`, `.wsf`,
  `.hta` and `.ps1` files have no associations: nothing runs a script by
  double-clicking it. Quill is Transom's scripting host, native and there
  by default. The VBScript and JScript engines (DLLs) stay, for programs
  that embed them: MSI installers run small VBScript and JScript steps, and
  removing the engines would break those installs.
- **How bottles relate** (decided 2026-10-26):
  - **One program per bottle is the default.** A program can't see another
    program's files, registry or saved passwords; malware in one bottle
    can't reach the others; uninstalling is clean; programs needing
    conflicting DLLs don't fight.
  - **Shared bottles**, with an administrator's approval, for programs that
    must live together as they do on Windows: an office suite and its
    add-ins, music software and its plug-ins, a program and the tools that
    drive it through COM. They share each other's risks, by choice.
  - **Brokered services across bottles:** Transom carries what should work
    between bottles, under its own control: opening a file with another
    program, the clipboard, drag and drop, printing, and later Quill's
    automation of other programs (through a permission check rather than
    open COM).
  - **Default folders** (decided 2026-10-26): a program sees each person's
    Desktop, Documents, Downloads, Music, Pictures and Videos, as on
    Windows (though that is what ransomware would reach). The install
    prompt lists them, and the program's other permissions, so the
    administrator knows what is approved and can trim them in `app.ini`.
- **Video and sound files** (step 9): FFmpeg reads them and GStreamer (with
  FFmpeg's decoders) decodes them, as in Proton 11; only the GStreamer
  plugins Wine uses are built. Proton's media converter (which swaps in
  Steam's pre-transcoded copies) runs only when Proton's variables point
  at such copies.
- **Wine's own files are linked, not copied** (step 9): a new bottle's
  `C:\windows` links to the system's Wine DLLs and programs, as Proton's
  prefixes do, so a new bottle takes under 50 MB rather than about 350 MB.
  Open for step 14 (updates): when Wine changes, its prefix update must not
  copy every DLL into each person's layer; transom-bottle relinks instead.

### 5.2 Linux apps
- **Flatpak** (open source, sandboxed) is the route for Steam, Heroic,
  Chrome, Zen, Firefox and VLC.
- **System-wide installs** go through authd. Per-user installs don't need
  authorisation.
- **Cost:** Flatpak's helper services run only while Flatpak apps are
  running.

### 5.3 Launchers
- **Steam** comes from Flatpak. It brings its own 32-bit runtime and uses
  Proton.
- **Epic** goes through **Heroic** (open source; also covers GOG and Amazon),
  which uses Proton.

### 5.4 Our own apps
| App | Plan |
|---|---|
| Freelancer remake (Librelancer, cross-platform) | its Windows build in a bottle, as people's own games run (owner, 2026-10-27: one build for both systems, rule 9); its dedicated server runs natively as a server role (owner, 2026-11-19), for the home network only |
| Privateer remake (MonoGame WindowsDX) | bottle + DXVK |
| Quill, ComPair, Stocking, SASFlat (WinForms) | bottles, unchanged (rule 9); ComPair, Stocking and Quill run since step 9 |
| Quill's `document` control, SASFlat Studio (WebView2) | unchanged, on Transom's WebView2-compatible runtime (5.5); they are its first test programs |
| Stocking | targets a Windows 10 SDK; check its WinRT use |

### 5.5 Web
Decided 2026-10-26 (replacing the 2026-10-18 plan of WebKitGTK and no
bundled browser):
- **One engine: Blink (Chromium)**, for both Transom's browser and the
  system web view. Reasons: Microsoft Edge WebView2 is Chromium, so a
  WebView2-compatible runtime on Chromium behaves like the real one
  (including the DevTools protocol and Chromium-only APIs); most of the web
  is tested against Blink; the browser must also run on Windows, where
  Blink is first-class (WebKit's Windows port is weak); and Chromium has a
  mature embedding framework (CEF), which Gecko lacks. One engine means one
  stream of security updates. WebKitGTK is dropped.
- **Transom's browser, Jalousie,** is a separate project: our own browser
  on Blink, meant to replace Edge and Chrome for most people, bundled with
  Transom by default. It will have native ad blocking, working around Chromium's
  Manifest V3 limits as Brave and Vivaldi do. It is built for Transom
  first; a cut-down Windows variant follows later as a separate project
  (owner, 2026-10-27). Its design is in docs/browser.md.
- **A WebView2-compatible runtime**, so programs built on Microsoft Edge
  WebView2 run unchanged without Edge. It stands in for the WebView2
  Runtime itself (the registry entry and `EmbeddedBrowserWebView.dll` that
  every WebView2 loader looks for), so .NET programs, C++ programs and
  programs that bring their own loader all find it. Its Chromium comes
  from the browser project. SASFlat Studio and Quill's `document` control
  are its first test programs; after them it grows gap by gap as other
  programs need, each fix with a VM test.
- **Its security:** the engine's processes run inside the program's own
  bottle sandbox, with the same folder and network limits; each program's
  web data (cookies, storage) stays in the person's layer; the bridge
  between pages and the program (messages, exposed objects, intercepted
  requests) checks origins exactly as Edge does; and Chromium's security
  releases (every week or two) ship promptly. Microsoft's own WebView2
  Runtime is not used: under Wine it would run without Chromium's sandbox.
- **Help and the manual** are shown by the same system web view.

### 5.6 Bundled core apps (our own)
- File Explorer, Settings, Task Manager, Terminal, Notepad.
- Software: one installer front-end for bottles and Flatpak.
- The manual points to VLC, Notepad++ alternatives and so on.

### 5.7 Sonos (S2)
- Try the official Sonos desktop app in a bottle first.
- If it misbehaves, build a small native controller (Sonos uses UPnP/SOAP on
  the local network) for rooms, grouping, volume and queue.
- The local library is served by Samba.

## 6. Desktop
- **Look:** Win 11 style, with a **centred taskbar** (left alignment is a
  setting), rounded corners and light/dark themes. Effects turn off
  automatically on weak GPUs.
- **Transom's own colours** (the maintainer's choice, 2026-10-24): **dark by
  default**, "carbon" near-black greys with a honeycomb wallpaper (a
  carbon weave until R16, which read as brickwork) and a
  **neon burnt-orange accent** (#ff6b1a), not Windows' light blue. Light
  stays one switch away (warm pale greys, the same orange).
- **Smallest screen:** 1366×768 at 100% scale (the worst-case test laptop).
  The shell, Settings, the installer and every dialog must fit it.
- **First version:** taskbar with pinned and running apps, clock, start menu
  with search (user folder indexed only when idle), tray and notifications,
  snap layouts, Alt-Tab and Win+Tab.
- **Not in the first version:** virtual desktops and a performance overlay.
- **Compositor:** our own, in Rust (smithay), with XWayland. Full-screen games
  get **direct scan-out**, which bypasses composition. It also supports VRR
  and frame caps.
- **Shell UI:** taskbar, start menu and so on run as a separate client, so a
  shell crash never kills your windows (the compositor starts it again).
- **Toolkit** (decided 2026-10-24, step 7): **Slint**, with its Fluent
  (Windows 11) style, drawn by Slint's software renderer into shared memory
  on our own Wayland layer (`transom-ui`). Software drawing looks the same
  on every GPU and on none, and costs no GPU context per program; the
  shell's surfaces use the layer shell, which Slint's own backends can't.
  Slint is used under its GPL-3.0-only licence (approved by the maintainer), so
  the desktop programs as a whole are GPL-3.0-only.
- **One program for the shell and the core apps** (step 7): File Explorer,
  Terminal, Notepad, Task Manager and the shell are one binary started by
  different names, so whatever is open shares one copy of the code in
  memory.
- **The compositor draws its own views** with the same toolkit: title bars,
  the sign-in and lock screens, the secure prompt and Alt+Tab. Nothing a
  program draws can cover them.
- **Sign-in** (step 7): on the desktop's console, transom-login runs the
  compositor as the `greeter` account to show the sign-in screen, checks
  the password with authd, then starts the user's session. The live disc
  goes straight to the desktop.
- **The Start button** is Transom's own mark (a bar over two door panels:
  a transom), not Windows' four squares (approved by the maintainer,
  2026-10-24).

## 7. Gaming
- **Game Mode** starts automatically when a game launches, or on request.
  While it's on:
  - the game's cgroup gets top weight and its own cores where there are
    enough;
  - the CPU governor goes to performance;
  - desktop effects turn off;
  - background services and server roles are throttled, not stopped;
  - file indexing and update checks pause.

  Every action is listed in `[gamemode]`.
- **Upscaling for old GPUs:** a game can run inside gamescope at a lower
  resolution with AMD FSR upscaling. This is set per game.
- **Kernel:** ntsync, the EEVDF scheduler, low-latency audio.

### 7.1 Target titles
| Title | Notes |
|---|---|
| Star Trek Online | the online priority |
| Saints Row (2022) | |
| Saints Row: The Third | |
| C&C Remastered | |
| Euro Truck Simulator 2 | has a native Linux build |
| Mass Effect Legendary Edition | needs the EA app, via Proton |
| Privateer remake, Freelancer remake | our own |
| EVE Online | lowest priority |
| classics, puzzle and low-spec games | |

Each title is verified and its status recorded in the manual's compatibility
list.

## 8. Server roles
Each role is off until it's enabled in the INI or Settings. Each runs as its
own account in the `servers` cgroup, with its own ports listed in
`[firewall]`.

| Role | Software |
|---|---|
| Web | Caddy (static sites, reverse proxy, automatic HTTPS) |
| Media | Jellyfin (video and music streaming) |
| File sharing | Samba + wsdd (shows up in Windows' Network view); also serves the Sonos library. A read-only guest share of the Public folder; per-person shares opt-in, each with its own sharing password, never the Transom password (owner, 2026-11-19: Samba must keep NT hashes) |
| Game servers | the Freelancer server first, natively (its Linux build, self-contained .NET) as a role of its own, for the home network; then a framework for others (Steam dedicated servers etc.) |

**Profiles:** the installer asks for Desktop, Server or Both, which simply
sets the roles. A server-only install boots with no compositor at all.

## 9. Targets
- **Idle RAM:** under 400 MB at a freshly booted desktop, so the desktop and
  light apps run on 2 GB.
- **Idle CPU:** no periodic wake-ups except timers listed in the INI.

## 10. Distribution
- **Source:** a public git host (Codeberg or GitHub).
- **Downloads:** signed ISOs and update images on the maintainer's website, as
  static files that can be mirrored.
- **Licence:** GPL-3.0-or-later for Transom's own code. Bundled components
  keep their own licences, all listed in `docs/licences.md`.

## 11. Development and testing
- **Repository:** `D:\apps\transom` holds recipes, source, config and docs.
- **Build trees** live on WSL's ext4 disk (`~/transom-work`). NTFS is too slow
  and case-insensitive for them. Finished ISOs and images are copied to
  `D:\apps\transom\out\`, which git ignores.
- **Build environment:** an Arch Linux Docker container.
- **Automated tests:** QEMU/KVM in a container (KVM works inside WSL2). The
  test runner boots each build under both BIOS and UEFI, reads the serial
  console, drives keyboard and mouse, takes QMP screenshots and checks the
  results. These tests run with no manual steps.
- **Hands-on testing:** VirtualBox on Windows.
- **Real hardware:**
  - Transom must serve old and new hardware alike, so it is tested on two
    tiers (details in the roadmap):
    - **worst case:** an HP Pavilion dv6 laptop (about 2010, hard disk,
      GPU without Vulkan). Transom must install, start and be usable here,
      and play older games;
    - **midrange:** an Acer Aspire VN7-791 laptop (about 2014, SSD + hard
      disk, Intel + NVIDIA hybrid graphics). It shows where the line
      falls between what Transom offers and what it costs in overhead,
      that is, the point where it is worth having over Windows.
  - a spare drive for full installs and dual-boot (never C: or D:).
  - The RTX 4060 desktop is not used for live USB testing.
- **Machine:** WSL is raised to 12 GB of memory in `.wslconfig`.
- **A build machine:** at least 8 cores, 16 GB of memory (12 GB or more
  for WSL on Windows) and 200 GB free; a full build takes hours (Wine and
  the kernel most). Planned (2026-10-26): a developer workspace
  on Transom itself, as WSL is on Windows (an approved Linux workspace with
  its own userland, git, a container runtime and KVM), where Claude Code
  and anyone's development tools run.
