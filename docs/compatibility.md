# Games: the compatibility list

The target titles (design 7.1) and how each runs on Transom. The manual
(roadmap step 18) carries this list. A title is **verified** only on real
hardware (roadmap step 15, the two test laptops); the test VMs draw in
software and have no GPU, so they show whether a game starts, not how
well it plays.

## Games with anti-cheat

**Games whose anti-cheat runs as a Windows kernel driver, or whose makers
block Wine and Proton, can't be played on Transom, and Transom can't
change that.** Riot Vanguard (Valorant, League of Legends), FACEIT,
XIGNCODE3 and nProtect GameGuard never run under Wine; many online
shooters (Fortnite, Call of Duty, Battlefield and others) refuse Linux on
purpose. Easy Anti-Cheat and BattlEye run under Proton **when the game's
maker allows it**: many such games play, some don't. A public list says
which, game by game: <https://areweanticheatyet.com>.

Transom says so up front (the maintainer, 2026-12-10: nobody can say they
weren't told): on the installer's first screen, on the release page, here,
and in a one-time notice when a game carrying a known anti-cheat is found
installed, in a Steam library or as a Windows program (R15; the shell
looks a while after sign-in and then hourly). The notice names the
anti-cheat and says whether it never runs (a kernel driver) or depends on
the game's maker. Found by the anti-cheat's own files in the game's folder
(`EasyAntiCheat`, `BEService`, `vgk.sys` ...), so a game that hides them,
or checks from its launcher only, isn't noticed.

## What Transom promises

Agreed with the maintainer on 2026-12-11: **games Valve rates Steam Deck
Verified or Playable are supported**: they run with Proton as Steam ships
it, and a failure in one is Transom's to fix. **Other games may work**, and
many do, but aren't promised: where one fails inside Proton itself (Star
Trek Online's mouse, R14), Transom doesn't keep a Proton of its own to fix
it. What Transom does fix for every game is its own part: how a game's
windows, keyboard and cursor are handled on the desktop (R14: full-screen
games opening under the taskbar, helpers' windows taking the keyboard,
Wine's clip window hiding the cursor). On the Deck a game runs alone
inside gamescope; on Transom it runs among the desktop's windows, so
Transom's window handling must give it what gamescope would.

| Title | Route | Status | Notes |
|---|---|---|---|
| Star Trek Online | Steam (Flatpak), Proton; or its own launcher in a bottle | tried (R14): clicks don't register | Proton's X11 driver never turns on raw mouse input, which the game reads; a Proton matter (above) |
| Saints Row (2022) | Steam or Epic (Heroic), Proton | not yet tried | Direct3D 11 or 12: DXVK or VKD3D-Proton, so a Vulkan GPU |
| Saints Row: The Third | Steam, Proton | not yet tried | the Remastered edition needs a Vulkan GPU |
| C&C Remastered | Steam or EA app, Proton | plays (R14 patch 5, Dell M4700): full screen over the taskbar, Esc works, its cursor shows | patch 4: its game window is minimised before it is first shown; Wine then asks for it to start minimised and waits for the desktop to say so, and the desktop showed it instead, so to Wine it stayed minimised (`win-game-iconic`). The cursor: XWayland sends a new cursor picture only once the desktop says it drew the last one, and the desktop never said so, so the first picture after the pointer came onto a window stayed until it left (the game's own cursor came after an empty one; Steam's cursor at times stuck the same way). Fixed in patch 5 (`x11-cursor-later`) |
| Euro Truck Simulator 2 | Steam, native Linux build | plays (R14 patch 5, Dell M4700): clicks land on the game's cursor | the game hides the pointer, puts it back in the middle of the screen after each move and moves its own cursor by how far it went. XWayland then holds a pointer lock (on Steam's window, under the pointer when the game started; never active) and moves its pointer by the relative motion, while the desktop's own pointer goes its own way. At each click the desktop told XWayland where its pointer was, XWayland put its pointer there, and the game took the jump for a move (on the M4700, 1036,563 to 258,894 at one press). Patches 3 and 4 gave the pointer the mouse's own motion under such a lock (`x11-warp`, `x11-warp-elsewhere`); patch 5 stops the click's jump while XWayland holds a lock and the pointer is on the same window (`x11-warp-centre`) |
| Mass Effect Legendary Edition | Steam or EA app, Proton | not yet tried | needs the EA app, which runs inside Proton |
| Privateer remake | bottle (its Windows build) | starts in the VM (step 9) | our own; DXVK on a Vulkan GPU, Wine's Direct3D otherwise |
| Freelancer remake | bottle (its Windows build) | starts in the VM (step 9) | our own; its dedicated server runs natively as a role (`roles.md`) |
| EVE Online | Steam or its own launcher, Proton; or a bottle | plays (R14 patch 5, Dell M4700): stable, starts in front, Alt+Tab away and back works, the start menu and Task Manager reachable over it | R14 had several desktop faults, fixed in patch 2 (`win-game-away`). Starting minimised: for a moment at each focus change the root window was named active, and Wine, reading it then, deactivated the game, which minimises itself as a full-screen Direct3D game does; fixed in patch 3 (`win-game-start`) |
| Anno 2070 | Steam, Proton, Ubisoft Connect | plays (R14 patch 5, Dell M4700): starts in front, past its epilepsy warning | the same start fault as EVE Online (deactivated as it showed), fixed in patch 3 (`win-game-start`) |
| Classics, puzzle and low-spec games | bottle, or Steam/GOG through Heroic | case by case | older Direct3D games fall back to Wine's own on GPUs without Vulkan |

## What helps

- **Game Mode** (`system-ini.md`, [gamemode]): `game = yes` in a bottle's
  `app.ini`; Steam and Heroic games with `gamemoderun` (`flatpak.md`).
- **Upscaling** (`bottles.md`): `upscale = fsr` for a bottled game an old
  Vulkan GPU can't run at the screen's size.
- **Libraries on a Transom-format drive**: Steam and Heroic libraries must
  be on Transom's own (ext4) disk or another Linux-format drive; games run
  unreliably from NTFS (design 2.4).

## Set up for games as SteamOS is

Steam and Proton are made for SteamOS and Arch, so where Transom's own
start-up differs, games can fail in ways that look like their own bugs
(Star Trek Online's launcher, 2026-12-10, roadmap R14). Compared with
SteamOS 3.x in R14:

| Setting | Transom | Why |
|---|---|---|
| Open files per program | 1024, raisable to 524288 (as systemd sets for Arch) | browser-based launchers and Wine open thousands (before R14 the limit stopped at 4096: STO's launcher failed) |
| `vm.max_map_count` | 1048576 (Arch's; SteamOS goes higher) | games mapping many areas of memory; Proton warns below it |
| `kernel.split_lock_mitigate` | 0, as SteamOS | some games stutter badly when split locks are slowed down |
| `fs.inotify.max_user_instances` | 8192 | Steam, launchers and Wine's file watching |
| Controllers and VR headsets | Valve's `steam-devices` rules (`hardware.md`) | Steam Input and SteamVR open their raw devices |
| `/dev/ntsync`, `/dev/uinput`, user namespaces, `/dev/shm`, locked memory (8 MiB) | as SteamOS | Proton's synchronisation, virtual controllers, Steam's runtime |

Left as they are: Yama's ptrace scope 1 (a program may still debug its
own children, which launchers do) and transparent huge pages (always,
as Arch).

## Quirks and limits

- **Nothing here is verified yet**: step 15 measures each title on both
  laptops, against Windows on the same machine.
- **The worst-case laptop has no Vulkan** (Radeon HD 5650): Direct3D 10,
  11 and 12 games mostly can't run there, and upscaling isn't available;
  Direct3D 9 and OpenGL games use Wine's own renderer.
- **gamescope as a Steam launch option doesn't start games**
  (`gamescope -f -- %command%`, tried on the Dell M4700, 2026-12-11): Steam
  is a Flatpak and gamescope isn't inside its sandbox, so the game exits at
  once and Steam shows Play again. Transom's own gamescope is for bottles
  (`bottles.md`, upscaling).
- **Steam and Heroic need the internet and an account**, which the test VMs
  don't have: they are installed and run on the laptops only.

## Video calls (Jalousie)

Calls in Transom's browser, as a web page (R16's video-call test: the
maintainer calls between Jalousie on the Dell M4700 and another device,
both ways, for sound, the camera both ends and sharing the screen).

| Service | In Jalousie | Notes |
|---|---|---|
| Google Meet | **works**: picture and sound both ways, calls made and received (R16, M4700 against Chrome on Windows) | Showed no camera and the microphone muted in R15 (the Permissions API, fixed in R16, browser.md). R16's first build then sent neither picture nor sound, though it played the other end's: Jalousie's screen-sharing lines locked functions call sites wrap (screen-sharing.md, "The page's own functions stay changeable"); fixed in Jalousie a561231 |
| Microsoft Teams | sound, chat and screen sharing; **no video** | Teams' video needs H.264, which Jalousie's Chromium leaves out (decided 2026-12-15, browser.md). R16 on the M4700: the camera's preview shows before joining, and both pictures go blank once the call connects; sound works. Tried again with Jalousie a561231 (the fix that made Meet work): still no video, so it is the H.264 gap alone. For Teams with video, use the unofficial Teams for Linux Flatpak (Electron, its own H.264): a full call with video and sound both ways worked in it (R16, M4700) |
| Zoom (web client) | not tested (no account to test with) | Left to people's reports after release. Doesn't need H.264, so the Meet fix applies |
| Webex (web client) | not tested (no account to test with) | Left to people's reports after release. Webex also has a Linux app |
